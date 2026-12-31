//! Operational facts for an assurance review (CRM-R106, CRM-T283). Admin only: the routes are
//! under `/api/operations`, an [`crate::auth::policy::ADMIN_ONLY_PREFIXES`] entry.

use crate::arith::Tally;
use crate::auth::{MaybeAuthUser, is_supplier_support};
use crate::controllers::PidPath;
use crate::controllers::marketing::campaign;
use crate::controllers::merge::conflict;
use crate::json::Json;
use crate::models::audit_logs::Model as Audit;
use crate::rules::absent::OrEmpty;
use crate::rules::digest;
use crate::tasks::rotate_field_keys::{ENCRYPTED_COLUMNS, NULLABLE_ENCRYPTED_COLUMNS};
use crate::time::Timestamp;
use axa::prelude::*;
use axum::http::StatusCode;
use futures_util::TryStreamExt as _;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use sqlx::{AssertSqlSafe, PgConnection, PgPool, Row as _};
use std::collections::BTreeMap;

/// One configured outside service.
#[derive(Debug, Serialize)]
struct Outside {
    /// The setting that names it.
    setting: &'static str,
    host: String,
    /// Whether the declared list allows it; always true when there is no list.
    allowed: bool,
}

/// The answer of `GET /api/operations/residency`.
#[derive(Debug, Serialize)]
struct Residency {
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_DATA_REGION`, if set.
    region: Option<String>,
    /// Whether outside calls are limited to a declared list.
    limited: bool,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_OUTBOUND_HOSTS`, as read.
    declared_hosts: Vec<String>,
    /// Each outside service this process is configured to call.
    configured: Vec<Outside>,
    /// What the list does not cover.
    not_covered: &'static str,
}

/// `GET /api/operations/residency`: the declared region and outside hosts, and each configured
/// outside service with whether the list allows it.
#[debug_handler]
async fn residency() -> Result<Response> {
    let declared = crate::residency::declared().map_err(|e| Error::string(&e))?;
    let mail = crate::mail::current();
    let configured = crate::residency::configured(&mail)
        .into_iter()
        .map(|(setting, host)| Outside {
            allowed: crate::residency::permits(&host),
            setting,
            host,
        })
        .collect();
    format::json(Residency {
        region: crate::residency::region(),
        limited: declared.is_some(),
        declared_hosts: declared.or_empty(),
        configured,
        not_covered: "the database, Redis and the file store (the deployment's own \
                      infrastructure), and webhook addresses, which are checked when \
                      registered and at each send; where any of them is hosted is the \
                      supplier's",
    })
}

/// One job waiting for a person.
#[derive(Debug, Serialize, sqlx::FromRow)]
struct WaitingJob {
    id: uuid::Uuid,
    /// The worker it is for, such as `CampaignSendWorker`.
    name: String,
    /// The campaign a `CampaignSendWorker` job sends; absent for another worker's job.
    campaign_pid: Option<uuid::Uuid>,
    /// That campaign's name, unless it was deleted.
    campaign_name: Option<String>,
    /// Runs so far.
    attempts: i32,
    /// `needs_review` when its worker was lost, `failed` when its last try failed.
    status: String,
    /// Why it waits: as the queue recorded it, cut to 500 characters, or for a failed job a fixed
    /// sentence, because an error's own text can hold what a record said.
    reason: Option<String>,
    /// When it was queued (RFC 3339, UTC).
    queued_at: String,
    /// When it was set aside (RFC 3339, UTC).
    waiting_since: String,
}

/// The answer of `GET /api/operations/jobs/waiting`.
#[derive(Debug, Serialize)]
struct WaitingJobs {
    /// Whether the queue's table was there to read. `false` when this database has never had a
    /// queue (`WORKER_MODE` was never `BackgroundQueue`), and then `jobs` says nothing.
    read: bool,
    /// Oldest first, at most [`WAITING_LIMIT`].
    jobs: Vec<WaitingJob>,
    /// More wait than are listed.
    truncated: bool,
    note: &'static str,
}

/// The most waiting jobs one answer lists.
const WAITING_LIMIT: usize = 200;
/// One more than [`WAITING_LIMIT`], read to learn whether more wait than are listed.
const WAITING_READ: i64 = 201;

/// `GET /api/operations/jobs/waiting`: the jobs the queue stopped after losing their worker and
/// keeps for a person (`needs_review`), and those that failed their last try, oldest first (CRM-T384,
/// CRM-T437). A failed job that is safe to repeat, such as the minute's sweep, is left out: the next
/// one does its work. Of a job's arguments only the
/// campaign is shown. [`release_job`] and [`clear_job`] act on one.
#[debug_handler]
async fn waiting_jobs(State(ctx): State<AppContext>) -> Result<Response> {
    let pool = crate::db::pool(&ctx);
    // The queue makes its own table the first time a process connects one, so a database that
    // never had a queue has none: that is "not read", not "nothing waits".
    let exists: bool = sqlx::query_scalar("SELECT to_regclass('public.axa_queue') IS NOT NULL")
        .fetch_one(pool)
        .await?;
    let mut jobs: Vec<WaitingJob> = Vec::new();
    if exists {
        jobs = sqlx::query_as(
            "SELECT j.id, j.name, c.pid AS campaign_pid, c.name AS campaign_name, j.attempts, \
                    j.status, \
                    CASE j.status WHEN 'failed' THEN 'the run failed: the service log has the error' \
                         ELSE left(j.error, 500) END AS reason, \
                    to_char(j.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS queued_at, \
                    to_char(j.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS waiting_since \
             FROM axa_queue j LEFT JOIN campaigns c ON j.name = 'CampaignSendWorker' \
                  AND c.pid::text = j.args->>'campaign_pid' AND c.deleted_at IS NULL \
             WHERE j.status = 'needs_review' OR (j.status = 'failed' AND NOT j.safe_to_repeat) \
             ORDER BY j.updated_at, j.id LIMIT $1",
        )
        .bind(WAITING_READ)
        .fetch_all(pool)
        .await?;
    }
    let truncated = jobs.len() > WAITING_LIMIT;
    jobs.truncate(WAITING_LIMIT);
    format::json(WaitingJobs {
        read: exists,
        jobs,
        truncated,
        note: "a waiting job is never run again by itself; POST /api/operations/jobs/{pid}/release \
               runs it again, and POST /api/operations/jobs/{pid}/clear gives it up",
    })
}

/// What an administrator did with a waiting job.
#[derive(Debug, Serialize)]
struct JobActed {
    id: uuid::Uuid,
    /// `queued` after a release, `cancelled` after a clear.
    status: &'static str,
}

/// The worker and arguments of the job `id`, its row locked, if it waits for a person: `404` when
/// there is no such job (or no queue), `409` when it no longer waits.
async fn hold_waiting(
    conn: &mut sqlx::PgConnection,
    id: uuid::Uuid,
) -> Result<(String, serde_json::Value)> {
    let exists: bool = sqlx::query_scalar("SELECT to_regclass('public.axa_queue') IS NOT NULL")
        .fetch_one(&mut *conn)
        .await?;
    if !exists {
        return Err(Error::NotFound);
    }
    let (name, args, status, waits): (String, serde_json::Value, String, bool) = sqlx::query_as(
        "SELECT name, args, status, \
                status = 'needs_review' OR (status = 'failed' AND NOT safe_to_repeat) \
         FROM axa_queue WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(Error::NotFound)?;
    if !waits {
        return Err(conflict(&format!(
            "the job is {status}: it no longer waits for review"
        )));
    }
    Ok((name, args))
}

/// Who acts on a job, as the queue's own record of acts names them.
fn actor_or_none(caller: &MaybeAuthUser) -> &str {
    caller.actor().unwrap_or("not signed in")
}

/// The audit row's account of the job acted on.
fn job_snapshot(name: &str, args: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({ "worker": name, "campaign": args.get("campaign_pid") })
}

/// `POST /api/operations/jobs/{pid}/release`: queue a waiting job again (CRM-T384). A campaign's
/// job goes on where it stopped, under the campaign's own rule for a delivery whose outcome is
/// unknown (CRM-T380); one whose campaign can no longer be run is refused (`422`), as it would
/// only fail.
#[debug_handler]
async fn release_job(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(id): PidPath,
) -> Result<Response> {
    let mut txn = crate::db::pool(&ctx).begin().await?;
    let (name, args) = hold_waiting(&mut txn, id).await?;
    if name == "CampaignSendWorker" {
        campaign::check_release(&mut txn, &args).await?;
    }
    let by = actor_or_none(&caller);
    if !axa::queue::retry(&mut txn, &id.to_string(), by, "released_from_review").await? {
        return Err(conflict("the same job is already queued or running"));
    }
    Audit::record_on(
        &mut txn,
        "job",
        id,
        "job_released",
        caller.actor(),
        Some(job_snapshot(&name, &args)),
    )
    .await?;
    txn.commit().await?;
    format::json(JobActed {
        id,
        status: "queued",
    })
}

/// `POST /api/operations/jobs/{pid}/clear`: give a waiting job up, so it never runs (CRM-T384).
/// The queue cancels only a queued job, so it is released and cancelled in one transaction: no
/// worker sees it queued.
#[debug_handler]
async fn clear_job(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(id): PidPath,
) -> Result<Response> {
    let mut txn = crate::db::pool(&ctx).begin().await?;
    let (name, args) = hold_waiting(&mut txn, id).await?;
    let by = actor_or_none(&caller);
    if !axa::queue::retry(&mut txn, &id.to_string(), by, "cleared_from_review").await?
        || !axa::queue::cancel(&mut txn, &id.to_string(), by, "cleared_from_review").await?
    {
        return Err(conflict("the same job is already queued or running"));
    }
    Audit::record_on(
        &mut txn,
        "job",
        id,
        "job_cleared",
        caller.actor(),
        Some(job_snapshot(&name, &args)),
    )
    .await?;
    txn.commit().await?;
    format::json(JobActed {
        id,
        status: "cancelled",
    })
}

/// `POST /api/operations/exit-export/requests` body (CRM-R109).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExitExportRequestPayload {
    /// Why the export is wanted (20 to 500 characters); kept in the audit trail.
    reason: String,
}

/// `POST /api/operations/exit-export` body (CRM-T285, CRM-R109).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExitExportPayload {
    /// The caller's own request, approved by a second administrator.
    request_pid: uuid::Uuid,
}

/// A request for an exit export, and whether it is approved (CRM-R109).
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct ExitExportRequest {
    pid: uuid::Uuid,
    requested_by: String,
    reason: String,
    /// After this the request can no longer be approved or run.
    expires_at: Timestamp,
    /// The second administrator, once one has approved.
    approved_by: Option<String>,
}

/// Manifest entry for one exported table (CRM-R109).
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct ExitTableManifest {
    table: String,
    row_count: usize,
    /// Lowercase hex SHA-256 of the canonical JSON array exported for this table.
    sha256: String,
}

/// `POST /api/operations/exit-export` response (CRM-T285, CRM-R109).
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct ExitExportResponse {
    exported_at: Timestamp,
    deployment_id: Option<String>,
    requested_by: String,
    second_approver: String,
    /// Lowercase hex SHA-256 over the JSON encoding of `manifest`.
    manifest_sha256: String,
    manifest: Vec<ExitTableManifest>,
    /// Each table's rows, held as the JSON its digest covers.
    #[schemars(with = "BTreeMap<String, Vec<serde_json::Value>>")]
    tables: BTreeMap<String, Box<RawValue>>,
    not_included: Vec<&'static str>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    digest::hex(&digest::sha256(&[bytes]))
}

/// The columns of `table` that the service seals (CRM-T41), and so the only ones an export opens.
fn sealed_columns(table: &str) -> Vec<&'static str> {
    let besides = match table {
        "custom_field_values" => Some("value"),
        "idempotency_keys" => Some("body"),
        "ticket_theme_assignments" => Some("action"),
        _ => None,
    };
    ENCRYPTED_COLUMNS
        .iter()
        .chain(&NULLABLE_ENCRYPTED_COLUMNS)
        .filter(|(sealed, _)| *sealed == table)
        .map(|(_, column)| *column)
        .chain(besides)
        .collect()
}

/// Open the sealed values in `columns` so that the customer receives plaintext (CRM-R109). Only a
/// value with the whole shape of a sealed one is opened, so that text someone typed is exported as
/// typed; a sealed value that cannot be opened fails the export.
fn unseal_row(row: &mut serde_json::Value, columns: &[&str]) -> Result<()> {
    for column in columns {
        if let Some(serde_json::Value::String(stored)) = row.get_mut(*column)
            && crate::crypto::looks_sealed(stored)
        {
            *stored = crate::crypto::open(stored)
                .map_err(|e| Error::string(&format!("failed to decrypt sealed field: {e}")))?;
        }
    }
    Ok(())
}

/// Validate a PostgreSQL identifier read from `information_schema.tables`.
fn safe_table_ident(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// The customer's own administrator, in their own name: a service token stands for no person,
/// supplier support acts for the supplier, and a request with no token is nobody.
fn person(caller: &MaybeAuthUser) -> Result<&str> {
    let Some(claims) = caller.claims() else {
        return Err(super::record_rejection((
            StatusCode::UNAUTHORIZED,
            "an exit export needs a signed-in administrator".to_string(),
        )));
    };
    let service = claims
        .attrs
        .get("svc")
        .is_some_and(|values| values.iter().any(|value| value == "true"));
    if service || is_supplier_support(claims) {
        return Err(super::record_rejection((
            StatusCode::FORBIDDEN,
            "an exit export is asked for, approved and run by the customer's own administrators"
                .to_string(),
        )));
    }
    Ok(&claims.sub)
}

/// `POST /api/operations/exit-export/requests`: ask for an exit export, saying why (CRM-R109). It
/// runs once a second administrator has approved it, within 24 hours.
#[debug_handler]
async fn request_exit_export(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<ExitExportRequestPayload>,
) -> Result<Response> {
    let requested_by = person(&caller)?;
    let reason = payload.reason.trim();
    if !(20..=500).contains(&reason.chars().count()) {
        return Err(super::invalid_field(
            "reason",
            "must be between 20 and 500 characters",
        ));
    }
    let pid = uuid::Uuid::new_v4();
    let mut txn = crate::db::pool(&ctx).begin().await?;
    let expires_at = sqlx::query_scalar!(
        r#"INSERT INTO exit_export_requests (pid, requested_by, reason, expires_at)
           VALUES ($1, $2, $3, now() + interval '24 hours')
           RETURNING expires_at AS "expires_at: Timestamp""#,
        pid,
        requested_by,
        reason,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "exit_export_request",
        pid,
        "exit_export_requested",
        Some(requested_by),
        Some(serde_json::json!({ "reason": reason })),
    )
    .await?;
    txn.commit().await?;
    format::json(ExitExportRequest {
        pid,
        requested_by: requested_by.to_string(),
        reason: reason.to_string(),
        expires_at,
        approved_by: None,
    })
}

/// `POST /api/operations/exit-export/requests/{pid}/approve`: a second administrator, signed in as
/// themselves, approves another's request (CRM-R109). The reason is in the answer and in the audit
/// trail of the request.
#[debug_handler]
async fn approve_exit_export(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let approver = person(&caller)?;
    let mut txn = crate::db::pool(&ctx).begin().await?;
    let request = sqlx::query!(
        r#"SELECT requested_by, reason, approved_by, expires_at AS "expires_at: Timestamp",
                  expires_at <= now() AS "lapsed!"
           FROM exit_export_requests WHERE pid = $1 FOR UPDATE"#,
        pid,
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?;
    if request.requested_by == approver {
        return Err(super::record_rejection((
            StatusCode::FORBIDDEN,
            "an exit export is approved by an administrator other than the one who asked"
                .to_string(),
        )));
    }
    if request.approved_by.is_some() {
        return Err(super::unprocessable("this request is already approved"));
    }
    if request.lapsed {
        return Err(super::unprocessable("this request has lapsed"));
    }
    sqlx::query!(
        "UPDATE exit_export_requests SET approved_by = $2, approved_at = now() WHERE pid = $1",
        pid,
        approver,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "exit_export_request",
        pid,
        "exit_export_approved",
        Some(approver),
        Some(serde_json::json!({
            "reason": request.reason,
            "requested_by": request.requested_by,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(ExitExportRequest {
        pid,
        requested_by: request.requested_by,
        reason: request.reason,
        expires_at: request.expires_at,
        approved_by: Some(approver.to_string()),
    })
}

/// One table as its row count and a JSON array, built a row at a time so that only the text is held.
async fn read_table(conn: &mut PgConnection, table: &str) -> Result<(usize, String)> {
    // Only the values of `sensitive` custom fields are sealed; the rest are what was typed.
    let sealed_row = if table == "custom_field_values" {
        "EXISTS (SELECT 1 FROM custom_field_defs d \
         WHERE d.pid = t.field_pid AND d.sensitivity = 'sensitive')"
    } else {
        "true"
    };
    let columns = sealed_columns(table);
    let mut rows = sqlx::query_as::<_, (String, bool)>(AssertSqlSafe(format!(
        "SELECT row_to_json(t)::text, {sealed_row} FROM \"{table}\" t"
    )))
    .fetch(conn);
    let mut json = String::from("[");
    let mut count = 0_usize;
    while let Some((text, sealed)) = rows.try_next().await? {
        let mut row: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| Error::string(&e.to_string()))?;
        if sealed {
            unseal_row(&mut row, &columns)?;
        }
        if count > 0 {
            json.push(',');
        }
        json.push_str(&serde_json::to_string(&row).map_err(|e| Error::string(&e.to_string()))?);
        count = count.tally(1);
    }
    json.push(']');
    Ok((count, json))
}

/// Why a request that was good once no longer is.
const SPENT: &str = "this request has been used or has lapsed";

/// The reason and the second approver of `requested_by`'s own request `pid`, if it may still run.
async fn approval(pool: &PgPool, pid: uuid::Uuid, requested_by: &str) -> Result<(String, String)> {
    let request = sqlx::query!(
        r#"SELECT requested_by, reason, approved_by, exported_at IS NOT NULL AS "used!",
                  expires_at <= now() AS "lapsed!"
           FROM exit_export_requests WHERE pid = $1"#,
        pid,
    )
    .fetch_optional(pool)
    .await?
    .ok_or(Error::NotFound)?;
    if request.requested_by != requested_by {
        return Err(super::record_rejection((
            StatusCode::FORBIDDEN,
            "an exit export is run by the administrator who asked for it".to_string(),
        )));
    }
    let Some(second_approver) = request.approved_by else {
        return Err(super::unprocessable("this request has not been approved"));
    };
    if request.used || request.lapsed {
        return Err(super::unprocessable(SPENT));
    }
    Ok((request.reason, second_approver))
}

/// `POST /api/operations/exit-export` — whole-deployment export of every public domain table and
/// the audit trail, decrypted for the customer, with per-table and overall SHA-256 manifest
/// digests; run once by the administrator who asked, after a second one approved, and audited
/// (CRM-T285, CRM-R109). Every table is read in one read-only snapshot.
#[debug_handler]
async fn exit_export(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<ExitExportPayload>,
) -> Result<Response> {
    let requested_by = person(&caller)?.to_string();
    let request_pid = payload.request_pid;
    let pool = crate::db::pool(&ctx);
    let (reason, second_approver) = approval(pool, request_pid, &requested_by).await?;

    let mut snapshot = pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    let table_names: Vec<String> = sqlx::query(
        "SELECT table_name FROM information_schema.tables \
         WHERE table_schema = 'public' AND table_type = 'BASE TABLE' \
         ORDER BY table_name",
    )
    .fetch_all(&mut *snapshot)
    .await?
    .into_iter()
    .filter_map(|row| row.try_get::<String, _>("table_name").ok())
    .filter(|t| t != "_sqlx_migrations" && t != "axa_queue" && safe_table_ident(t))
    .collect();

    let mut manifest = Vec::with_capacity(table_names.len());
    let mut tables = BTreeMap::new();
    let mut total_rows = 0_usize;
    for table in table_names {
        let (row_count, json) = read_table(&mut snapshot, &table).await?;
        manifest.push(ExitTableManifest {
            table: table.clone(),
            row_count,
            sha256: sha256_hex(json.as_bytes()),
        });
        total_rows = total_rows.tally(row_count);
        let json = RawValue::from_string(json).map_err(|e| Error::string(&e.to_string()))?;
        tables.insert(table, json);
    }
    let deployment_id: Option<String> = sqlx::query_scalar("SELECT name FROM deployment LIMIT 1")
        .fetch_optional(&mut *snapshot)
        .await?;
    snapshot.commit().await?;

    let manifest_bytes =
        serde_json::to_vec(&manifest).map_err(|e| Error::string(&e.to_string()))?;
    let manifest_sha256 = sha256_hex(&manifest_bytes);
    let exported_at = crate::clock::now();
    let mut txn = pool.begin().await?;
    // One approval, one export: the second of two concurrent runs gets nothing.
    let taken = sqlx::query!(
        "UPDATE exit_export_requests SET exported_at = now() \
         WHERE pid = $1 AND exported_at IS NULL",
        request_pid,
    )
    .execute(&mut *txn)
    .await?
    .rows_affected();
    if taken == 0 {
        return Err(super::unprocessable(SPENT));
    }
    Audit::record_on(
        &mut txn,
        "exit_export_request",
        request_pid,
        "exit_exported",
        Some(&requested_by),
        Some(serde_json::json!({
            "reason": reason,
            "second_approver": second_approver,
            "tables": manifest.len(),
            "total_rows": total_rows,
            "manifest_sha256": manifest_sha256,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(ExitExportResponse {
        exported_at,
        deployment_id,
        requested_by,
        second_approver,
        manifest_sha256,
        manifest,
        tables,
        not_included: vec![
            "binary attachment files on the attachment storage volume (export by pid alongside this manifest)",
            "external envelope encryption to the customer's PGP/age public key (encrypt before transfer per operations runbook)",
        ],
    })
}

/// The operations routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/operations")
        .add("/jobs/waiting", get(waiting_jobs))
        .add("/jobs/{pid}/release", post(release_job))
        .add("/jobs/{pid}/clear", post(clear_job))
        .add("/residency", get(residency))
        .add("/exit-export/requests", post(request_exit_export))
        .add(
            "/exit-export/requests/{pid}/approve",
            post(approve_exit_export),
        )
        .add("/exit-export", post(exit_export))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_table_ident_accepts_snake_case_and_rejects_injection_shapes() {
        for good in ["contacts", "audit_logs", "table_2026"] {
            assert!(safe_table_ident(good), "{good:?} should be valid");
        }
        for bad in ["", "Contacts", "bad-name", "a b", "contacts; DROP TABLE x"] {
            assert!(!safe_table_ident(bad), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn sha256_hex_matches_fips_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn only_a_sealed_value_in_a_sealed_column_is_opened() {
        assert_eq!(sealed_columns("contacts"), ["preferred_channel"]);
        assert_eq!(
            sealed_columns("webhook_subscriptions"),
            ["secret", "previous_secret"]
        );
        assert!(sealed_columns("accounts").is_empty());

        let sealed_shape = format!("enc:v1:missing-key:{}", "A".repeat(38));
        let mut typed = serde_json::json!({
            "display_name": sealed_shape,
            "preferred_channel": "enc:v1:only a name",
        });
        let expected = typed.clone();
        unseal_row(&mut typed, &["preferred_channel"]).expect("typed text passes through");
        assert_eq!(typed, expected);

        let mut unopenable = serde_json::json!({ "preferred_channel": sealed_shape });
        assert!(unseal_row(&mut unopenable, &["preferred_channel"]).is_err());
    }
}
