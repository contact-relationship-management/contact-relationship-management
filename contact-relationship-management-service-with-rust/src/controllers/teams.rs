//! Teams and their quota roll-up (CRM-R67).
//!
//! `/api/quotas/teams` is kept by hand and audited; `GET /api/quotas/team-attainment` adds the
//! standings of each team's workers. Both sit under the admin-only `/api/quotas` prefix: what a
//! team is paid is no more everyone's to read than what a person is.
//!
//! Everything runs on `sqlx` (CRM-D24, CRM-T205); [`put_team`], which the WPM import in
//! `bridges.rs` also calls, takes the caller's transaction since CRM-T216.

use crate::arith::OrOverflow;
use crate::arith::Tally;
use std::collections::BTreeMap;

use crate::time::Date;
use axa::prelude::*;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use super::quotas::standings;
use super::views::owner_of;
use super::{PidPath, PidRef};
use crate::auth::MaybeAuthUser;
use crate::db;
use crate::json::Json;
use crate::models::audit_logs::Model as Audit;
use crate::rules::analytics::{self, Ratio};
use crate::rules::quota;
use crate::rules::user_ref;
use crate::validation::Problems;

/// Most workers on a team.
const MAX_MEMBERS: usize = 50;

/// `PUT /api/quotas/teams` body: sets the team of that name (any case), replacing its workers.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "TeamPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct TeamPayload {
    /// The team's name, up to 80 characters.
    name: String,
    /// The people on it (`person:<id>`, the sign-in subject; `worker:<id>` is read as
    /// `person:<id>`, CRM-D18), from 1 to 50, each named once.
    members: Vec<String>,
}

/// A team.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "Team")]
pub(crate) struct TeamView {
    #[schemars(with = "uuid::Uuid")]
    pid: String,
    name: String,
    members: Vec<String>,
    set_by: String,
}

/// A stored team, as `sqlx` reads it.
struct TeamRow {
    pid: Uuid,
    name: String,
    members: serde_json::Value,
    set_by: String,
}

impl TryFrom<TeamRow> for TeamView {
    type Error = Error;

    fn try_from(row: TeamRow) -> Result<Self> {
        Ok(Self {
            pid: row.pid.to_string(),
            name: row.name,
            members: serde_json::from_value(row.members)
                .map_err(|e| Error::string(&e.to_string()))?,
            set_by: row.set_by,
        })
    }
}

/// All teams, by name.
async fn all_teams(ctx: &AppContext) -> Result<Vec<TeamView>> {
    sqlx::query_as!(
        TeamRow,
        "SELECT pid, name, members, set_by FROM teams ORDER BY lower(name)",
    )
    .fetch_all(db::pool(ctx))
    .await?
    .into_iter()
    .map(TeamView::try_from)
    .collect()
}

/// `GET /api/quotas/teams` — the teams, by name.
#[debug_handler]
async fn list_teams(State(ctx): State<AppContext>) -> Result<Response> {
    format::json(all_teams(&ctx).await?)
}

/// Set the team of `name` (any case) to `members` inside `txn`, audited; `via` names what caused it
/// (the worker service import, CRM-R73).
pub(super) async fn put_team(
    txn: &mut PgConnection,
    who: &str,
    actor: Option<&str>,
    name: &str,
    members: &[String],
    via: Option<&str>,
) -> Result<TeamView> {
    let members_json = serde_json::to_value(members).map_err(|e| Error::string(&e.to_string()))?;
    let row = sqlx::query_as!(
        TeamRow,
        "INSERT INTO teams (pid, name, members, set_by) VALUES ($1, $2, $3::jsonb, $4) \
         ON CONFLICT ((lower(name))) DO UPDATE SET name = EXCLUDED.name, \
           members = EXCLUDED.members, set_by = EXCLUDED.set_by, updated_at = now() \
         RETURNING pid, name, members, set_by",
        Uuid::new_v4(),
        name,
        members_json,
        who,
    )
    .fetch_one(&mut *txn)
    .await?;
    let pid = row.pid;
    let made = TeamView::try_from(row)?;
    Audit::record_on(
        txn,
        "team",
        pid,
        "set",
        actor,
        Some(match via {
            Some(via) => {
                serde_json::json!({ "name": made.name, "members": made.members, "via": via })
            }
            None => serde_json::json!({ "name": made.name, "members": made.members }),
        }),
    )
    .await?;
    Ok(made)
}

/// `PUT /api/quotas/teams` — set a team; audited.
#[debug_handler]
async fn set_team(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(mut payload): Json<TeamPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    let name = quota::name(&payload.name)
        .map_err(|why| problems.push_field("name", why.replace("a plan", "a team")))
        .ok();
    if payload.members.is_empty() || payload.members.len() > MAX_MEMBERS {
        problems.push_field("members", format!("from 1 to {MAX_MEMBERS} workers"));
    }
    user_ref::normalise_all(&mut payload.members);
    for member in &payload.members {
        problems.require_user("members", member);
    }
    let mut seen = std::collections::BTreeSet::new();
    if !payload.members.iter().all(|m| seen.insert(m.as_str())) {
        problems.push_field("members", "names a worker twice");
    }
    problems.finish()?;
    let Some(name) = name else {
        return Err(super::unprocessable("the team cannot be set"));
    };
    let who = owner_of(&caller)?;
    let mut txn = db::pool(&ctx).begin().await?;
    let made = put_team(
        &mut txn,
        &who,
        caller.actor(),
        &name,
        &payload.members,
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(made)
}

/// `DELETE /api/quotas/teams/{pid}` — remove a team (its workers' quotas are untouched); audited.
/// `404` when there is none.
#[debug_handler]
async fn remove_team(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let mut txn = db::pool(&ctx).begin().await?;
    let gone = sqlx::query!("DELETE FROM teams WHERE pid = $1", pid)
        .execute(&mut *txn)
        .await?;
    if gone.rows_affected() == 0 {
        return Err(Error::NotFound);
    }
    Audit::record_on(&mut txn, "team", pid, "deleted", caller.actor(), None).await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// What `GET /api/quotas/team-attainment` may be asked.
#[derive(Debug, Deserialize)]
struct TeamQuery {
    /// The day the quotas' periods must contain (today when absent).
    at: Option<Date>,
}

/// A team's quotas and revenue in one currency.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "TeamCurrency")]
pub(crate) struct TeamCurrency {
    currency: String,
    /// The workers' quotas in this currency, added.
    quota_minor: i64,
    /// Their credited won revenue in this currency, added.
    revenue_minor: i64,
    won_deals: i64,
    /// `revenue ÷ quota`, with both numbers.
    attainment: Ratio,
    /// What is still to win; zero once met.
    remaining_minor: i64,
    /// The three amounts as exact decimal text (CRM-T398).
    quota_minor_text: String,
    revenue_minor_text: String,
    remaining_minor_text: String,
    /// How many workers have a quota in this currency.
    workers: usize,
}

/// One team's roll-up.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "TeamStanding")]
pub(crate) struct TeamStanding {
    #[schemars(with = "uuid::Uuid")]
    team_pid: String,
    name: String,
    members: Vec<String>,
    /// Members with no quota whose period contains the day: they add nothing to the roll-up.
    without_quota: Vec<String>,
    /// One entry per currency a member has a quota in; currencies are never added together.
    currencies: Vec<TeamCurrency>,
    /// Members' won revenue in currencies they have no quota in, listed and never converted.
    other_currencies: BTreeMap<String, i64>,
    /// `other_currencies` with each amount as exact decimal text (CRM-T398).
    other_currencies_text: BTreeMap<String, String>,
}

/// The answer.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "TeamAttainmentReport")]
pub(crate) struct TeamReport {
    as_of: crate::time::Timestamp,
    at: Date,
    /// The IANA zone whose days decide which period a deal closed in: the organization's (CRM-R117).
    time_zone: String,
    rows: Vec<TeamStanding>,
    note: &'static str,
}

/// Index standings once, then combine each team's shares by currency.
fn roll_up(
    teams: Vec<TeamView>,
    standing: &[super::quotas::Attainment],
) -> Result<Vec<TeamStanding>> {
    let mut by_owner = BTreeMap::new();
    for row in standing {
        by_owner
            .entry(&row.owner_ref)
            .or_insert_with(Vec::new)
            .push(row);
    }
    let mut rows = Vec::with_capacity(teams.len());
    for team in teams {
        let mine = || {
            team.members
                .iter()
                .filter_map(|m| by_owner.get(m))
                .flatten()
        };
        let mut per: BTreeMap<String, (i64, i64, i64, usize)> = BTreeMap::new();
        let mut other: BTreeMap<String, i64> = BTreeMap::new();
        let mut seen = std::collections::BTreeSet::new();
        for s in mine() {
            // Only a quota that actually counted this worker's share can exclude it below.
            for credit in &s.credits {
                if credit.currency == s.currency {
                    seen.insert((&s.owner_ref, credit.deal));
                }
            }
            let slot = per.entry(s.currency.clone()).or_default();
            slot.0 = slot
                .0
                .checked_add(s.quota_minor)
                .or_overflow("team_quota")?;
            slot.1 = slot
                .1
                .checked_add(s.revenue_minor)
                .or_overflow("team_revenue")?;
            slot.2 = slot.2.tally(s.won_deals);
            slot.3 = slot.3.tally(1);
        }
        // One share can occur in several overlapping quota periods. Other
        // workers on the same split still contribute their own shares.
        for s in mine() {
            for credit in &s.credits {
                if seen.insert((&s.owner_ref, credit.deal)) {
                    let slot = other.entry(credit.currency.clone()).or_default();
                    *slot = slot
                        .checked_add(credit.minor)
                        .or_overflow("team_other_revenue")?;
                }
            }
        }
        rows.push(TeamStanding {
            team_pid: team.pid,
            name: team.name,
            without_quota: team
                .members
                .iter()
                .filter(|m| !by_owner.contains_key(*m))
                .cloned()
                .collect(),
            members: team.members,
            currencies: per
                .into_iter()
                .map(
                    |(currency, (quota_minor, revenue_minor, won_deals, workers))| {
                        let remaining_minor = quota::remaining(quota_minor, revenue_minor)
                            .or_overflow("quota_remaining")?;
                        Ok(TeamCurrency {
                            currency,
                            quota_minor,
                            revenue_minor,
                            won_deals,
                            attainment: analytics::ratio(revenue_minor, quota_minor),
                            remaining_minor,
                            quota_minor_text: quota_minor.to_string(),
                            revenue_minor_text: revenue_minor.to_string(),
                            remaining_minor_text: remaining_minor.to_string(),
                            workers,
                        })
                    },
                )
                .collect::<Result<Vec<_>>>()?,
            other_currencies_text: super::quotas::exact_text(&other),
            other_currencies: other,
        });
    }
    Ok(rows)
}

/// `GET /api/quotas/team-attainment?at=` — each team's members' standings added up per currency.
/// An audited read.
#[debug_handler]
async fn team_attainment(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    headers: axum::http::HeaderMap,
    axa::extract::Query(query): axa::extract::Query<TeamQuery>,
) -> Result<Response> {
    let at = match query.at {
        Some(at) => at,
        None => super::organization::caller_today(crate::db::pool(&ctx), &headers).await?,
    };
    let teams = all_teams(&ctx).await?;
    let standing = standings(crate::db::pool(&ctx), &caller, at, None).await?;
    let rows = roll_up(teams, &standing)?;
    Audit::record_read_on(
        crate::db::pool(&ctx),
        "team",
        Uuid::nil(),
        "attainment_read",
        caller.actor(),
        Some(serde_json::json!({ "at": at, "teams": rows.len() })),
    )
    .await?;
    format::json(TeamReport {
        as_of: crate::clock::now(),
        at,
        time_zone: crate::rules::periods::zone_name(
            &super::organization::periods(crate::db::pool(&ctx))
                .await?
                .zone,
        )
        .to_string(),
        rows,
        note: "a team's revenue is its workers' credited won revenue (a split deal counts each \
               worker's share) against their quotas in the same currency; currencies are listed, \
               never added or converted",
    })
}

/// The routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/quotas/teams", get(list_teams))
        .add("/quotas/teams", put(set_team))
        .add("/quotas/teams/{pid}", delete(remove_team))
        .add("/quotas/team-attainment", get(team_attainment))
}
