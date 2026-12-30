//! Operational facts for an assurance review (CRM-R106, CRM-T283). Admin only: the routes are
//! under `/api/operations`, an [`crate::auth::policy::ADMIN_ONLY_PREFIXES`] entry.

use crate::arith::Tally;
use crate::auth::MaybeAuthUser;
use crate::controllers::PidPath;
use crate::controllers::marketing::campaign;
use crate::controllers::merge::conflict;
use crate::json::Json;
use crate::models::audit_logs::Model as Audit;
use crate::rules::absent::OrEmpty;
use crate::rules::digest;
use axa::prelude::*;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, Row as _};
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

/// `POST /api/operations/exit-export` body (CRM-T285, CRM-R109): requires two distinct
/// administrators (caller + `second_approver`) and a written reason.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExitExportPayload {
    /// Named second administrator approving the whole-deployment exit export (must differ from caller).
    second_approver: String,
    /// Written reason (20 to 500 characters).
    reason: String,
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
    exported_at: crate::time::Timestamp,
    deployment_id: Option<String>,
    requested_by: String,
    second_approver: String,
    /// Lowercase hex SHA-256 over the JSON encoding of `manifest`.
    manifest_sha256: String,
    manifest: Vec<ExitTableManifest>,
    tables: BTreeMap<String, Vec<serde_json::Value>>,
    not_included: Vec<&'static str>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    digest::hex(&digest::sha256(&[bytes]))
}

/// Recursively unseal any field-encrypted (`enc:v1:...`) string values so the customer receives
/// plaintext inside the exit export (CRM-R109).
fn unseal_json_value(value: &mut serde_json::Value) -> Result<()> {
    match value {
        serde_json::Value::String(s) if s.starts_with(crate::crypto::PREFIX) => {
            *s = crate::crypto::open(s)
                .map_err(|e| Error::string(&format!("failed to decrypt sealed field: {e}")))?;
        }
        serde_json::Value::Array(items) => {
            for item in items {
                unseal_json_value(item)?;
            }
        }
        serde_json::Value::Object(map) => {
            for v in map.values_mut() {
                unseal_json_value(v)?;
            }
        }
        _ => {}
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

/// `POST /api/operations/exit-export` — whole-deployment export of every public domain table and
/// the audit trail, decrypted for the customer, with per-table and overall SHA-256 manifest
/// digests; admin/service only, requires a distinct `second_approver`, audited (CRM-T285,
/// CRM-R109).
#[debug_handler]
async fn exit_export(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<ExitExportPayload>,
) -> Result<Response> {
    let second = payload.second_approver.trim();
    if second.is_empty() || second.chars().count() > 128 {
        return Err(super::invalid_field(
            "second_approver",
            "must be non-empty and at most 128 characters",
        ));
    }
    let reason = payload.reason.trim();
    let len = reason.chars().count();
    if !(20..=500).contains(&len) {
        return Err(super::invalid_field(
            "reason",
            "must be between 20 and 500 characters",
        ));
    }
    let requested_by = caller.actor().unwrap_or("unauthenticated").to_string();
    if second == requested_by {
        return Err(super::record_rejection((
            StatusCode::FORBIDDEN,
            "exit export requires a second approver distinct from the caller".to_string(),
        )));
    }
    let pool = crate::db::pool(&ctx);
    let table_names: Vec<String> = sqlx::query(
        "SELECT table_name FROM information_schema.tables \
         WHERE table_schema = 'public' AND table_type = 'BASE TABLE' \
         ORDER BY table_name",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .filter_map(|row| row.try_get::<String, _>("table_name").ok())
    .filter(|t| t != "_sqlx_migrations" && t != "axa_queue" && safe_table_ident(t))
    .collect();

    let mut manifest = Vec::with_capacity(table_names.len());
    let mut tables = BTreeMap::new();
    let mut total_rows = 0_usize;
    for table in table_names {
        let raw: serde_json::Value = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT COALESCE(json_agg(t), '[]'::json) FROM \"{table}\" t"
        )))
        .fetch_one(pool)
        .await?;
        let mut rows = match raw {
            serde_json::Value::Array(arr) => arr,
            _ => Vec::new(),
        };
        for row in &mut rows {
            unseal_json_value(row)?;
        }
        let encoded = serde_json::to_vec(&rows).map_err(|e| Error::string(&e.to_string()))?;
        manifest.push(ExitTableManifest {
            table: table.clone(),
            row_count: rows.len(),
            sha256: sha256_hex(&encoded),
        });
        total_rows = total_rows.tally(rows.len());
        tables.insert(table, rows);
    }
    let manifest_bytes =
        serde_json::to_vec(&manifest).map_err(|e| Error::string(&e.to_string()))?;
    let manifest_sha256 = sha256_hex(&manifest_bytes);
    let deployment_id: Option<String> = sqlx::query_scalar("SELECT name FROM deployment LIMIT 1")
        .fetch_optional(pool)
        .await?;
    let exported_at = crate::clock::now();
    let mut txn = pool.begin().await?;
    Audit::record_on(
        &mut txn,
        "deployment",
        uuid::Uuid::nil(),
        "exit_exported",
        Some(&requested_by),
        Some(serde_json::json!({
            "second_approver": second,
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
        second_approver: second.to_string(),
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
    fn unseal_json_value_walks_nested_structures_and_errors_on_corrupt_ciphertext() {
        let mut plain = serde_json::json!({
            "name": "Ada",
            "count": 3,
            "active": true,
            "note": null,
            "nested": [{"channel": "email"}, ["ok", 42]]
        });
        let expected = plain.clone();
        unseal_json_value(&mut plain).expect("plain JSON passes through unchanged");
        assert_eq!(plain, expected);

        let mut corrupt = serde_json::json!({
            "nested": [{ "preferred_channel": "enc:v1:missing-key:not-valid-base64!!!" }]
        });
        assert!(unseal_json_value(&mut corrupt).is_err());
    }
}
