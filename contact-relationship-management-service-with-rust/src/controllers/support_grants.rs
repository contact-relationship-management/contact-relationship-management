//! Customer-approved supplier support grant endpoints (CRM-T280, CRM-R103):
//! request, customer approval, early revoke by either side, per-record second approval,
//! listing, and full audit export of everything done under a grant.

use std::collections::HashMap;

use axa::prelude::*;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use super::{PidPath, invalid_field, record_rejection, unprocessable};
use crate::auth::{AuthUser, MaybeAuthUser};
use crate::db;
use crate::json::Json;
use crate::models::audit_logs::Model as Audit;
use crate::rules::absent::OrEmpty;
use crate::support_grants as rules;
use crate::time::Timestamp;

/// Body of `POST /api/support-grants`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RequestGrantPayload {
    /// Support ticket reference (required).
    ticket_ref: String,
    /// Written reason (20 to 500 characters).
    reason: String,
    /// Requested duration in minutes (default 240, max 480).
    #[serde(default)]
    minutes: Option<i64>,
    /// Optional supplier claim of approved country / vetting (recorded, not verified).
    #[serde(default)]
    vetting_claim: Option<String>,
}

/// Body of `POST /api/support-grants/{pid}/revoke`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RevokeGrantPayload {
    #[serde(default)]
    reason: Option<String>,
}

/// Body of `POST /api/support-grants/{pid}/record-approvals`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecordApprovalPayload {
    /// Entity kind (`account`, `contact`, `deal`, `lead`, `ticket`).
    entity: String,
    /// Record pid.
    entity_pid: Uuid,
    /// Written reason (20 to 500 characters).
    reason: String,
}

/// One per-record second approval on a support grant.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub(crate) struct SupportGrantRecordApproval {
    grant_pid: Uuid,
    entity: String,
    entity_pid: Uuid,
    reason: String,
    approved_at: Timestamp,
    approved_by: String,
}

/// One customer-approved support grant record.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct SupportGrantRecord {
    pid: Uuid,
    requester: String,
    ticket_ref: String,
    reason: String,
    minutes: i64,
    vetting_claim: Option<String>,
    requested_at: Timestamp,
    approved_at: Option<Timestamp>,
    approved_by: Option<String>,
    expires_at: Option<Timestamp>,
    revoked_at: Option<Timestamp>,
    revoked_by: Option<String>,
    revoke_reason: Option<String>,
    /// `pending`, `active`, `expired`, or `revoked`.
    status: &'static str,
    record_approvals: Vec<SupportGrantRecordApproval>,
}

/// `GET /api/support-grants` response.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct SupportGrantsList {
    pending: i64,
    active: i64,
    grants: Vec<SupportGrantRecord>,
}

/// One audit trail entry exported under a support grant.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct SupportGrantAuditEntry {
    id: i64,
    entity: String,
    entity_pid: Uuid,
    action: String,
    actor: Option<String>,
    created_at: Timestamp,
}

/// `GET /api/support-grants/{pid}/export` response (CRM-R103, CRM-R104).
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct SupportGrantExport {
    grant: SupportGrantRecord,
    audit_entries: Vec<SupportGrantAuditEntry>,
}

/// Derive the lifecycle status of a support grant at `now`.
fn grant_status(
    approved_at: Option<Timestamp>,
    expires_at: Option<Timestamp>,
    revoked_at: Option<Timestamp>,
    now: Timestamp,
) -> &'static str {
    if revoked_at.is_some() {
        "revoked"
    } else if approved_at.is_none() {
        "pending"
    } else if expires_at.is_some_and(|exp| exp > now) {
        "active"
    } else {
        "expired"
    }
}

/// Reload live approved, unrevoked support grants and per-record approvals from Postgres.
///
/// # Errors
///
/// When the database query fails.
pub async fn refresh(
    pool: &PgPool,
) -> std::result::Result<
    (
        HashMap<String, Timestamp>,
        HashMap<(String, String, Uuid), Timestamp>,
    ),
    sqlx::Error,
> {
    let now = crate::clock::now();
    let grants = sqlx::query!(
        "SELECT requester, max(expires_at) AS \"expires_at!\" FROM support_grants \
         WHERE approved_at IS NOT NULL AND revoked_at IS NULL AND expires_at > $1 \
         GROUP BY requester",
        now,
    )
    .fetch_all(pool)
    .await?;
    let live = grants
        .into_iter()
        .map(|row| (row.requester, row.expires_at))
        .collect();
    let rec_rows = sqlx::query!(
        "SELECT g.requester, r.entity, r.entity_pid, g.expires_at AS \"expires_at!\" \
         FROM support_grant_record_approvals r \
         JOIN support_grants g ON g.pid = r.grant_pid \
         WHERE g.approved_at IS NOT NULL AND g.revoked_at IS NULL AND g.expires_at > $1",
        now,
    )
    .fetch_all(pool)
    .await?;
    let records = rec_rows
        .into_iter()
        .map(|r| ((r.requester, r.entity, r.entity_pid), r.expires_at))
        .collect();
    Ok((live, records))
}

/// Reload the live grants into this process. A reload that fails leaves none: a grant that cannot be
/// checked is not honoured (CRM-R103).
///
/// # Errors
///
/// When the database query fails.
pub async fn reload(pool: &PgPool) -> std::result::Result<(), sqlx::Error> {
    let registry = rules::registry();
    let seen = registry.revocations();
    match refresh(pool).await {
        Ok((live, records)) => {
            registry.replace_after(seen, live, records);
            Ok(())
        }
        Err(error) => {
            registry.replace(HashMap::new(), HashMap::new());
            Err(error)
        }
    }
}

async fn sync_registry(pool: &PgPool) {
    if let Err(error) = reload(pool).await {
        tracing::warn!(%error, "support grant registry refresh failed");
    }
}

async fn load_grant(pool: &PgPool, pid: Uuid, now: Timestamp) -> Result<SupportGrantRecord> {
    let row = sqlx::query!(
        "SELECT pid, requester, ticket_ref, reason, minutes, vetting_claim, \
           requested_at, approved_at, approved_by, expires_at, \
           revoked_at, revoked_by, revoke_reason \
         FROM support_grants WHERE pid = $1",
        pid,
    )
    .fetch_optional(pool)
    .await?
    .ok_or(Error::NotFound)?;
    let approvals = sqlx::query_as!(
        SupportGrantRecordApproval,
        "SELECT grant_pid, entity, entity_pid, reason, approved_at, approved_by \
         FROM support_grant_record_approvals WHERE grant_pid = $1 ORDER BY id",
        pid,
    )
    .fetch_all(pool)
    .await?;
    Ok(SupportGrantRecord {
        pid: row.pid,
        requester: row.requester,
        ticket_ref: row.ticket_ref,
        reason: row.reason,
        minutes: row.minutes,
        vetting_claim: row.vetting_claim,
        requested_at: row.requested_at,
        approved_at: row.approved_at,
        approved_by: row.approved_by,
        expires_at: row.expires_at,
        revoked_at: row.revoked_at,
        revoked_by: row.revoked_by,
        revoke_reason: row.revoke_reason,
        status: grant_status(row.approved_at, row.expires_at, row.revoked_at, now),
        record_approvals: approvals,
    })
}

/// `POST /api/support-grants` — request a time-limited support grant (grants no access until a
/// named customer administrator approves it; CRM-R103).
#[debug_handler]
async fn request_grant(
    State(ctx): State<AppContext>,
    AuthUser(claims): AuthUser,
    Json(payload): Json<RequestGrantPayload>,
) -> Result<Response> {
    let valid = rules::validate_request(
        &payload.ticket_ref,
        &payload.reason,
        payload.minutes,
        payload.vetting_claim.as_deref(),
    )
    .map_err(|e| invalid_field(e.field(), &e.to_string()))?;
    let now = crate::clock::now();
    let pid = Uuid::new_v4();
    let pool = db::pool(&ctx);
    let mut txn = pool.begin().await?;
    sqlx::query!(
        "INSERT INTO support_grants \
           (pid, requester, ticket_ref, reason, minutes, vetting_claim, requested_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
        pid,
        claims.sub,
        valid.ticket_ref,
        valid.reason,
        valid.minutes,
        valid.vetting_claim,
        now,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "support_grant",
        pid,
        "support_grant_requested",
        Some(&claims.sub),
        Some(serde_json::json!({
            "ticket_ref": valid.ticket_ref,
            "minutes": valid.minutes,
            "vetting_claim": valid.vetting_claim,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(load_grant(pool, pid, now).await?)
}

/// `GET /api/support-grants` — list support grants (pending and active first, newest first;
/// admin/service tier).
#[debug_handler]
async fn list_grants(State(ctx): State<AppContext>) -> Result<Response> {
    let pool = db::pool(&ctx);
    let now = crate::clock::now();
    let rows = sqlx::query!(
        "SELECT pid, requester, ticket_ref, reason, minutes, vetting_claim, \
           requested_at, approved_at, approved_by, expires_at, \
           revoked_at, revoked_by, revoke_reason \
         FROM support_grants \
         ORDER BY (approved_at IS NULL AND revoked_at IS NULL) DESC, \
                  (approved_at IS NOT NULL AND revoked_at IS NULL AND expires_at > $1) DESC, \
                  id DESC LIMIT 200",
        now,
    )
    .fetch_all(pool)
    .await?;
    let pids: Vec<Uuid> = rows.iter().map(|r| r.pid).collect();
    let approvals = sqlx::query_as!(
        SupportGrantRecordApproval,
        "SELECT grant_pid, entity, entity_pid, reason, approved_at, approved_by \
         FROM support_grant_record_approvals WHERE grant_pid = ANY($1) ORDER BY id",
        &pids,
    )
    .fetch_all(pool)
    .await?;
    let mut by_grant: HashMap<Uuid, Vec<SupportGrantRecordApproval>> = HashMap::new();
    for item in approvals {
        by_grant.entry(item.grant_pid).or_default().push(item);
    }
    let pending = sqlx::query_scalar!(
        "SELECT count(*) AS \"n!\" FROM support_grants \
         WHERE approved_at IS NULL AND revoked_at IS NULL"
    )
    .fetch_one(pool)
    .await?;
    let active = sqlx::query_scalar!(
        "SELECT count(*) AS \"n!\" FROM support_grants \
         WHERE approved_at IS NOT NULL AND revoked_at IS NULL AND expires_at > $1",
        now,
    )
    .fetch_one(pool)
    .await?;
    let grants = rows
        .into_iter()
        .map(|row| SupportGrantRecord {
            status: grant_status(row.approved_at, row.expires_at, row.revoked_at, now),
            record_approvals: by_grant.remove(&row.pid).or_empty(),
            pid: row.pid,
            requester: row.requester,
            ticket_ref: row.ticket_ref,
            reason: row.reason,
            minutes: row.minutes,
            vetting_claim: row.vetting_claim,
            requested_at: row.requested_at,
            approved_at: row.approved_at,
            approved_by: row.approved_by,
            expires_at: row.expires_at,
            revoked_at: row.revoked_at,
            revoked_by: row.revoked_by,
            revoke_reason: row.revoke_reason,
        })
        .collect();
    format::json(SupportGrantsList {
        pending,
        active,
        grants,
    })
}

/// `POST /api/support-grants/{pid}/approve` — customer administrator approves a pending grant,
/// starting its clock and activating `env.support_grant=true` (CRM-R103).
#[debug_handler]
async fn approve_grant(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let now = crate::clock::now();
    let approver = caller.actor().unwrap_or("unauthenticated").to_string();
    let mut txn = pool.begin().await?;
    let row = sqlx::query!(
        "SELECT requester, minutes, approved_at, revoked_at \
         FROM support_grants WHERE pid = $1 FOR UPDATE",
        pid,
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?;
    rules::validate_approval(&row.requester, &approver)
        .map_err(|e| record_rejection((StatusCode::FORBIDDEN, e.to_string())))?;
    if row.revoked_at.is_some() {
        return Err(unprocessable("a revoked support grant cannot be approved"));
    }
    if row.approved_at.is_some() {
        return Err(unprocessable(
            "this support grant has already been approved",
        ));
    }
    let expires_at =
        rules::expiry(now, row.minutes).ok_or_else(|| unprocessable("invalid expiry"))?;
    sqlx::query!(
        "UPDATE support_grants SET approved_at = $2, approved_by = $3, expires_at = $4 \
         WHERE pid = $1",
        pid,
        now,
        approver,
        expires_at,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "support_grant",
        pid,
        "support_grant_approved",
        Some(&approver),
        Some(serde_json::json!({
            "requester": row.requester,
            "expires_at": expires_at,
        })),
    )
    .await?;
    txn.commit().await?;
    sync_registry(pool).await;
    format::json(load_grant(pool, pid, now).await?)
}

/// `POST /api/support-grants/{pid}/revoke` — revoke a pending or active grant early; allowed by
/// either the requester or a customer administrator/service caller (CRM-R103).
#[debug_handler]
async fn revoke_grant(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<RevokeGrantPayload>,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let now = crate::clock::now();
    let actor = caller.actor().unwrap_or("unauthenticated").to_string();
    let mut txn = pool.begin().await?;
    let row = sqlx::query!(
        "SELECT requester, revoked_at FROM support_grants WHERE pid = $1 FOR UPDATE",
        pid,
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?;
    let is_privileged = !crate::auth::require_auth()
        || caller.claims().is_some_and(|c| {
            c.attrs
                .get("svc")
                .is_some_and(|v| v.iter().any(|x| x == "true"))
                || c.attrs
                    .get("access")
                    .is_some_and(|v| v.iter().any(|x| x == "admin"))
        });
    if !is_privileged && row.requester != actor {
        return Err(record_rejection((
            StatusCode::FORBIDDEN,
            "only the requester or an administrator may revoke a support grant".to_string(),
        )));
    }
    if row.revoked_at.is_some() {
        return Err(unprocessable("this support grant is already revoked"));
    }
    let reason = payload
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    sqlx::query!(
        "UPDATE support_grants SET revoked_at = $2, revoked_by = $3, revoke_reason = $4 \
         WHERE pid = $1",
        pid,
        now,
        actor,
        reason,
    )
    .execute(&mut *txn)
    .await?;
    // Nothing the requester was let see stays open: a live read elevation of theirs ends too.
    let elevations = sqlx::query!(
        "UPDATE break_glass_grants SET expires_at = now() \
         WHERE subject = $1 AND expires_at > now()",
        row.requester,
    )
    .execute(&mut *txn)
    .await?
    .rows_affected();
    Audit::record_on(
        &mut txn,
        "support_grant",
        pid,
        "support_grant_revoked",
        Some(&actor),
        Some(serde_json::json!({
            "requester": row.requester, "elevations_ended": elevations,
        })),
    )
    .await?;
    txn.commit().await?;
    // Here first, whatever the reload below can do.
    rules::registry().revoke(&row.requester);
    crate::break_glass::registry().end(&row.requester);
    if let Some(shared) = crate::redis_store::global()
        && let Err(error) = shared.drop_grant(&row.requester).await
    {
        // It expires by itself; the supplier's support persona is never elevated by it.
        tracing::warn!(%error, "break-glass grant not removed from Redis");
    }
    sync_registry(pool).await;
    format::json(load_grant(pool, pid, now).await?)
}

/// `POST /api/support-grants/{pid}/record-approvals` — customer administrator grants a second
/// approval naming one specific record on an active support grant (CRM-R103).
#[debug_handler]
async fn approve_record(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<RecordApprovalPayload>,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let now = crate::clock::now();
    let approver = caller.actor().unwrap_or("unauthenticated").to_string();
    let mut txn = pool.begin().await?;
    let row = sqlx::query!(
        "SELECT requester, approved_at, expires_at, revoked_at \
         FROM support_grants WHERE pid = $1 FOR UPDATE",
        pid,
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?;
    if grant_status(row.approved_at, row.expires_at, row.revoked_at, now) != "active" {
        return Err(unprocessable(
            "per-record approval requires an active support grant",
        ));
    }
    let reason = rules::validate_record_approval(
        &row.requester,
        &approver,
        &payload.entity,
        &payload.reason,
    )
    .map_err(|e| match e {
        rules::ApprovalError::SelfApproval => {
            record_rejection((StatusCode::FORBIDDEN, e.to_string()))
        }
        rules::ApprovalError::InvalidEntity => invalid_field("entity", &e.to_string()),
        rules::ApprovalError::InvalidReason => invalid_field("reason", &e.to_string()),
    })?;
    sqlx::query!(
        "INSERT INTO support_grant_record_approvals \
           (grant_pid, entity, entity_pid, reason, approved_at, approved_by) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (grant_pid, entity, entity_pid) DO UPDATE SET \
           reason = EXCLUDED.reason, approved_at = EXCLUDED.approved_at, \
           approved_by = EXCLUDED.approved_by",
        pid,
        payload.entity,
        payload.entity_pid,
        reason,
        now,
        approver,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "support_grant",
        pid,
        "support_grant_record_approved",
        Some(&approver),
        Some(serde_json::json!({
            "entity": payload.entity,
            "entity_pid": payload.entity_pid,
        })),
    )
    .await?;
    txn.commit().await?;
    sync_registry(pool).await;
    format::json(SupportGrantRecordApproval {
        grant_pid: pid,
        entity: payload.entity,
        entity_pid: payload.entity_pid,
        reason,
        approved_at: now,
        approved_by: approver,
    })
}

/// `GET /api/support-grants/{pid}/export` — export a support grant, its per-record approvals,
/// and every audit trail entry acted by its requester while the grant was active (CRM-R103,
/// CRM-R104; read-audited).
#[debug_handler]
async fn export_grant(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let now = crate::clock::now();
    let grant = load_grant(pool, pid, now).await?;
    let audit_entries = if let (Some(start), Some(end)) =
        (grant.approved_at, grant.revoked_at.or(grant.expires_at))
    {
        // Anchor the export window to the grant's own `support_grant_approved` /
        // `support_grant_revoked` rows in `audit_logs` so clock skew between the
        // service host and PostgreSQL cannot drop entries acted under the grant.
        let approved_audit = sqlx::query!(
            "SELECT id, created_at FROM audit_logs \
             WHERE entity = 'support_grant' AND entity_pid = $1 \
               AND action = 'support_grant_approved' \
             ORDER BY id ASC LIMIT 1",
            pid,
        )
        .fetch_optional(pool)
        .await?;
        if let Some(approved_row) = approved_audit {
            let revoked_audit_id = if grant.revoked_at.is_some() {
                sqlx::query_scalar!(
                    "SELECT id FROM audit_logs \
                     WHERE entity = 'support_grant' AND entity_pid = $1 \
                       AND action = 'support_grant_revoked' \
                     ORDER BY id ASC LIMIT 1",
                    pid,
                )
                .fetch_optional(pool)
                .await?
            } else {
                None
            };
            let db_expires_at =
                rules::expiry(approved_row.created_at, grant.minutes).unwrap_or(end);
            sqlx::query_as!(
                SupportGrantAuditEntry,
                "SELECT id, entity, entity_pid, action, actor, created_at \
                 FROM audit_logs \
                 WHERE actor = $1 AND id > $2 AND ($3::bigint IS NULL OR id < $3) \
                   AND created_at <= $4 \
                 ORDER BY id",
                grant.requester,
                approved_row.id,
                revoked_audit_id,
                db_expires_at,
            )
            .fetch_all(pool)
            .await?
        } else {
            sqlx::query_as!(
                SupportGrantAuditEntry,
                "SELECT id, entity, entity_pid, action, actor, created_at \
                 FROM audit_logs \
                 WHERE actor = $1 AND created_at >= $2 AND created_at <= $3 \
                 ORDER BY id",
                grant.requester,
                start,
                end,
            )
            .fetch_all(pool)
            .await?
        }
    } else {
        Vec::new()
    };
    Audit::record_read_on(
        pool,
        "support_grant",
        pid,
        "support_grant_exported",
        caller.actor(),
        Some(serde_json::json!({ "audit_entries": audit_entries.len() })),
    )
    .await?;
    format::json(SupportGrantExport {
        grant,
        audit_entries,
    })
}

/// The support-grant routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/support-grants", post(request_grant))
        .add("/support-grants", get(list_grants))
        .add("/support-grants/{pid}/approve", post(approve_grant))
        .add("/support-grants/{pid}/revoke", post(revoke_grant))
        .add(
            "/support-grants/{pid}/record-approvals",
            post(approve_record),
        )
        .add("/support-grants/{pid}/export", get(export_grant))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_reload_that_fails_honours_no_grant() {
        // Nothing listens on port 1, so the reload cannot succeed.
        let pool = sqlx::postgres::PgPoolOptions::new()
            .acquire_timeout(std::time::Duration::from_millis(200))
            .connect_lazy("postgres://nobody:nothing@127.0.0.1:1/none")
            .unwrap();
        let requester = "unit-revoked-requester";
        let later = rules::expiry(crate::clock::now(), 30).unwrap();
        rules::registry().approve(requester, later);
        sync_registry(&pool).await;
        assert!(!rules::registry().active(requester, crate::clock::now()));
    }
}
