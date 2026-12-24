//! Quotas, commission plans and attainment (CRM-R59).
//!
//! `/api/commission-plans` and `/api/quotas` are kept by hand and audited; `GET
//! /api/quotas/attainment` reads the won deals against them. All three are admin-only (see
//! [`crate::auth::policy::ADMIN_ONLY_PREFIXES`]): what a person is paid is neither theirs to set
//! nor everyone's to read.
//!
//! Everything runs on `sqlx` (CRM-D24, CRM-T206); the attainment read, [`standings`], since
//! CRM-T215, with the organization's zone bound in place of written into its SQL.

use crate::arith::OrOverflow;
use crate::arith::Tally;
use std::collections::BTreeMap;

use crate::time::Date;
use axa::prelude::*;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use super::merge::conflict;
use super::views::owner_of;
use super::{PidPath, PidRef};
use crate::auth::MaybeAuthUser;
use crate::db;
use crate::json::Json;
use crate::models::audit_logs::Model as Audit;
use crate::rules::analytics::Ratio;
use crate::rules::fx;
use crate::rules::quota::{self, Band, Tier};
use crate::rules::user_ref;
use crate::validation::Problems;

/// Most rows listed.
const MAX_LISTED: i64 = 1000;
/// Longest period a quota may cover, in days.
const MAX_PERIOD_DAYS: i64 = 366;

// ------------------------------------------------------------------ plans

/// `PUT /api/commission-plans` body: sets the plan of that name (any case), replacing its tiers.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "CommissionPlanPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct PlanPayload {
    /// Its name, unique in any case.
    name: String,
    /// The tiers, marginal: the first starts at `0` and each starts above the one before.
    tiers: Vec<Tier>,
}

/// A commission plan.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "CommissionPlan")]
pub(crate) struct PlanView {
    pid: Uuid,
    name: String,
    tiers: Vec<Tier>,
    /// How many quotas are paid under it.
    quotas: i64,
    /// Who set it.
    set_by: String,
}

/// A plan row with how many quotas use it.
struct PlanRow {
    pid: Uuid,
    name: String,
    tiers: serde_json::Value,
    set_by: String,
    in_use: i64,
}

impl TryFrom<PlanRow> for PlanView {
    type Error = Error;

    fn try_from(row: PlanRow) -> Result<Self> {
        Ok(Self {
            pid: row.pid,
            name: row.name,
            tiers: serde_json::from_value(row.tiers).map_err(|e| Error::string(&e.to_string()))?,
            quotas: row.in_use,
            set_by: row.set_by,
        })
    }
}

/// `GET /api/commission-plans` — the plans, by name.
#[debug_handler]
async fn list_plans(State(ctx): State<AppContext>) -> Result<Response> {
    let rows = sqlx::query_as!(
        PlanRow,
        "SELECT p.pid, p.name, p.tiers, p.set_by, \
                (SELECT count(*) FROM quotas q WHERE q.plan_pid = p.pid) AS \"in_use!\" \
         FROM commission_plans p ORDER BY lower(p.name) LIMIT $1",
        MAX_LISTED
    )
    .fetch_all(db::pool(&ctx))
    .await?;
    format::json(
        rows.into_iter()
            .map(PlanView::try_from)
            .collect::<Result<Vec<_>>>()?,
    )
}

/// `PUT /api/commission-plans` — set a plan; audited.
#[debug_handler]
async fn set_plan(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<PlanPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    let name = quota::name(&payload.name)
        .map_err(|why| problems.push_field("name", why))
        .ok();
    if let Err(why) = quota::check_tiers(&payload.tiers) {
        problems.push_field("tiers", why);
    }
    problems.finish()?;
    let Some(name) = name else {
        return Err(super::unprocessable("the plan cannot be set"));
    };
    let who = owner_of(&caller)?;
    let tiers = serde_json::to_value(&payload.tiers).map_err(|e| Error::string(&e.to_string()))?;
    let mut txn = db::pool(&ctx).begin().await?;
    let row = sqlx::query_as!(
        PlanRow,
        "WITH p AS ( \
           INSERT INTO commission_plans (pid, name, tiers, set_by) \
           VALUES ($1, $2, $3::jsonb, $4) \
           ON CONFLICT ((lower(name))) DO UPDATE SET name = EXCLUDED.name, \
             tiers = EXCLUDED.tiers, set_by = EXCLUDED.set_by, updated_at = now() \
           RETURNING * ) \
         SELECT p.pid AS \"pid!\", p.name AS \"name!\", p.tiers AS \"tiers!\", \
                p.set_by AS \"set_by!\", \
                (SELECT count(*) FROM quotas q WHERE q.plan_pid = p.pid) AS \"in_use!\" \
         FROM p",
        Uuid::new_v4(),
        name.as_str(),
        tiers,
        who,
    )
    .fetch_one(&mut *txn)
    .await?;
    let pid = row.pid;
    let made = PlanView::try_from(row)?;
    Audit::record_on(
        &mut txn,
        "commission_plan",
        pid,
        "set",
        caller.actor(),
        Some(serde_json::json!({ "name": made.name, "tiers": made.tiers })),
    )
    .await?;
    txn.commit().await?;
    format::json(made)
}

/// `DELETE /api/commission-plans/{pid}` — remove a plan no quota uses; audited. `404` when there is
/// none, `409` when a quota is paid under it.
#[debug_handler]
async fn remove_plan(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let mut txn = db::pool(&ctx).begin().await?;
    let row = sqlx::query_as!(
        PlanRow,
        "SELECT p.pid, p.name, p.tiers, p.set_by, \
                (SELECT count(*) FROM quotas q WHERE q.plan_pid = p.pid) AS \"in_use!\" \
         FROM commission_plans p WHERE p.pid = $1 FOR UPDATE OF p",
        pid
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?;
    let plan = PlanView::try_from(row)?;
    if plan.quotas > 0 {
        return Err(conflict("a quota is still paid under this plan"));
    }
    sqlx::query!("DELETE FROM commission_plans WHERE pid = $1", pid)
        .execute(&mut *txn)
        .await?;
    Audit::record_on(
        &mut txn,
        "commission_plan",
        pid,
        "deleted",
        caller.actor(),
        Some(serde_json::json!({ "name": plan.name })),
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

// ----------------------------------------------------------------- quotas

/// `PUT /api/quotas` body: sets the quota of a worker for a period in a currency, replacing any
/// already there for exactly that period.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "QuotaPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct QuotaPayload {
    /// The user, `person:<id>` (`worker:` is read as `person:`, CRM-D18).
    owner_ref: String,
    /// First day of the period.
    period_from: Date,
    /// Last day of the period, inclusive; at most 366 days after the first.
    period_to: Date,
    /// An ISO 4217 code (CRM-T168).
    currency: String,
    /// What is to be won, in minor units; above zero.
    amount_minor: i64,
    /// The commission plan it is paid under, if any.
    #[schemars(with = "Option<uuid::Uuid>")]
    plan_pid: Option<Uuid>,
}

/// A quota.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "Quota")]
pub(crate) struct QuotaView {
    pid: Uuid,
    owner_ref: String,
    period_from: Date,
    period_to: Date,
    currency: String,
    amount_minor: i64,
    /// `amount_minor` as exact decimal text, for a client whose numbers lose integers past 2^53
    /// (CRM-T398).
    amount_minor_text: String,
    plan_pid: Option<Uuid>,
    set_by: String,
}

impl QuotaView {
    /// The view of a row; `currency` is `char(3)`, so it is trimmed.
    fn trimmed(mut self) -> Self {
        self.currency = self.currency.trim().to_string();
        self
    }
}

/// What `GET /api/quotas` may be asked.
#[derive(Debug, Deserialize)]
struct QuotaQuery {
    /// Only this worker's quotas.
    owner_ref: Option<String>,
}

/// `GET /api/quotas?owner_ref=` — the quotas, latest period first.
#[debug_handler]
async fn list_quotas(
    State(ctx): State<AppContext>,
    axa::extract::Query(query): axa::extract::Query<QuotaQuery>,
) -> Result<Response> {
    let rows = sqlx::query_as!(
        QuotaView,
        "SELECT pid, owner_ref, period_from, period_to, currency, amount_minor, \
                amount_minor::text AS \"amount_minor_text!\", plan_pid, set_by \
         FROM quotas WHERE ($1::text IS NULL OR owner_ref = $1) \
         ORDER BY period_from DESC, owner_ref, currency LIMIT $2",
        user_ref::normalise_opt(query.owner_ref),
        MAX_LISTED,
    )
    .fetch_all(db::pool(&ctx))
    .await?;
    format::json(rows.into_iter().map(QuotaView::trimmed).collect::<Vec<_>>())
}

/// Hold the quotas of a seller in a currency until the transaction ends, so of two overlapping ones set
/// at once the second sees the first (CRM-T427).
async fn hold_quotas(conn: &mut PgConnection, owner_ref: &str, currency: &str) -> Result<()> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended('quota ' || $1 || ' ' || $2, 427)) \
         IS NULL AS locked",
        owner_ref,
        currency,
    )
    .fetch_one(conn)
    .await?;
    Ok(())
}

/// `PUT /api/quotas` — set a quota; audited.
#[debug_handler]
async fn set_quota(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(mut payload): Json<QuotaPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    payload.owner_ref = user_ref::normalise(&payload.owner_ref);
    problems.require_user("owner_ref", &payload.owner_ref);
    let currency = fx::currency(&payload.currency)
        .map_err(|why| problems.push_field("currency", why))
        .ok();
    if payload.amount_minor <= 0 {
        problems.push_field("amount_minor", "a quota is more than zero");
    }
    if payload.period_to < payload.period_from {
        problems.push_field("period_to", "the period ends before it starts");
    } else if crate::time::whole_days(payload.period_to.duration_since(payload.period_from))
        >= MAX_PERIOD_DAYS
    {
        problems.push_field(
            "period_to",
            format!("a period is at most {MAX_PERIOD_DAYS} days"),
        );
    }
    problems.finish()?;
    let Some(currency) = currency else {
        return Err(super::unprocessable("the quota cannot be set"));
    };

    let who = owner_of(&caller)?;
    let mut txn = db::pool(&ctx).begin().await?;
    hold_quotas(&mut txn, &payload.owner_ref, currency.as_str()).await?;
    let mut later = Problems::new();
    if let Some(plan) = payload.plan_pid
        && sqlx::query_scalar!(
            "SELECT 1 AS \"one!\" FROM commission_plans WHERE pid = $1",
            plan
        )
        .fetch_optional(&mut *txn)
        .await?
        .is_none()
    {
        later.push_field("plan_pid", "there is no such plan");
    }
    // One quota covers a day for a worker and currency, so attainment is never ambiguous.
    if sqlx::query_scalar!(
        "SELECT 1 AS \"one!\" FROM quotas WHERE owner_ref = $1 AND currency = $2 \
           AND period_from <= $4 AND period_to >= $3 \
           AND NOT (period_from = $3 AND period_to = $4)",
        payload.owner_ref,
        currency.as_str(),
        payload.period_from,
        payload.period_to,
    )
    .fetch_optional(&mut *txn)
    .await?
    .is_some()
    {
        later.push_field(
            "period_from",
            "overlaps another quota of this worker in this currency",
        );
    }
    later.finish()?;
    let made = sqlx::query_as!(
        QuotaView,
        "INSERT INTO quotas (pid, owner_ref, period_from, period_to, currency, \
                             amount_minor, plan_pid, set_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
         ON CONFLICT (owner_ref, period_from, period_to, currency) DO UPDATE SET \
           amount_minor = EXCLUDED.amount_minor, plan_pid = EXCLUDED.plan_pid, \
           set_by = EXCLUDED.set_by, updated_at = now() \
         RETURNING pid, owner_ref, period_from, period_to, currency, amount_minor, \
                   amount_minor::text AS \"amount_minor_text!\", plan_pid, set_by",
        Uuid::new_v4(),
        payload.owner_ref,
        payload.period_from,
        payload.period_to,
        currency.as_str(),
        payload.amount_minor,
        payload.plan_pid,
        who,
    )
    .fetch_one(&mut *txn)
    .await?
    .trimmed();
    Audit::record_on(
        &mut txn,
        "quota",
        made.pid,
        "set",
        caller.actor(),
        Some(serde_json::json!({
            "owner_ref": made.owner_ref, "period_from": made.period_from,
            "period_to": made.period_to, "currency": made.currency,
            "amount_minor": made.amount_minor, "plan_pid": made.plan_pid,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(made)
}

/// `DELETE /api/quotas/{pid}` — remove a quota; audited. `404` when there is none.
#[debug_handler]
async fn remove_quota(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let mut txn = db::pool(&ctx).begin().await?;
    let gone = sqlx::query_as!(
        QuotaView,
        "DELETE FROM quotas WHERE pid = $1 \
         RETURNING pid, owner_ref, period_from, period_to, currency, amount_minor, \
                   amount_minor::text AS \"amount_minor_text!\", plan_pid, set_by",
        pid
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?
    .trimmed();
    Audit::record_on(
        &mut txn,
        "quota",
        pid,
        "deleted",
        caller.actor(),
        Some(serde_json::json!({
            "owner_ref": gone.owner_ref, "period_from": gone.period_from,
            "period_to": gone.period_to, "currency": gone.currency,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

// ----------------------------------------------------------------- splits

/// Most workers a deal may be split between.
const MAX_SHARES: usize = 8;

/// One worker's share of a deal.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "DealShare")]
#[serde(deny_unknown_fields)]
pub(crate) struct Share {
    /// The user, `person:<id>` (`worker:` is read as `person:`, CRM-D18).
    owner_ref: String,
    /// Their share in basis points, 1 to 10000.
    share_bps: u32,
}

/// `PUT /api/quotas/splits/{pid}` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "DealSplitPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct SplitPayload {
    /// Who is credited with the deal when it is won; the shares add up to 10000 and name each
    /// worker once. At most 8.
    shares: Vec<Share>,
}

/// How a deal is credited for quotas.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "DealSplit")]
pub(crate) struct SplitView {
    deal_pid: Uuid,
    /// Empty when the deal is credited wholly to its owner.
    shares: Vec<Share>,
}

async fn shares_of(pool: &PgPool, deal: Uuid) -> Result<Vec<Share>> {
    sqlx::query!(
        "SELECT owner_ref, share_bps FROM deal_splits WHERE deal_pid = $1 ORDER BY id",
        deal,
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|r| {
        Ok(Share {
            owner_ref: r.owner_ref,
            // A stored share below zero is corrupt data, not an empty share (RCA-IN-6).
            share_bps: u32::try_from(r.share_bps).ok().or_overflow("share_bps")?,
        })
    })
    .collect()
}

/// A deal's split.
async fn shares(conn: &mut PgConnection, deal: Uuid) -> Result<Vec<Share>> {
    sqlx::query!(
        "SELECT owner_ref, share_bps FROM deal_splits WHERE deal_pid = $1 ORDER BY id",
        deal
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .map(|r| {
        Ok(Share {
            owner_ref: r.owner_ref,
            share_bps: u32::try_from(r.share_bps).ok().or_overflow("share_bps")?,
        })
    })
    .collect()
}

/// Check that `deal` exists and `caller` is allowed `action` on it, holding the deal for a write so
/// that two changes to its split or clawbacks run one after the other (CRM-T427); when `need_unmasked` is true,
/// also refuse callers whose read of the deal is masked (clawbacks expose/oracle deal amounts).
async fn authorize_deal(
    conn: &mut PgConnection,
    caller: &MaybeAuthUser,
    deal_pid: Uuid,
    action: authentication_verifier::Action,
    need_unmasked: bool,
) -> Result<()> {
    let deal = if action == authentication_verifier::Action::Write {
        crate::models::rows::deal_for_update(&mut *conn, deal_pid).await?
    } else {
        crate::models::rows::deal(&mut *conn, deal_pid).await?
    }
    .ok_or(Error::NotFound)?;
    let attrs = crate::auth::deal_resource_attrs(&deal);
    let obligations =
        crate::auth::authorize_record(caller, action, &attrs).map_err(super::record_rejection)?;
    if need_unmasked {
        let masked = if action == authentication_verifier::Action::Read {
            obligations.iter().any(|o| o == "mask")
        } else {
            crate::auth::authorize_record(caller, authentication_verifier::Action::Read, &attrs)
                .map_or(true, |obs| obs.iter().any(|o| o == "mask"))
        };
        if masked {
            return Err(super::record_rejection((
                axum::http::StatusCode::FORBIDDEN,
                "deal clawbacks disclose deal amounts and need an unmasked read".to_string(),
            )));
        }
    }
    Ok(())
}

/// `GET /api/quotas/splits/{pid}` — how a deal is credited. `404` for an unknown deal.
#[debug_handler]
async fn get_split(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let mut conn = db::pool(&ctx).acquire().await?;
    authorize_deal(
        &mut conn,
        &caller,
        pid,
        authentication_verifier::Action::Read,
        false,
    )
    .await?;
    format::json(SplitView {
        deal_pid: pid,
        shares: shares(&mut conn, pid).await?,
    })
}

/// `PUT /api/quotas/splits/{pid}` — credit a deal to several workers, replacing any earlier
/// split; audited (CRM-R65).
#[debug_handler]
async fn set_split(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(mut payload): Json<SplitPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    if payload.shares.is_empty() || payload.shares.len() > MAX_SHARES {
        problems.push_field("shares", format!("from 1 to {MAX_SHARES} workers"));
    }
    for share in &mut payload.shares {
        share.owner_ref = user_ref::normalise(&share.owner_ref);
    }
    for share in &payload.shares {
        problems.require_user("shares", &share.owner_ref);
        if !(1..=10_000).contains(&share.share_bps) {
            problems.push_field("shares", "a share is from 1 to 10000 basis points");
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    if !payload
        .shares
        .iter()
        .all(|s| seen.insert(s.owner_ref.as_str()))
    {
        problems.push_field("shares", "names a worker twice");
    }
    if payload
        .shares
        .iter()
        .try_fold(0_u64, |sum, s| sum.checked_add(u64::from(s.share_bps)))
        != Some(10_000)
    {
        problems.push_field("shares", "the shares add up to 10000");
    }
    problems.finish()?;
    let who = owner_of(&caller)?;
    let mut txn = db::pool(&ctx).begin().await?;
    authorize_deal(
        &mut txn,
        &caller,
        pid,
        authentication_verifier::Action::Write,
        false,
    )
    .await?;
    sqlx::query!("DELETE FROM deal_splits WHERE deal_pid = $1", pid)
        .execute(&mut *txn)
        .await?;
    for share in &payload.shares {
        sqlx::query!(
            "INSERT INTO deal_splits (deal_pid, owner_ref, share_bps, set_by) VALUES ($1, $2, $3, $4)",
            pid,
            share.owner_ref,
            i32::try_from(share.share_bps).ok().or_overflow("share_bps")?,
            who,
        )
        .execute(&mut *txn)
        .await?;
    }
    Audit::record_on(
        &mut txn,
        "deal_split",
        pid,
        "set",
        caller.actor(),
        Some(serde_json::json!({ "shares": payload.shares })),
    )
    .await?;
    txn.commit().await?;
    format::json(SplitView {
        deal_pid: pid,
        shares: payload.shares,
    })
}

/// `DELETE /api/quotas/splits/{pid}` — credit the deal wholly to its owner again; audited.
/// `404` when it was not split.
#[debug_handler]
async fn remove_split(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let mut txn = db::pool(&ctx).begin().await?;
    authorize_deal(
        &mut txn,
        &caller,
        pid,
        authentication_verifier::Action::Write,
        false,
    )
    .await?;
    let gone = sqlx::query!("DELETE FROM deal_splits WHERE deal_pid = $1", pid)
        .execute(&mut *txn)
        .await?;
    if gone.rows_affected() == 0 {
        return Err(Error::NotFound);
    }
    Audit::record_on(&mut txn, "deal_split", pid, "deleted", caller.actor(), None).await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

// -------------------------------------------------------------- clawbacks

/// Longest reason, in characters.
const MAX_REASON: usize = 200;

/// `PUT /api/quotas/clawbacks/{pid}` body (the deal's pid).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "ClawbackPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct ClawbackPayload {
    /// The user (`person:<id>`; `worker:` is read as `person:`, CRM-D18) whose credit for the deal
    /// is reduced.
    owner_ref: String,
    /// What is taken back, in minor units: above zero and no more than their credit for the deal.
    amount_minor: i64,
    /// Why, up to 200 characters.
    reason: Option<String>,
}

/// A clawback.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "Clawback")]
pub(crate) struct ClawbackView {
    owner_ref: String,
    amount_minor: i64,
    reason: Option<String>,
    set_by: String,
}

/// What `DELETE /api/quotas/clawbacks/{pid}` is asked.
#[derive(Debug, Deserialize)]
struct ClawbackQuery {
    owner_ref: String,
}

/// What a worker is credited for a won, live deal before any clawback: `(currency, minor units)`,
/// or `None` when the deal is not won or does not credit them.
async fn credit_of(
    conn: &mut PgConnection,
    deal: Uuid,
    owner: &str,
) -> Result<Option<(String, i64)>> {
    let Some(row) = sqlx::query!(
        "SELECT trim(currency) AS \"currency!\", amount_minor, owner_ref FROM deals \
         WHERE pid = $1 AND won AND deleted_at IS NULL",
        deal
    )
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(None);
    };
    let split = shares(conn, deal).await?;
    let part = if split.is_empty() {
        (row.owner_ref.as_deref() == Some(owner)).then_some(row.amount_minor)
    } else {
        let bps: Vec<u32> = split.iter().map(|s| s.share_bps).collect();
        split
            .iter()
            .position(|s| s.owner_ref == owner)
            .and_then(|i| quota::split(row.amount_minor, &bps)?.get(i).copied())
    };
    Ok(part.map(|p| (row.currency, p)))
}

async fn clawbacks_of(conn: &mut PgConnection, deal: Uuid) -> Result<Vec<ClawbackView>> {
    Ok(sqlx::query_as!(
        ClawbackView,
        "SELECT owner_ref, amount_minor, reason, set_by FROM deal_clawbacks \
         WHERE deal_pid = $1 ORDER BY id",
        deal
    )
    .fetch_all(conn)
    .await?)
}

/// `GET /api/quotas/clawbacks/{pid}` — what has been taken back on a deal. `404` for an unknown
/// deal.
#[debug_handler]
async fn get_clawbacks(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let mut conn = db::pool(&ctx).acquire().await?;
    authorize_deal(
        &mut conn,
        &caller,
        pid,
        authentication_verifier::Action::Read,
        true,
    )
    .await?;
    format::json(clawbacks_of(&mut conn, pid).await?)
}

/// `PUT /api/quotas/clawbacks/{pid}` — take an amount back from one worker's credit for a won
/// deal, replacing their earlier clawback on it; audited (CRM-R68).
#[debug_handler]
async fn set_clawback(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(mut payload): Json<ClawbackPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    payload.owner_ref = user_ref::normalise(&payload.owner_ref);
    problems.require_user("owner_ref", &payload.owner_ref);
    if payload.amount_minor < 1 {
        problems.push_field("amount_minor", "above zero");
    }
    let reason = payload
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty());
    if reason.is_some_and(|r| r.chars().count() > MAX_REASON) {
        problems.push_field("reason", format!("up to {MAX_REASON} characters"));
    }
    problems.finish()?;
    let who = owner_of(&caller)?;
    let mut txn = db::pool(&ctx).begin().await?;
    authorize_deal(
        &mut txn,
        &caller,
        pid,
        authentication_verifier::Action::Write,
        true,
    )
    .await?;
    let Some((_, credit)) = credit_of(&mut txn, pid, &payload.owner_ref).await? else {
        return Err(super::unprocessable(
            "/owner_ref: the deal is not won, or does not credit that worker",
        ));
    };
    if payload.amount_minor > credit {
        return Err(super::unprocessable(
            "/amount_minor: no more than the worker's credit for the deal",
        ));
    }
    sqlx::query!(
        "INSERT INTO deal_clawbacks (deal_pid, owner_ref, amount_minor, reason, set_by) \
         VALUES ($1, $2, $3, $4, $5) \
         ON CONFLICT (deal_pid, owner_ref) DO UPDATE SET amount_minor = EXCLUDED.amount_minor, \
           reason = EXCLUDED.reason, set_by = EXCLUDED.set_by",
        pid,
        payload.owner_ref,
        payload.amount_minor,
        reason,
        who,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "deal_clawback",
        pid,
        "set",
        caller.actor(),
        Some(serde_json::json!({
            "owner_ref": payload.owner_ref, "amount_minor": payload.amount_minor, "reason": reason
        })),
    )
    .await?;
    let all = clawbacks_of(&mut txn, pid).await?;
    txn.commit().await?;
    format::json(all)
}

/// `DELETE /api/quotas/clawbacks/{pid}?owner_ref=` — give the worker their credit back; audited.
/// `404` when there is no such clawback.
#[debug_handler]
async fn remove_clawback(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    axa::extract::Query(mut query): axa::extract::Query<ClawbackQuery>,
) -> Result<Response> {
    query.owner_ref = user_ref::normalise(&query.owner_ref);
    let mut txn = db::pool(&ctx).begin().await?;
    authorize_deal(
        &mut txn,
        &caller,
        pid,
        authentication_verifier::Action::Write,
        true,
    )
    .await?;
    let gone = sqlx::query!(
        "DELETE FROM deal_clawbacks WHERE deal_pid = $1 AND owner_ref = $2",
        pid,
        query.owner_ref,
    )
    .execute(&mut *txn)
    .await?;
    if gone.rows_affected() == 0 {
        return Err(Error::NotFound);
    }
    Audit::record_on(
        &mut txn,
        "deal_clawback",
        pid,
        "deleted",
        caller.actor(),
        Some(serde_json::json!({ "owner_ref": query.owner_ref })),
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

// ------------------------------------------------------------- attainment

/// What `GET /api/quotas/attainment` may be asked.
#[derive(Debug, Deserialize)]
struct AttainmentQuery {
    /// Only this worker.
    owner_ref: Option<String>,
    /// The day the quota's period must contain (today when absent).
    at: Option<Date>,
}

/// One worker's attainment of one quota.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[expect(
    clippy::struct_field_names,
    reason = "`attainment` is the ratio the page and clients read"
)]
#[schemars(rename = "QuotaAttainment")]
pub(crate) struct Attainment {
    #[schemars(with = "uuid::Uuid")]
    quota_pid: String,
    pub(super) owner_ref: String,
    period_from: Date,
    period_to: Date,
    pub(super) currency: String,
    pub(super) quota_minor: i64,
    /// Won revenue of the worker's deals closed in the period, in the quota's currency.
    pub(super) revenue_minor: i64,
    /// `quota_minor`, `revenue_minor`, `remaining_minor` and `commission_minor` as exact decimal
    /// text, for a client whose numbers lose integers past 2^53 (CRM-T398).
    quota_minor_text: String,
    revenue_minor_text: String,
    remaining_minor_text: String,
    commission_minor_text: Option<String>,
    /// `other_currencies` with each amount as exact decimal text.
    other_currencies_text: BTreeMap<String, String>,
    /// How many deals made it.
    pub(super) won_deals: i64,
    /// `revenue ÷ quota`, with both numbers.
    attainment: Ratio,
    /// What is still to win; zero once the quota is met.
    remaining_minor: i64,
    /// Won revenue in other currencies, never added in or converted.
    pub(super) other_currencies: BTreeMap<String, i64>,
    /// The plan the quota is paid under, when it has one.
    plan: Option<String>,
    /// What the plan pays on `revenue_minor`; `null` without a plan.
    commission_minor: Option<i64>,
    /// Revenue and commission band by band; empty without a plan.
    bands: Vec<Band>,
}

/// The answer.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "QuotaAttainmentReport")]
pub(crate) struct AttainmentReport {
    as_of: crate::time::Timestamp,
    /// The day the periods contain.
    at: Date,
    /// The IANA zone whose days decide which period a deal closed in: the organization's (CRM-R117).
    time_zone: String,
    rows: Vec<Attainment>,
    note: &'static str,
}

/// The won, live deals closed in the period that are credited to `owner`, as `(currency, amount
/// credited)`: the whole amount for a deal they own that is not split, and their share of one that
/// is (CRM-R65). Refused when the caller may not read one of them (see [`hides_deals`]).
async fn credited_deals(
    pool: &PgPool,
    caller: &MaybeAuthUser,
    owner: &str,
    from: Date,
    to: Date,
) -> Result<Vec<(String, i64)>> {
    // The days deals closed on are the organization's (CRM-T181), as a quota's period is.
    let calendar = super::organization::periods(pool).await?;
    let deals = sqlx::query!(
        "SELECT d.pid, trim(d.currency) AS \"currency!\", d.amount_minor, d.owner_ref \
         FROM deals d \
         WHERE d.won AND d.deleted_at IS NULL AND d.closed_at IS NOT NULL \
           AND (d.closed_at AT TIME ZONE $4)::date BETWEEN $2 AND $3 \
           AND (d.owner_ref = $1 OR EXISTS \
                (SELECT 1 FROM deal_splits s WHERE s.deal_pid = d.pid AND s.owner_ref = $1))",
        owner,
        from,
        to,
        crate::rules::periods::zone_name(&calendar.zone),
    )
    .fetch_all(pool)
    .await?;
    let mut credited = Vec::new();
    for deal in deals {
        let shares = shares_of(pool, deal.pid).await?;
        let mine = if shares.is_empty() {
            (deal.owner_ref.as_deref() == Some(owner)).then_some(deal.amount_minor)
        } else {
            let bps: Vec<u32> = shares.iter().map(|s| s.share_bps).collect();
            shares
                .iter()
                .position(|s| s.owner_ref == owner)
                .and_then(|i| quota::split(deal.amount_minor, &bps)?.get(i).copied())
        };
        // A clawback takes from the worker's credit, never below nothing; a deal wholly clawed back
        // no longer counts (CRM-R68).
        let clawed = sqlx::query_scalar!(
            "SELECT amount_minor FROM deal_clawbacks WHERE deal_pid = $1 AND owner_ref = $2",
            deal.pid,
            owner,
        )
        .fetch_optional(pool)
        .await?;
        let mine = mine
            .map(|part| {
                part.checked_sub(clawed.unwrap_or(0))
                    .or_overflow("credit_after_clawback")
                    // CLAWBACK-1 (CRM-R68): a clawback takes from the credit, never below nothing.
                    .map(|left| left.max(0))
            })
            .transpose()?;
        if let Some(part) = mine.filter(|p| *p > 0) {
            if !crate::auth::may_read_deal(caller, deal.owner_ref.as_deref(), "won") {
                return Err(hides_deals());
            }
            credited.push((deal.currency, part));
        }
    }
    Ok(credited)
}

/// Amounts by currency as exact decimal text (CRM-T398).
pub(super) fn exact_text(amounts: &BTreeMap<String, i64>) -> BTreeMap<String, String> {
    amounts
        .iter()
        .map(|(currency, minor)| (currency.clone(), minor.to_string()))
        .collect()
}

/// The refusal of standings that credit a deal the caller may not read (CRM-T445; the owner's
/// decision, 2026-12-24). Leaving the deal out, as a total of deals does, would state a commission
/// the worker is not paid. The code is the one a client tells this refusal by.
fn hides_deals() -> Error {
    Error::CustomError(
        axum::http::StatusCode::FORBIDDEN,
        axa::error::ErrorDetail::new(
            "hidden_deals",
            "these standings credit a deal you may not read, so they are not shown",
        ),
    )
}

/// Every quota whose period contains `at` (of `owner_filter` alone, when given) with the revenue its
/// worker's credited deals reached and the commission its plan pays. Refused when one of those
/// deals is one the caller may not read.
pub(super) async fn standings(
    pool: &PgPool,
    caller: &MaybeAuthUser,
    at: Date,
    owner_filter: Option<String>,
) -> Result<Vec<Attainment>> {
    let quotas = sqlx::query!(
        "SELECT q.pid, q.owner_ref, q.period_from, q.period_to, trim(q.currency) AS \"currency!\", \
                q.amount_minor, p.name AS \"plan_name?\", p.tiers AS \"plan_tiers?\" \
         FROM quotas q LEFT JOIN commission_plans p ON p.pid = q.plan_pid \
         WHERE q.period_from <= $1 AND q.period_to >= $1 \
           AND ($2::text IS NULL OR q.owner_ref = $2) \
         ORDER BY q.owner_ref, q.currency LIMIT $3",
        at,
        owner_filter,
        MAX_LISTED,
    )
    .fetch_all(pool)
    .await?;
    let mut rows = Vec::with_capacity(quotas.len());
    for q in quotas {
        let owner = q.owner_ref;
        let (from, to) = (q.period_from, q.period_to);
        let currency = q.currency;
        let quota_minor = q.amount_minor;
        let (mut revenue, mut deals, mut other) = (0_i64, 0_i64, BTreeMap::new());
        for (c, credited) in credited_deals(pool, caller, &owner, from, to).await? {
            if c == currency {
                revenue = revenue.checked_add(credited).or_overflow("revenue")?;
                deals = deals.tally(1);
            } else {
                let slot: &mut i64 = other.entry(c).or_default();
                *slot = slot.checked_add(credited).or_overflow("other_revenue")?;
            }
        }
        let tiers: Option<Vec<Tier>> = q
            .plan_tiers
            .map(serde_json::from_value)
            .transpose()
            .map_err(|e| Error::string(&e.to_string()))?;
        let bands = match tiers.as_deref() {
            Some(t) => quota::bands(quota_minor, revenue, t).ok_or_else(super::too_large)?,
            None => Vec::new(),
        };
        let commission_minor = match tiers {
            Some(_) => Some(quota::commission(&bands).ok_or_else(super::too_large)?),
            None => None,
        };
        let remaining_minor =
            quota::remaining(quota_minor, revenue).or_overflow("quota_remaining")?;
        rows.push(Attainment {
            quota_pid: q.pid.to_string(),
            owner_ref: owner,
            period_from: from,
            period_to: to,
            currency,
            quota_minor,
            revenue_minor: revenue,
            won_deals: deals,
            quota_minor_text: quota_minor.to_string(),
            revenue_minor_text: revenue.to_string(),
            remaining_minor_text: remaining_minor.to_string(),
            commission_minor_text: commission_minor.map(|minor| minor.to_string()),
            other_currencies_text: exact_text(&other),
            attainment: quota::attainment(quota_minor, revenue),
            remaining_minor,
            other_currencies: other,
            plan: q.plan_name,
            commission_minor,
            bands,
        });
    }
    Ok(rows)
}

/// `GET /api/quotas/attainment?owner_ref=&at=` — each quota whose period contains `at`, with the
/// revenue the worker's won deals reached in it and the commission its plan pays. An audited read.
#[debug_handler]
async fn attainment(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    headers: axum::http::HeaderMap,
    axa::extract::Query(query): axa::extract::Query<AttainmentQuery>,
) -> Result<Response> {
    // Today in the caller's zone, else the organization's (CRM-T171), not UTC's.
    let at = match query.at {
        Some(at) => at,
        None => super::organization::caller_today(crate::db::pool(&ctx), &headers).await?,
    };
    let rows = standings(
        crate::db::pool(&ctx),
        &caller,
        at,
        user_ref::normalise_opt(query.owner_ref),
    )
    .await?;
    Audit::record_read_on(
        crate::db::pool(&ctx),
        "quota",
        Uuid::nil(),
        "attainment_read",
        caller.actor(),
        Some(serde_json::json!({ "at": at, "quotas": rows.len() })),
    )
    .await?;
    format::json(AttainmentReport {
        as_of: crate::clock::now(),
        at,
        time_zone: crate::rules::periods::zone_name(
            &super::organization::periods(crate::db::pool(&ctx))
                .await?
                .zone,
        )
        .to_string(),
        rows,
        note: "revenue is the amount of the worker's won, live deals closed in the period, in the \
               quota's currency only (other currencies are listed, never added or converted); \
               commission is a statement of what the plan pays, not a payment",
    })
}

/// The routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/commission-plans", get(list_plans))
        .add("/commission-plans", put(set_plan))
        .add("/commission-plans/{pid}", delete(remove_plan))
        .add("/quotas", get(list_quotas))
        .add("/quotas", put(set_quota))
        .add("/quotas/attainment", get(attainment))
        .add("/quotas/splits/{pid}", get(get_split))
        .add("/quotas/splits/{pid}", put(set_split))
        .add("/quotas/splits/{pid}", delete(remove_split))
        .add("/quotas/clawbacks/{pid}", get(get_clawbacks))
        .add("/quotas/clawbacks/{pid}", put(set_clawback))
        .add("/quotas/clawbacks/{pid}", delete(remove_clawback))
        .add("/quotas/{pid}", delete(remove_quota))
}
