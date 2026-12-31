//! Sales insights: stale-deal aging, follow-ups, pipeline hygiene, the executive pack and forecast trends.

use super::{
    AppContext, DaysQuery, Deserialize, HeaderMap, MaybeAuthUser, Response, Result, State, Uuid,
    WindowQuery, activities, auth, conditional, days_or, deals, debug_handler, forecast_snapshots,
    leads, record_rejection, window_bound,
};
use crate::arith::OrOverflow;
use crate::arith::Tally;
use crate::controllers::paging::Page;
use crate::db;
use crate::models::rows;

// Each view carries `as_of: Option<..>`, left `None` here: [`conditional`] stamps it after the
// `ETag` is taken, and the schema says it is always there.

/// One open deal in the stale-deals view. The amount is `null` when masked.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "StaleDeal")]
pub(crate) struct StaleDeal {
    pid: Uuid,
    name: String,
    stage: Option<String>,
    owner_ref: Option<String>,
    amount_minor: Option<i64>,
    currency: String,
    days_in_stage: i64,
    stale: bool,
}

/// `GET /api/insights/stale-deals`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[expect(
    clippy::struct_field_names,
    reason = "`stale_deals` is the response member clients read"
)]
pub(crate) struct StaleDeals {
    derivation: &'static str,
    threshold_days: i64,
    open_deals: usize,
    stale_deals: usize,
    deals: Vec<StaleDeal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::time::Timestamp")]
    as_of: Option<crate::time::Timestamp>,
}

/// An activity with a due day, in the follow-ups view.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct Followup {
    pid: Uuid,
    kind: String,
    summary: String,
    subject_kind: String,
    subject_pid: Uuid,
    actor_ref: Option<String>,
    /// Always set: only activities with a due day are listed.
    #[schemars(with = "crate::time::Date")]
    due_on: Option<crate::time::Date>,
    overdue_days: Option<i64>,
}

/// `GET /api/insights/followups`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct Followups {
    note: &'static str,
    overdue: Vec<Followup>,
    upcoming_30d: Vec<Followup>,
    open_by_recorder: std::collections::BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::time::Timestamp")]
    as_of: Option<crate::time::Timestamp>,
}

/// The deal a hygiene finding is about.
#[derive(Debug, Clone, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "HygieneDeal")]
pub(crate) struct HygieneDeal {
    pid: Uuid,
    name: String,
}

/// One rule that matched. Which of `deal`, `lead_pid`, `score` and `expected_close_on` appear depends on the rule.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "HygieneFinding")]
pub(crate) struct HygieneFinding {
    rule: &'static str,
    detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    deal: Option<HygieneDeal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lead_pid: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    score: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expected_close_on: Option<crate::time::Date>,
}

impl HygieneFinding {
    fn on_deal(rule: &'static str, detail: String, deal: &HygieneDeal) -> Self {
        Self {
            rule,
            detail,
            deal: Some(deal.clone()),
            lead_pid: None,
            score: None,
            expected_close_on: None,
        }
    }
}

/// `GET /api/insights/pipeline-hygiene`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct HygieneFindings {
    threshold_days: i64,
    findings: Vec<HygieneFinding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::time::Timestamp")]
    as_of: Option<crate::time::Timestamp>,
}

/// The period an executive pack covers.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ExecutiveWindow")]
pub(crate) struct ExecutiveWindow {
    from: crate::time::Timestamp,
    to: crate::time::Timestamp,
}

/// `GET /api/insights/executive`. Won value is `null` when masked.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct ExecutivePack {
    window: ExecutiveWindow,
    deals_won: usize,
    deals_lost: usize,
    won_value_by_currency_minor: Option<std::collections::BTreeMap<String, i64>>,
    lost_reasons: std::collections::BTreeMap<String, usize>,
    new_leads: u64,
    tickets_opened: u64,
    tickets_resolved: usize,
    campaigns_started: usize,
    activities_logged: u64,
    consent_withdrawals: u64,
    note: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::time::Timestamp")]
    as_of: Option<crate::time::Timestamp>,
}

/// One stored forecast snapshot. Totals are `null` when masked.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ForecastTrendPoint")]
pub(crate) struct TrendPoint {
    taken_on: crate::time::Date,
    #[schemars(with = "Option<std::collections::BTreeMap<String, i64>>")]
    totals: Option<serde_json::Value>,
}

/// `GET /api/insights/forecast-trends`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct ForecastTrends {
    note: &'static str,
    series: Vec<TrendPoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::time::Timestamp")]
    as_of: Option<crate::time::Timestamp>,
}

/// The largest page of the two lists a caller may read in pages.
const PAGE_CAP: u64 = 1000;

/// `GET /api/insights/stale-deals?days=&limit=&cursor=` — open deals by days in their
/// current stage, oldest first. Stage entry = the newest
/// `deal_stage_changed` or `deal_reopened` audit for the deal, else the deal's creation
/// (never moved) — the derivation is served.
#[debug_handler]
pub(super) async fn stale_deals(
    axa::extract::Query(query): axa::extract::Query<DaysQuery>,
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    headers: HeaderMap,
    uri: axum::http::Uri,
) -> Result<Response> {
    let threshold = days_or(query.days, 14)?;
    let page = Page::if_asked(&uri, PAGE_CAP)?;
    let now = crate::clock::now();
    let open: Vec<deals::Model> = rows::open_deals(db::pool(&ctx)).await?;
    let stage_names: std::collections::BTreeMap<Uuid, String> = live!(pipeline_stages, &ctx)
        .into_iter()
        .map(|stage| (stage.pid, stage.name))
        .collect();
    let moves = rows::deal_audits(db::pool(&ctx), &["deal_stage_changed", "deal_reopened"]).await?;
    let mut last_move: std::collections::BTreeMap<Uuid, crate::time::Timestamp> =
        std::collections::BTreeMap::new();
    for row in &moves {
        let at = row.created_at;
        let entry = last_move.entry(row.entity_pid).or_insert(at);
        if at > *entry {
            *entry = at;
        }
    }
    let mut rows: Vec<(i64, StaleDeal)> = open
        .iter()
        .filter_map(|deal| {
            // Record-level read decision per deal (CRM-T32): a denied deal is
            // omitted, a masked one keeps its row without the amount.
            let obligations = auth::authorize_record(
                &caller,
                authentication_verifier::Action::Read,
                &auth::deal_resource_attrs(deal),
            )
            .ok()?;
            let entered = last_move.get(&deal.pid).copied().unwrap_or(deal.created_at);
            let days_in_stage = crate::time::whole_days(now.duration_since(entered));
            let masked = obligations.iter().any(|o| o == "mask");
            Some((
                days_in_stage,
                StaleDeal {
                    pid: deal.pid,
                    name: deal.name.clone(),
                    stage: stage_names.get(&deal.stage_pid).cloned(),
                    owner_ref: deal.owner_ref.clone(),
                    amount_minor: (!masked).then_some(deal.amount_minor),
                    currency: deal.currency.clone(),
                    days_in_stage,
                    stale: days_in_stage > threshold,
                },
            ))
        })
        .collect();
    rows.sort_by_key(|(days, _)| std::cmp::Reverse(*days));
    // The counts are of the whole list, whichever page of it is read.
    let open_count = rows.len();
    let stale_count = rows.iter().filter(|(days, _)| *days > threshold).count();
    let (rows, more) = match &page {
        Some(page) => page.cut(rows),
        None => (rows, false),
    };
    let mut response = conditional(
        &headers,
        serde_json::json!(StaleDeals {
            derivation: "stage entry = newest deal_stage_changed or deal_reopened audit, else \
                         deal creation (never moved); stale = days_in_stage over the threshold",
            threshold_days: threshold,
            open_deals: open_count,
            stale_deals: stale_count,
            deals: rows.into_iter().map(|(_, v)| v).collect(),
            as_of: None,
        }),
    );
    if let Some(page) = &page {
        page.link(&mut response, more);
    }
    Ok(response)
}

/// Query for the follow-ups view: optional activity-kind filter (the
/// renewals convention: log renewals as due-dated `task` activities
/// and filter here).
#[derive(Debug, Deserialize)]
pub(super) struct FollowupsQuery {
    kind: Option<String>,
}

/// `GET /api/insights/followups?kind=&limit=&cursor=` — activities carrying a
/// `due_on` and not `done`: the overdue list (oldest first, with age)
/// and the next 30 days, plus per-recorder counts (`actor_ref` is the
/// recorder — said, not assumed to be an assignee).
#[debug_handler]
pub(super) async fn followups(
    axa::extract::Query(query): axa::extract::Query<FollowupsQuery>,
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    headers: HeaderMap,
    uri: axum::http::Uri,
) -> Result<Response> {
    // A page is cut from the overdue list followed by the upcoming one, both oldest first.
    let page = Page::if_asked(&uri, PAGE_CAP)?;
    // The caller's day (CRM-T179), as attainment's.
    let today =
        crate::controllers::organization::caller_today(crate::db::pool(&ctx), &headers).await?;
    let horizon = today.checked_add_days(30).or_overflow("horizon")?;
    let raw: Vec<activities::Model> =
        rows::open_dated_activities(db::pool(&ctx), query.kind.as_deref()).await?;
    let rows: Vec<activities::Model> =
        crate::controllers::relationships::readable_activities(db::pool(&ctx), &caller, raw)
            .await?
            .into_iter()
            .flatten()
            .collect();
    let view = |activity: &activities::Model| Followup {
        pid: activity.pid,
        kind: activity.kind.clone(),
        summary: activity.summary.to_string(),
        subject_kind: activity.subject_kind.clone(),
        subject_pid: activity.subject_pid,
        actor_ref: activity.actor_ref.clone(),
        due_on: activity.due_on,
        overdue_days: activity
            .due_on
            .filter(|due| *due < today)
            .map(|due| crate::time::whole_days(today.duration_since(due))),
    };
    let mut overdue: Vec<&activities::Model> = rows
        .iter()
        .filter(|a| a.due_on.is_some_and(|due| due < today))
        .collect();
    overdue.sort_by_key(|a| a.due_on);
    let mut upcoming: Vec<&activities::Model> = rows
        .iter()
        .filter(|a| a.due_on.is_some_and(|due| due >= today && due <= horizon))
        .collect();
    upcoming.sort_by_key(|a| a.due_on);
    let mut per_recorder: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    for activity in &rows {
        let key = activity
            .actor_ref
            .clone()
            .unwrap_or_else(|| "unattributed".to_string());
        {
            let slot = &mut *per_recorder.entry(key).or_default();
            *slot = slot.tally(1);
        }
    }
    let listed: Vec<&activities::Model> = overdue.into_iter().chain(upcoming).collect();
    let (listed, more) = match &page {
        Some(page) => page.cut(listed),
        None => (listed, false),
    };
    let (overdue, upcoming): (Vec<&activities::Model>, Vec<&activities::Model>) = listed
        .into_iter()
        .partition(|a| a.due_on.is_some_and(|due| due < today));
    let mut response = conditional(
        &headers,
        serde_json::json!(Followups {
            note: "open follow-ups only (due_on set, not done); actor_ref is the \
                   recording actor, not necessarily an assignee",
            overdue: overdue.iter().map(|a| view(a)).collect(),
            upcoming_30d: upcoming.iter().map(|a| view(a)).collect(),
            open_by_recorder: per_recorder,
            as_of: None,
        }),
    );
    if let Some(page) = &page {
        page.link(&mut response, more);
    }
    Ok(response)
}

/// `GET /api/insights/pipeline-hygiene?days=` — rule-disclosed
/// findings over the open pipeline: no invented health score, just
/// what each rule matched.
#[debug_handler]
#[expect(
    clippy::too_many_lines,
    reason = "single pass evaluating open-deal and lead hygiene rules with per-record ABAC"
)]
pub(super) async fn pipeline_hygiene(
    axa::extract::Query(query): axa::extract::Query<DaysQuery>,
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    headers: HeaderMap,
) -> Result<Response> {
    let threshold = days_or(query.days, 14)?;
    let now = crate::clock::now();
    // An expected close day is a civil date: compared with the caller's day (CRM-T179).
    let today =
        crate::controllers::organization::caller_today(crate::db::pool(&ctx), &headers).await?;
    let open: Vec<deals::Model> = rows::open_deals(db::pool(&ctx)).await?;
    // Only the leads the rule is about, not all of them.
    let lead_rows: Vec<leads::Model> = rows::unworked_leads(db::pool(&ctx)).await?;
    let touches: std::collections::HashMap<(String, Uuid), crate::time::Timestamp> =
        super::rollup::touches(crate::db::pool(&ctx))
            .await?
            .into_iter()
            .map(|t| ((t.subject_kind, t.subject_pid), t.last_at))
            .collect();
    let last_touch = |kind: &str, pid: Uuid| -> Option<crate::time::Timestamp> {
        touches.get(&(kind.to_string(), pid)).copied()
    };
    let mut findings: Vec<HygieneFinding> = Vec::new();
    for deal in &open {
        let Ok(obligations) = auth::authorize_record(
            &caller,
            authentication_verifier::Action::Read,
            &auth::deal_resource_attrs(deal),
        ) else {
            continue;
        };
        let masked = obligations.iter().any(|o| o == "mask");
        let deal_ref = HygieneDeal {
            pid: deal.pid,
            name: deal.name.clone(),
        };
        if !masked && deal.amount_minor == 0 {
            findings.push(HygieneFinding::on_deal(
                "open_deal_without_amount",
                "an open deal carries no amount (forecast blind spot)".to_string(),
                &deal_ref,
            ));
        }
        if deal.expected_close_on.is_none() {
            findings.push(HygieneFinding::on_deal(
                "open_deal_without_expected_close",
                "an open deal has no expected close date".to_string(),
                &deal_ref,
            ));
        } else if deal.expected_close_on.is_some_and(|d| d < today) {
            findings.push(HygieneFinding {
                expected_close_on: deal.expected_close_on,
                ..HygieneFinding::on_deal(
                    "open_deal_past_expected_close",
                    "an open deal is past its expected close date".to_string(),
                    &deal_ref,
                )
            });
        }
        let untouched = match last_touch("deal", deal.pid) {
            Some(at) => crate::time::whole_days(now.duration_since(at)) > threshold,
            None => true,
        };
        if untouched {
            findings.push(HygieneFinding::on_deal(
                "open_deal_without_recent_activity",
                format!("no recorded activity in {threshold} days"),
                &deal_ref,
            ));
        }
    }
    for lead in lead_rows
        .iter()
        .filter(|l| matches!(l.status.as_str(), "new" | "contacted"))
    {
        if auth::authorize_record(
            &caller,
            authentication_verifier::Action::Read,
            &auth::lead_resource_attrs(lead),
        )
        .is_err()
        {
            continue;
        }
        let untouched = match last_touch("lead", lead.pid) {
            Some(at) => crate::time::whole_days(now.duration_since(at)) > threshold,
            None => crate::time::whole_days(now.duration_since(lead.created_at)) > threshold,
        };
        if untouched {
            findings.push(HygieneFinding {
                rule: "unworked_lead",
                detail: format!(
                    "a {} lead with no activity in {threshold} days",
                    lead.status
                ),
                deal: None,
                lead_pid: Some(lead.pid),
                score: Some(lead.score),
                expected_close_on: None,
            });
        }
    }
    Ok(conditional(
        &headers,
        serde_json::json!(HygieneFindings {
            threshold_days: threshold,
            findings,
            as_of: None,
        }),
    ))
}

/// `GET /api/insights/executive?from=&to=` — the period sales pack:
/// deals won/lost in the window (per-currency won value, never
/// merged; lost reasons verbatim), new leads, tickets opened /
/// resolved (from status audits), activities logged, campaigns
/// started, and consent withdrawals.
#[debug_handler]
#[expect(clippy::too_many_lines, reason = "one pass over the period's facts")]
pub(super) async fn executive(
    axa::extract::Query(query): axa::extract::Query<WindowQuery>,
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    headers: HeaderMap,
) -> Result<Response> {
    let masked = auth::aggregate_masked(&caller).map_err(record_rejection)?;
    // With no end given the window runs to now on both clocks, the later of them: the database
    // stamps the closes, leads and audit rows counted here, the service stamps `opened_at` and
    // `occurred_at`, and either can be a moment ahead of the other, so a row made a moment ago on
    // the one ahead would fall just after an end read on the other.
    // A date bound is the caller's day (CRM-R117).
    let zone = crate::controllers::organization::caller_zone(db::pool(&ctx), &headers).await?;
    let to = match window_bound(query.to.as_deref(), "to", true, &zone)? {
        Some(to) => to,
        None => crate::clock::database_now(db::pool(&ctx))
            .await?
            .max(crate::clock::now()),
    };
    let from = window_bound(query.from.as_deref(), "from", false, &zone)?.unwrap_or(
        // SALES-WINDOW-1: with no start given the window is 30 days; a start that cannot be
        // computed is the end, an empty window, not a made-up date.
        to.checked_sub_days(30).unwrap_or(to),
    );
    if from > to {
        return Err(super::super::unprocessable("from must not be after to"));
    }
    let in_window = |at: crate::time::Timestamp| at >= from && at <= to;

    // Only the deals closed in the window.
    // One the caller may not read is left out (CRM-T321).
    let deal_rows: Vec<deals::Model> = auth::readable_deal_rows(
        &caller,
        rows::deals_closed_between(db::pool(&ctx), from, to).await?,
    );
    let mut won = 0usize;
    let mut lost = 0usize;
    let mut won_value: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    let mut lost_reasons: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    for deal in deal_rows
        .iter()
        .filter(|d| d.closed_at.is_some_and(in_window))
    {
        if deal.won {
            won = won.tally(1);
            let entry = won_value.entry(deal.currency.clone()).or_default();
            *entry = entry
                .checked_add(deal.amount_minor)
                .or_overflow("won_value")?;
        } else {
            lost = lost.tally(1);
            let reason = deal
                .lost_reason
                .clone()
                .unwrap_or_else(|| "(no reason recorded)".to_string());
            {
                let slot = &mut *lost_reasons.entry(reason).or_default();
                *slot = slot.tally(1);
            }
        }
    }
    let pool = db::pool(&ctx);
    let count = |n: i64| u64::try_from(n).ok().or_overflow("count");
    // A lead the caller may not read is left out (CRM-T444).
    let new_leads = count(
        sqlx::query!(
            "SELECT owner_ref, status, source, count(*) AS \"n!\" FROM leads \
             WHERE deleted_at IS NULL AND created_at >= $1 AND created_at <= $2 \
             GROUP BY owner_ref, status, source",
            from,
            to,
        )
        .fetch_all(pool)
        .await?
        .iter()
        .filter(|l| auth::may_read_lead(&caller, l.owner_ref.as_deref(), &l.status, &l.source))
        .try_fold(0_i64, |sum, l| sum.checked_add(l.n))
        .or_overflow("new_leads")?,
    )?;
    // Counted here, not in the database, so a ticket the caller may not read is left out
    // (CRM-T321); only the columns the decision reads are loaded.
    let opened = sqlx::query!(
        "SELECT assignee_ref, status, priority, channel, team FROM tickets \
         WHERE deleted_at IS NULL AND opened_at >= $1 AND opened_at <= $2",
        from,
        to,
    )
    .fetch_all(pool)
    .await?;
    let tickets_opened = u64::try_from(auth::readable_tickets(
        &caller,
        opened.iter().map(|t| {
            (
                t.assignee_ref.as_deref(),
                &*t.status,
                &*t.priority,
                &*t.channel,
                t.team.as_deref(),
            )
        }),
    ))
    .ok()
    .or_overflow("tickets_opened")?;
    // Counted in the database, not by loading every audit row of the window.
    let audited = |entity: &'static str, action: &'static str| {
        sqlx::query_scalar!(
            "SELECT count(*) AS \"n!\" FROM audit_logs \
             WHERE created_at >= $1 AND created_at <= $2 AND entity = $3 AND action = $4",
            from,
            to,
            entity,
            action,
        )
        .fetch_one(pool)
    };
    // One per resolution, decided on the ticket as it is now, so one the caller may not read is
    // left out (CRM-T321).
    let resolved = sqlx::query!(
        "SELECT t.assignee_ref, t.status, t.priority, t.channel, t.team \
         FROM audit_logs a JOIN tickets t ON t.pid = a.entity_pid \
         /* deleted_at set or not: the resolution happened in the window either way */ \
         WHERE a.created_at >= $1 AND a.created_at <= $2 \
           AND a.entity = 'ticket' AND a.action = 'ticket_resolved'",
        from,
        to,
    )
    .fetch_all(pool)
    .await?;
    let tickets_resolved = auth::readable_tickets(
        &caller,
        resolved.iter().map(|t| {
            (
                t.assignee_ref.as_deref(),
                &*t.status,
                &*t.priority,
                &*t.channel,
                t.team.as_deref(),
            )
        }),
    );
    let campaigns_started = usize::try_from(audited("campaign", "campaign_started").await?)
        .ok()
        .or_overflow("campaigns_started")?;
    // As the activity feed: those on a record the caller may not read are left out (CRM-T321).
    let activities_logged = count(
        crate::activity_counts::by_kind(pool, &caller, from, Some(to))
            .await?
            .values()
            .try_fold(0_i64, |sum, n| sum.checked_add(*n))
            .or_overflow("activities_logged")?,
    )?;
    let consent_withdrawals =
        super::rollup::withdrawals_between(pool, &caller, from, Some(to)).await?;
    let consent_withdrawals = u64::try_from(consent_withdrawals)
        .ok()
        .or_overflow("consent_withdrawals")?;
    Ok(conditional(
        &headers,
        serde_json::json!(ExecutivePack {
            window: ExecutiveWindow { from, to },
            deals_won: won,
            deals_lost: lost,
            won_value_by_currency_minor: (!masked).then_some(won_value),
            lost_reasons,
            new_leads,
            tickets_opened,
            tickets_resolved,
            campaigns_started,
            activities_logged,
            consent_withdrawals,
            note: "per-currency won value is never merged or converted; \
                   tickets_resolved / campaigns_started derive from status audits",
            as_of: None,
        }),
    ))
}

/// Most snapshots in the forecast trend.
const MAX_TREND: i64 = 200;

/// `GET /api/insights/forecast-trends` — the stored forecast-snapshot
/// series, oldest first (the newest 200). History is only ever what
/// `POST /api/forecast/snapshot` actually captured — no interpolation. Refused for a caller who may
/// not read every deal (CRM-T446).
#[debug_handler]
pub(super) async fn forecast_trends(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    headers: HeaderMap,
) -> Result<Response> {
    let masked = auth::aggregate_masked(&caller).map_err(record_rejection)?;
    crate::controllers::sales::sees_every_deal(db::pool(&ctx), &caller).await?;
    let rows: Vec<forecast_snapshots::Model> =
        rows::newest_forecast_snapshots(db::pool(&ctx), MAX_TREND).await?;
    let series: Vec<TrendPoint> = rows
        .iter()
        .map(|row| TrendPoint {
            taken_on: row.taken_on,
            totals: (!masked).then(|| row.totals.clone()),
        })
        .collect();
    Ok(conditional(
        &headers,
        serde_json::json!(ForecastTrends {
            note: "stored snapshots only (POST /api/forecast/snapshot); no interpolated history",
            series,
            as_of: None,
        }),
    ))
}
