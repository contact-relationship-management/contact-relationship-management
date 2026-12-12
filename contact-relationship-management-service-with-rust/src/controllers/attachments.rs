//! File attachments (CRM-R42): files kept with a contact, account, lead or deal.
//!
//! A file is accepted only from the allow-list in [`crate::rules::attachments`], is size-limited,
//! is scanned when a scan command is configured, and is stored outside the database under a random
//! id. A download is always an attachment, served with the type the allow-list gives, never the
//! one the uploader claimed. Without `CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_DIR` attachments are off, and say so.
//!
//! The routes run on `sqlx` (CRM-D24, CRM-T206), and so, since CRM-T216, do [`export_for`] and
//! [`erase_rows`], which the privacy routes call.

use std::path::{Path, PathBuf};

use axa::error::ErrorDetail;
use axa::prelude::*;
use axum::body::Bytes;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderName, StatusCode, header};
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::custom_fields::subject;
use super::{PidPath, record_rejection, unprocessable};
use crate::attachments::{self as store, StoreError};
use crate::auth::MaybeAuthUser;
use crate::db;
use crate::models::audit_logs::Model as Audit;
use crate::rules::attachments as rules;
use crate::settings;

/// The hard ceiling on a request body here; the configured limit is checked inside.
const BODY_CEILING: usize = 101 * 1024 * 1024;

/// `POST /api/{records}/{pid}/attachments?name=`.
#[derive(Debug, Deserialize)]
pub(crate) struct UploadQuery {
    /// The file's name, with its extension.
    name: String,
}

/// One attached file's metadata.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "Attachment")]
pub(crate) struct AttachmentView {
    pid: Uuid,
    name: String,
    content_type: String,
    size_bytes: i64,
    /// SHA-256 of the content, hex.
    sha256: String,
    uploaded_by: Option<String>,
    created_at: crate::time::Timestamp,
}

/// An attachment row, as the routes read it.
struct Stored {
    pid: Uuid,
    subject_kind: String,
    subject_pid: Uuid,
    name: String,
    content_type: String,
    size_bytes: i64,
    sha256: String,
    uploaded_by: Option<String>,
    created_at: crate::time::Timestamp,
}

impl From<Stored> for AttachmentView {
    fn from(row: Stored) -> Self {
        Self {
            pid: row.pid,
            name: row.name,
            content_type: row.content_type,
            size_bytes: row.size_bytes,
            sha256: row.sha256,
            uploaded_by: row.uploaded_by,
            created_at: row.created_at,
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    crate::rules::digest::hex(&crate::rules::digest::sha256(&[bytes]))
}

fn unavailable(message: &str) -> Error {
    Error::CustomError(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorDetail::new("unavailable", message),
    )
}

/// The directory attachments live in, or the reason there is none.
fn directory() -> Result<PathBuf> {
    settings::current()
        .attachment_dir
        .as_deref()
        .map(PathBuf::from)
        .ok_or_else(|| {
            unavailable(
                "attachments are not configured (CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_DIR)",
            )
        })
}

/// A masked read may not see or fetch files: they are the record's content, not its summary.
fn refuse_masked(masked: bool) -> Result<()> {
    if masked {
        return Err(record_rejection((
            StatusCode::FORBIDDEN,
            "attachments need an unmasked read of the record".to_string(),
        )));
    }
    Ok(())
}

async fn list_for(
    ctx: AppContext,
    caller: MaybeAuthUser,
    entity: &'static str,
    pid: Uuid,
) -> Result<Response> {
    let masked = subject(
        crate::db::pool(&ctx),
        &caller,
        entity,
        pid,
        authentication_verifier::Action::Read,
    )
    .await?;
    refuse_masked(masked)?;
    let rows = sqlx::query_as!(
        Stored,
        "SELECT pid, subject_kind, subject_pid, name, content_type, size_bytes, sha256, \
                uploaded_by, created_at \
         FROM attachments WHERE subject_kind = $1 AND subject_pid = $2 ORDER BY id",
        entity,
        pid,
    )
    .fetch_all(db::pool(&ctx))
    .await?;
    // A read of what is held about a record is audited, and refused if it cannot be (CRM-R104).
    Audit::record_read_on(
        db::pool(&ctx),
        entity,
        pid,
        "attachment_list_read",
        caller.actor(),
        Some(serde_json::json!({ "count": rows.len() })),
    )
    .await?;
    format::json(
        rows.into_iter()
            .map(AttachmentView::from)
            .collect::<Vec<_>>(),
    )
}

/// What to answer when a file was not stored; an infected one is also audited.
async fn refused(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    entity: &str,
    pid: Uuid,
    key: Uuid,
    error: StoreError,
) -> Error {
    match error {
        StoreError::Infected => {
            let note = Some(serde_json::json!({ "subject_kind": entity, "subject_pid": pid }));
            let audited = async {
                let mut txn = db::pool(ctx).begin().await?;
                Audit::record_on(
                    &mut txn,
                    "attachment",
                    key,
                    "refused_infected",
                    caller.actor(),
                    note,
                )
                .await?;
                txn.commit().await
            }
            .await;
            match audited {
                Ok(()) => unprocessable("the file was refused by the malware scan"),
                Err(error) => error.into(),
            }
        }
        StoreError::ScanFailed(why) => {
            tracing::warn!(%why, "attachment scan failed");
            unavailable("the file could not be scanned, so it was not stored")
        }
        StoreError::Io(error) => {
            tracing::error!(%error, "attachment write failed");
            unavailable("the file could not be stored")
        }
    }
}

async fn upload_to(
    ctx: AppContext,
    caller: MaybeAuthUser,
    entity: &'static str,
    pid: Uuid,
    name: &str,
    body: Bytes,
) -> Result<Response> {
    let dir = directory()?;
    subject(
        crate::db::pool(&ctx),
        &caller,
        entity,
        pid,
        authentication_verifier::Action::Write,
    )
    .await?;
    let cfg = settings::current();
    let (clean, kind) =
        rules::check(name, &body, cfg.attachment_max_bytes).map_err(|why| unprocessable(&why))?;
    let held = sqlx::query_scalar!(
        "SELECT count(*) AS \"n!\" FROM attachments WHERE subject_kind = $1 AND subject_pid = $2",
        entity,
        pid,
    )
    .fetch_one(db::pool(&ctx))
    .await?;
    if held >= rules::MAX_PER_RECORD {
        return Err(unprocessable(&format!(
            "a record may have at most {} files",
            rules::MAX_PER_RECORD
        )));
    }
    let key = Uuid::new_v4();
    if let Err(error) = store::put(&dir, key, &body, cfg.attachment_scan_command.as_deref()).await {
        return Err(refused(&ctx, &caller, entity, pid, key, error).await);
    }
    let digest = hex(&body);
    let saved = async {
        let mut txn = db::pool(&ctx).begin().await?;
        // A contact being erased or merged, or a contact or account an import's undo is removing: wait
        // for it, then keep nothing on one that is gone (CRM-T409, CRM-T410).
        if !crate::models::rows::hold_live_subject(&mut txn, entity, pid).await? {
            return Err(Error::NotFound);
        }
        let row = sqlx::query_as!(
            Stored,
            "INSERT INTO attachments (pid, subject_kind, subject_pid, name, content_type, \
             size_bytes, sha256, uploaded_by) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
             RETURNING pid, subject_kind, subject_pid, name, content_type, size_bytes, sha256, \
                       uploaded_by, created_at",
            key,
            entity,
            pid,
            clean,
            kind.content_type,
            crate::rules::bounds::len_i64(body.len()),
            digest,
            caller.actor(),
        )
        .fetch_one(&mut *txn)
        .await?;
        // The audit row has the digest and size, not the name: a name can be personal.
        Audit::record_on(
            &mut txn,
            "attachment",
            key,
            "uploaded",
            caller.actor(),
            Some(serde_json::json!({
                "subject_kind": entity, "subject_pid": pid,
                "content_type": kind.content_type, "size_bytes": body.len(), "sha256": digest,
            })),
        )
        .await?;
        txn.commit().await?;
        Ok::<_, Error>(AttachmentView::from(row))
    }
    .await;
    match saved {
        Ok(made) => format::json(made),
        Err(error) => {
            let _ = store::remove(&dir, key).await;
            Err(error)
        }
    }
}

/// Look up an attachment and check the caller may act on its record.
async fn find_for(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    pid: Uuid,
    action: authentication_verifier::Action,
) -> Result<Stored> {
    let row = sqlx::query_as!(
        Stored,
        "SELECT pid, subject_kind, subject_pid, name, content_type, size_bytes, sha256, \
                uploaded_by, created_at \
         FROM attachments WHERE pid = $1",
        pid
    )
    .fetch_optional(db::pool(ctx))
    .await?
    .ok_or(Error::NotFound)?;
    let entity = match row.subject_kind.as_str() {
        "contact" => "contact",
        "account" => "account",
        "deal" => "deal",
        _ => "lead",
    };
    let masked = subject(
        crate::db::pool(ctx),
        caller,
        entity,
        row.subject_pid,
        action,
    )
    .await?;
    refuse_masked(masked)?;
    Ok(row)
}

/// `GET /api/attachments/{pid}/content` — the file, as a download.
#[debug_handler]
async fn content(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let dir = directory()?;
    let row = find_for(&ctx, &caller, pid, authentication_verifier::Action::Read).await?;
    let bytes = store::get(&dir, pid).await.map_err(|error| {
        tracing::error!(%error, %pid, "attachment file unreadable");
        unavailable("the file is not available")
    })?;
    if hex(&bytes) != row.sha256 {
        tracing::error!(%pid, "attachment file does not match its digest");
        return Err(unavailable("the stored file failed its integrity check"));
    }
    // A download of personal content is audited like any other disclosure.
    Audit::record_read_on(
        crate::db::pool(&ctx),
        "attachment",
        pid,
        "downloaded",
        caller.actor(),
        None,
    )
    .await?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, row.content_type),
            (header::CONTENT_DISPOSITION, rules::disposition(&row.name)),
            (
                HeaderName::from_static("x-content-type-options"),
                "nosniff".to_string(),
            ),
        ],
        bytes,
    )
        .into_response())
}

/// `DELETE /api/attachments/{pid}`.
#[debug_handler]
async fn remove(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let dir = directory()?;
    find_for(&ctx, &caller, pid, authentication_verifier::Action::Write).await?;
    let mut txn = db::pool(&ctx).begin().await?;
    sqlx::query!(
        "WITH gone AS (DELETE FROM attachments WHERE pid = $1 RETURNING pid) \
         INSERT INTO attachment_removals (storage_key) SELECT pid FROM gone",
        pid
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(&mut txn, "attachment", pid, "deleted", caller.actor(), None).await?;
    txn.commit().await?;
    // A file that cannot be removed now stays queued, and is logged.
    store::remove_queued(db::pool(&ctx), Path::new(&dir), &[pid]).await;
    format::json(super::PidRef {
        pid: pid.to_string(),
    })
}

macro_rules! record_routes {
    ($list:ident, $upload:ident, $entity:literal) => {
        #[debug_handler]
        async fn $list(
            State(ctx): State<AppContext>,
            caller: MaybeAuthUser,
            PidPath(pid): PidPath,
        ) -> Result<Response> {
            list_for(ctx, caller, $entity, pid).await
        }

        #[debug_handler]
        async fn $upload(
            State(ctx): State<AppContext>,
            caller: MaybeAuthUser,
            PidPath(pid): PidPath,
            axa::extract::Query(query): axa::extract::Query<UploadQuery>,
            body: Bytes,
        ) -> Result<Response> {
            upload_to(ctx, caller, $entity, pid, &query.name, body).await
        }
    };
}

record_routes!(contact_files, upload_contact_file, "contact");
record_routes!(account_files, upload_account_file, "account");
record_routes!(lead_files, upload_lead_file, "lead");
record_routes!(deal_files, upload_deal_file, "deal");

pub(crate) async fn export_for<'e>(
    db: impl sqlx::PgExecutor<'e>,
    contact: Uuid,
) -> Result<Vec<AttachmentView>> {
    Ok(sqlx::query_as!(
        Stored,
        "SELECT pid, subject_kind, subject_pid, name, content_type, size_bytes, sha256, \
         uploaded_by, created_at FROM attachments WHERE ((subject_kind = 'contact' AND subject_pid IN (WITH RECURSIVE chain(pid) AS (\
           SELECT $1::uuid UNION SELECT c.pid FROM contacts c JOIN chain ON c.merged_into_pid = chain.pid \
           /* deleted_at set or not: a merged duplicate is the subject's */) SELECT pid FROM chain)) \
     OR (subject_kind = 'lead' AND subject_pid IN \
           (SELECT pid FROM leads WHERE contact_pid = $1))) \
         /* whatever deleted_at holds: a merged duplicate and a lead are the subject's */ ORDER BY id",
        contact,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(Into::into)
    .collect())
}

pub(crate) async fn erase_rows<'e>(
    db: impl sqlx::PgExecutor<'e>,
    contact: Uuid,
) -> Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        "WITH gone AS (DELETE FROM attachments WHERE ((subject_kind = 'contact' AND (subject_pid = $1 OR subject_pid IN \
           (SELECT pid FROM contacts WHERE merged_into_pid = $1))) \
     OR (subject_kind = 'lead' AND subject_pid IN \
           (SELECT pid FROM leads WHERE contact_pid = $1))) \
         /* whatever deleted_at holds: a merged duplicate and a lead are the subject's */ RETURNING pid) \
         INSERT INTO attachment_removals (storage_key) SELECT pid FROM gone RETURNING storage_key",
        contact,
    )
    .fetch_all(db)
    .await?)
}

/// Remove the files [`erase_rows`] queued, after its transaction committed; returns how many are
/// still queued.
pub(crate) async fn remove_files(pool: &sqlx::PgPool, keys: &[Uuid]) -> usize {
    let Some(dir) = settings::current().attachment_dir.clone() else {
        return keys.len();
    };
    store::remove_queued(pool, Path::new(&dir), keys).await
}

/// The attachment routes.
pub fn routes() -> Routes {
    let limit = || DefaultBodyLimit::max(BODY_CEILING);
    Routes::new()
        .prefix("/api")
        .add("/contacts/{pid}/attachments", get(contact_files))
        .add(
            "/contacts/{pid}/attachments",
            post(upload_contact_file).layer(limit()),
        )
        .add("/accounts/{pid}/attachments", get(account_files))
        .add(
            "/accounts/{pid}/attachments",
            post(upload_account_file).layer(limit()),
        )
        .add("/leads/{pid}/attachments", get(lead_files))
        .add(
            "/leads/{pid}/attachments",
            post(upload_lead_file).layer(limit()),
        )
        .add("/deals/{pid}/attachments", get(deal_files))
        .add(
            "/deals/{pid}/attachments",
            post(upload_deal_file).layer(limit()),
        )
        .add("/attachments/{pid}/content", get(content))
        .add("/attachments/{pid}", delete(remove))
}
