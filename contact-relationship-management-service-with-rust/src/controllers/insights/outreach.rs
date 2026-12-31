//! Outreach insights: contact cadence, engagement, the funnel and membership counts.

use super::{
    AppContext, DaysQuery, Deserialize, HeaderMap, Response, Result, State, Uuid, accounts,
    conditional, contacts, days_or, deals, debug_handler, memberships, pipeline_stages, tickets,
};
use crate::arith::OrOverflow;
use crate::arith::Tally;

// Each view carries `as_of: Option<..>`, left `None` here: [`conditional`] stamps it after the
// `ETag` is taken, and the schema says it is always there.

/// A contact with no recent touch.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "CadenceContact")]
pub(crate) struct CadenceContact {
    pid: Uuid,
    display_name: String,
    stakeholder_role: Option<String>,
    days_since_touch: i64,
    has_next_touch: bool,
}

/// An account with no recent touch.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "CadenceAccount")]
pub(crate) struct CadenceAccount {
    pid: Uuid,
    display_name: String,
    stakeholder_role: Option<String>,
    days_since_touch: i64,
}

/// `GET /api/insights/cadence`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct Cadence {
    derivation: &'static str,
    threshold_days: i64,
    untouched_contacts: Vec<CadenceContact>,
    untouched_accounts: Vec<CadenceAccount>,
    contacts_without_next_touch: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::time::Timestamp")]
    as_of: Option<crate::time::Timestamp>,
}

/// `GET /api/insights/engagement`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "EngagementView")]
pub(crate) struct EngagementView {
    window_days: i64,
    touches: usize,
    per_recorder_month: std::collections::BTreeMap<String, usize>,
    /// The IANA zone the months of `per_recorder_month` are counted in: the organization's.
    time_zone: String,
    per_kind: std::collections::BTreeMap<String, usize>,
    sentiment: std::collections::BTreeMap<String, usize>,
    note: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::time::Timestamp")]
    as_of: Option<crate::time::Timestamp>,
}

/// The pipeline a funnel is about.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "FunnelPipeline")]
pub(crate) struct FunnelPipeline {
    pid: Uuid,
    name: String,
}

/// One stage of a funnel.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "FunnelStage")]
pub(crate) struct FunnelStage {
    stage: String,
    position: i32,
    is_won: bool,
    is_lost: bool,
    entered: usize,
    /// Step conversion from the previous stage; `null` for the first stage.
    conversion_from_previous: Option<crate::rules::analytics::Ratio>,
}

/// `GET /api/insights/funnel`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "StageFunnel")]
pub(crate) struct StageFunnel {
    pipeline: FunnelPipeline,
    derivation: &'static str,
    stages: Vec<FunnelStage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::time::Timestamp")]
    as_of: Option<crate::time::Timestamp>,
}

/// A membership, as the members view shows it.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "MemberAccountMembership")]
pub(crate) struct MemberMembership {
    status: String,
    joined_on: crate::time::Date,
    renewal_on: Option<crate::time::Date>,
}

/// One account in the members view.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "MemberAccount")]
pub(crate) struct MemberAccount {
    pid: Uuid,
    display_name: String,
    tier: String,
    stakeholder_role: Option<String>,
    membership: Option<MemberMembership>,
    contacts: usize,
    days_since_touch: i64,
    silent: bool,
    open_followups: usize,
    open_tickets: usize,
}

/// `GET /api/insights/members`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "MembersView")]
pub(crate) struct MembersView {
    derivation: &'static str,
    threshold_days: i64,
    accounts: Vec<MemberAccount>,
    silent_accounts: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::time::Timestamp")]
    as_of: Option<crate::time::Timestamp>,
}

/// Filter contact rows to those the caller is allowed to read (CRM-T321).
fn readable_contacts(
    caller: &crate::auth::MaybeAuthUser,
    rows: Vec<contacts::Model>,
) -> Vec<contacts::Model> {
    rows.into_iter()
        .filter(|contact| {
            crate::auth::authorize_record(
                caller,
                authentication_verifier::Action::Read,
                &crate::auth::contact_resource_attrs(contact),
            )
            .is_ok()
        })
        .collect()
}

/// `GET /api/insights/cadence?days=` — relationship-cadence aging:
/// contacts and accounts by days since their last recorded touch
/// (account touch = a direct account activity **or** one on any of
/// its contacts — disclosed), plus no-next-touch coverage (rows with
/// no open `due_on` activity).
#[debug_handler]
pub(super) async fn cadence(
    axa::extract::Query(query): axa::extract::Query<DaysQuery>,
    State(ctx): State<AppContext>,
    caller: crate::auth::MaybeAuthUser,
    headers: HeaderMap,
) -> Result<Response> {
    let threshold = days_or(query.days, 30)?;
    let now = crate::clock::now();
    let contact_rows: Vec<contacts::Model> = readable_contacts(&caller, live!(contacts, &ctx));
    let account_rows: Vec<accounts::Model> =
        crate::auth::readable_account_rows(&caller, live!(accounts, &ctx));
    let touches = super::rollup::touches(crate::db::pool(&ctx)).await?;

    let mut last_contact_touch: std::collections::BTreeMap<Uuid, crate::time::Timestamp> =
        std::collections::BTreeMap::new();
    let mut last_account_touch: std::collections::BTreeMap<Uuid, crate::time::Timestamp> =
        std::collections::BTreeMap::new();
    let mut has_next_contact: std::collections::HashSet<Uuid> = std::collections::HashSet::new();
    let account_of: std::collections::BTreeMap<Uuid, Option<Uuid>> = contact_rows
        .iter()
        .map(|c| (c.pid, c.account_pid))
        .collect();
    for touch in &touches {
        let at = touch.last_at;
        let bump = |map: &mut std::collections::BTreeMap<Uuid, crate::time::Timestamp>,
                    pid: Uuid| {
            let entry = map.entry(pid).or_insert(at);
            if at > *entry {
                *entry = at;
            }
        };
        match touch.subject_kind.as_str() {
            "contact" => {
                bump(&mut last_contact_touch, touch.subject_pid);
                if let Some(Some(account_pid)) = account_of.get(&touch.subject_pid) {
                    bump(&mut last_account_touch, *account_pid);
                }
                if touch.open_next > 0 {
                    has_next_contact.insert(touch.subject_pid);
                }
            }
            "account" => bump(&mut last_account_touch, touch.subject_pid),
            _ => {}
        }
    }
    let mut untouched_contacts: Vec<(i64, CadenceContact)> = contact_rows
        .iter()
        .map(|contact| {
            let days = last_contact_touch.get(&contact.pid).map_or_else(
                || crate::time::whole_days(now.duration_since(contact.created_at)),
                |at| crate::time::whole_days(now.duration_since(*at)),
            );
            (
                days,
                CadenceContact {
                    pid: contact.pid,
                    display_name: contact.display_name.clone(),
                    stakeholder_role: contact.stakeholder_role.clone(),
                    days_since_touch: days,
                    has_next_touch: has_next_contact.contains(&contact.pid),
                },
            )
        })
        .filter(|(days, _)| *days > threshold)
        .collect();
    untouched_contacts.sort_by_key(|(days, _)| std::cmp::Reverse(*days));
    let mut untouched_accounts: Vec<(i64, CadenceAccount)> = account_rows
        .iter()
        .map(|account| {
            let days = last_account_touch.get(&account.pid).map_or_else(
                || crate::time::whole_days(now.duration_since(account.created_at)),
                |at| crate::time::whole_days(now.duration_since(*at)),
            );
            (
                days,
                CadenceAccount {
                    pid: account.pid,
                    display_name: account.display_name.clone(),
                    stakeholder_role: account.stakeholder_role.clone(),
                    days_since_touch: days,
                },
            )
        })
        .filter(|(days, _)| *days > threshold)
        .collect();
    untouched_accounts.sort_by_key(|(days, _)| std::cmp::Reverse(*days));
    let no_next_touch = contact_rows
        .iter()
        .filter(|c| !has_next_contact.contains(&c.pid))
        .count();
    Ok(conditional(
        &headers,
        serde_json::json!(Cadence {
            derivation: "touch = a recorded activity (account touch includes its \
                         contacts' activities); never-touched rows age from creation; \
                         no-next-touch = no open due-dated activity",
            threshold_days: threshold,
            untouched_contacts: untouched_contacts.into_iter().map(|(_, v)| v).collect(),
            untouched_accounts: untouched_accounts.into_iter().map(|(_, v)| v).collect(),
            contacts_without_next_touch: no_next_touch,
            as_of: None,
        }),
    ))
}

/// `GET /api/insights/contact-load?days=&threshold=` query (CRM-T324).
#[derive(Debug, serde::Deserialize)]
pub(super) struct ContactLoadQuery {
    days: Option<u32>,
    threshold: Option<u32>,
}

/// One contact's recent touch breakdown in `GET /api/insights/contact-load` (CRM-T324).
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct ContactLoadRow {
    pid: Uuid,
    display_name: String,
    activities: usize,
    emails_sent: usize,
    tickets_opened: usize,
    total_touches: usize,
    over_threshold: bool,
}

/// `GET /api/insights/contact-load?days=&threshold=` (CRM-T324, idea 8).
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct ContactLoadView {
    derivation: &'static str,
    window_days: i64,
    threshold: usize,
    over_threshold_count: usize,
    contacts: Vec<ContactLoadRow>,
    as_of: Option<crate::time::Timestamp>,
}

type LoadCounts = (
    std::collections::HashMap<Uuid, usize>,
    std::collections::HashMap<Uuid, usize>,
    std::collections::HashMap<Uuid, usize>,
);

async fn contact_load_counts(
    pool: &sqlx::PgPool,
    caller: &crate::auth::MaybeAuthUser,
    pids: &[Uuid],
    since: crate::time::Timestamp,
) -> Result<LoadCounts> {
    let mut act_map = std::collections::HashMap::new();
    let mut email_map = std::collections::HashMap::new();
    let mut ticket_map = std::collections::HashMap::new();
    if pids.is_empty() {
        return Ok((act_map, email_map, ticket_map));
    }
    for row in sqlx::query!(
        "SELECT subject_pid, COUNT(*) AS \"n!\" FROM activities \
         WHERE subject_kind = 'contact' AND subject_pid = ANY($1) \
           AND deleted_at IS NULL AND occurred_at >= $2 \
         GROUP BY subject_pid",
        pids,
        since,
    )
    .fetch_all(pool)
    .await?
    {
        act_map.insert(
            row.subject_pid,
            usize::try_from(row.n).ok().or_overflow("activities")?,
        );
    }
    for row in sqlx::query!(
        "SELECT contact_pid, COUNT(*) AS \"n!\" FROM email_deliveries \
         WHERE contact_pid = ANY($1) AND state = 'sent' AND sent_at >= $2 \
         GROUP BY contact_pid",
        pids,
        since,
    )
    .fetch_all(pool)
    .await?
    {
        email_map.insert(
            row.contact_pid,
            usize::try_from(row.n).ok().or_overflow("emails_sent")?,
        );
    }
    for row in sqlx::query!(
        "SELECT contact_pid AS \"contact_pid!\", assignee_ref, status, priority, channel, team, \
           COUNT(*) AS \"n!\" FROM tickets \
         WHERE contact_pid = ANY($1) AND deleted_at IS NULL AND opened_at >= $2 \
         GROUP BY contact_pid, assignee_ref, status, priority, channel, team",
        pids,
        since,
    )
    .fetch_all(pool)
    .await?
    {
        if !crate::auth::may_read_ticket(
            caller,
            &crate::auth::ticket_attrs_of(
                row.assignee_ref.as_deref(),
                &row.status,
                &row.priority,
                &row.channel,
                row.team.as_deref(),
            ),
        ) {
            continue;
        }
        let n = usize::try_from(row.n).ok().or_overflow("tickets_opened")?;
        let slot = ticket_map.entry(row.contact_pid).or_insert(0);
        *slot = slot.tally(n);
    }
    Ok((act_map, email_map, ticket_map))
}

/// `GET /api/insights/contact-load?days=&threshold=` — how often each visible contact has been
/// approached across teams (logged activities, sent emails, opened tickets) in the window
/// (default 30 days, threshold 5), ordered busiest first so the same person is not over-contacted
/// (CRM-T324, idea 8).
#[debug_handler]
pub(super) async fn contact_load(
    axa::extract::Query(query): axa::extract::Query<ContactLoadQuery>,
    State(ctx): State<AppContext>,
    caller: crate::auth::MaybeAuthUser,
    headers: HeaderMap,
) -> Result<Response> {
    let window = days_or(query.days, 30)?;
    let threshold = match query.threshold {
        None => 5_usize,
        Some(n) => crate::rules::bounds::within(n, 1..=1000)
            .and_then(|v| usize::try_from(v).ok())
            .ok_or_else(|| crate::arith::out_of_range("threshold", 1, 1000))?,
    };
    let now = crate::clock::now();
    let since = now.checked_sub_days(window).or_overflow("since")?;
    let contact_rows: Vec<contacts::Model> = readable_contacts(&caller, live!(contacts, &ctx));
    let pids: Vec<Uuid> = contact_rows.iter().map(|c| c.pid).collect();
    let (act_map, email_map, ticket_map) =
        contact_load_counts(crate::db::pool(&ctx), &caller, &pids, since).await?;
    let mut rows = Vec::new();
    let mut over_threshold_count = 0_usize;
    for contact in contact_rows {
        let activities = act_map.get(&contact.pid).copied().unwrap_or(0);
        let emails_sent = email_map.get(&contact.pid).copied().unwrap_or(0);
        let tickets_opened = ticket_map.get(&contact.pid).copied().unwrap_or(0);
        let total_touches = activities.tally(emails_sent).tally(tickets_opened);
        if total_touches == 0 {
            continue;
        }
        let over_threshold = total_touches >= threshold;
        if over_threshold {
            over_threshold_count = over_threshold_count.tally(1);
        }
        rows.push(ContactLoadRow {
            pid: contact.pid,
            display_name: contact.display_name,
            activities,
            emails_sent,
            tickets_opened,
            total_touches,
            over_threshold,
        });
    }
    rows.sort_by(|a, b| {
        b.total_touches
            .cmp(&a.total_touches)
            .then_with(|| a.pid.cmp(&b.pid))
    });
    Ok(conditional(
        &headers,
        serde_json::json!(ContactLoadView {
            derivation: "visible contacts touched in the window: logged contact activities + sent \
                         emails + opened tickets; flagged when total_touches >= threshold",
            window_days: window,
            threshold,
            over_threshold_count,
            contacts: rows,
            as_of: None,
        }),
    ))
}

/// `GET /api/insights/engagement?days=` — the engagement workload:
/// touches per recorder per month and the per-kind mix over the
/// window, plus recorded-sentiment counts (recorded only — absent
/// sentiment is counted as unrecorded, never guessed).
#[debug_handler]
pub(super) async fn engagement(
    axa::extract::Query(query): axa::extract::Query<DaysQuery>,
    State(ctx): State<AppContext>,
    headers: HeaderMap,
) -> Result<Response> {
    let window = days_or(query.days, 90)?;
    let now = crate::clock::now();
    let since = now.checked_sub_days(window).or_overflow("since")?;
    // A month is the organization's (CRM-R117): one total for readers in several zones.
    let calendar = crate::controllers::organization::periods(crate::db::pool(&ctx)).await?;
    let zone = crate::rules::periods::zone_name(&calendar.zone).to_string();
    let groups = super::rollup::engagement_counts(crate::db::pool(&ctx), since, now, &zone).await?;
    let mut per_recorder_month: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    let mut per_kind: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut sentiment: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    let mut total = 0usize;
    for group in groups {
        let count = usize::try_from(group.count)
            .ok()
            .or_overflow("activity_count")?;
        total = total.tally(count);
        let recorder = group
            .actor_ref
            .unwrap_or_else(|| "unattributed".to_string());
        {
            let slot = per_recorder_month
                .entry(format!("{recorder} {}", group.month))
                .or_default();
            *slot = slot.tally(count);
        }
        {
            let slot = &mut *per_kind.entry(group.kind).or_default();
            *slot = slot.tally(count);
        }
        let key = group.sentiment.unwrap_or_else(|| "unrecorded".to_string());
        {
            let slot = &mut *sentiment.entry(key).or_default();
            *slot = slot.tally(count);
        }
    }
    Ok(conditional(
        &headers,
        serde_json::json!(EngagementView {
            window_days: window,
            touches: total,
            per_recorder_month,
            time_zone: zone,
            per_kind,
            sentiment,
            note: "sentiment counts recorded declarations only; unrecorded stays unrecorded",
            as_of: None,
        }),
    ))
}

/// `GET /api/insights/funnel?pipeline=` — stage-entry counts and
/// step conversion through one pipeline, derived from recorded stage
/// audits (`to_stage`): entered(first stage) = deals created into the
/// pipeline; entered(later) = distinct deals whose audits reached that
/// stage. Ratios carry numerator and denominator.
#[debug_handler]
pub(super) async fn funnel(
    axa::extract::Query(query): axa::extract::Query<FunnelQuery>,
    State(ctx): State<AppContext>,
    caller: crate::auth::MaybeAuthUser,
    headers: HeaderMap,
) -> Result<Response> {
    let pipeline = crate::models::rows::pipeline(
        crate::db::pool(&ctx),
        crate::models::records::parse_pid(&query.pipeline)?,
    )
    .await?
    .ok_or(axa::Error::NotFound)?;
    let mut stages: Vec<pipeline_stages::Model> = live!(pipeline_stages, &ctx)
        .into_iter()
        .filter(|stage| stage.pipeline_pid == pipeline.pid)
        .collect();
    stages.sort_by_key(|stage| stage.position);
    let pipeline_deals: Vec<deals::Model> =
        crate::models::rows::deals_in_pipeline(crate::db::pool(&ctx), pipeline.pid)
            .await?
            .into_iter()
            .filter(|deal| {
                crate::auth::authorize_record(
                    &caller,
                    authentication_verifier::Action::Read,
                    &crate::auth::deal_resource_attrs(deal),
                )
                .is_ok()
            })
            .collect();
    let deal_pids: std::collections::HashSet<Uuid> = pipeline_deals.iter().map(|d| d.pid).collect();
    let audit_rows = crate::models::rows::deal_audits(
        crate::db::pool(&ctx),
        &["deal_stage_changed", "deal_won", "deal_lost"],
    )
    .await?;
    // Distinct deals that ever entered each stage, from to_stage.
    let mut entered: std::collections::BTreeMap<Uuid, std::collections::HashSet<Uuid>> =
        std::collections::BTreeMap::new();
    for row in &audit_rows {
        if !deal_pids.contains(&row.entity_pid) {
            continue;
        }
        let Some(to_stage) = row
            .snapshot
            .as_ref()
            .and_then(|snap| snap.get("to_stage"))
            .and_then(|v| v.as_str())
            .and_then(|raw| Uuid::parse_str(raw).ok())
        else {
            continue;
        };
        entered.entry(to_stage).or_default().insert(row.entity_pid);
    }
    let mut previous: Option<usize> = None;
    let mut rows: Vec<FunnelStage> = Vec::new();
    for (index, stage) in stages.iter().enumerate() {
        let count = if index == 0 {
            pipeline_deals.len()
        } else {
            entered
                .get(&stage.pid)
                .map_or(0, std::collections::HashSet::len)
        };
        let conversion = previous.map(|prev| {
            #[expect(
                clippy::as_conversions,
                clippy::cast_precision_loss,
                clippy::float_arithmetic,
                reason = "a display ratio, not money math"
            )]
            let value = (prev != 0).then_some(count as f64 / prev as f64);
            crate::rules::analytics::Ratio {
                numerator: crate::rules::bounds::len_i64(count),
                denominator: crate::rules::bounds::len_i64(prev),
                value,
            }
        });
        rows.push(FunnelStage {
            stage: stage.name.clone(),
            position: stage.position,
            is_won: stage.is_won,
            is_lost: stage.is_lost,
            entered: count,
            conversion_from_previous: conversion,
        });
        if !stage.is_lost {
            previous = Some(count);
        }
    }
    Ok(conditional(
        &headers,
        serde_json::json!(StageFunnel {
            pipeline: FunnelPipeline {
                pid: pipeline.pid,
                name: pipeline.name,
            },
            derivation: "entered(first stage) = deals created into the pipeline; \
                         entered(later stages) = distinct deals with a recorded \
                         to_stage audit; conversion skips lost stages in the chain",
            stages: rows,
            as_of: None,
        }),
    ))
}

/// Query for the funnel: the pipeline pid.
#[derive(Debug, Deserialize)]
pub(super) struct FunnelQuery {
    pipeline: String,
}

/// `GET /api/insights/members?days=` — confederation member-account
/// health: contacts, last touch, open follow-ups, open tickets, and
/// membership state per account, with the silent list (no touch in
/// the window).
#[debug_handler]
#[expect(
    clippy::too_many_lines,
    reason = "one pass over each account's contacts, touches, tickets and membership"
)]
pub(super) async fn members(
    axa::extract::Query(query): axa::extract::Query<DaysQuery>,
    State(ctx): State<AppContext>,
    caller: crate::auth::MaybeAuthUser,
    headers: HeaderMap,
) -> Result<Response> {
    let threshold = days_or(query.days, 30)?;
    let now = crate::clock::now();
    let account_rows: Vec<accounts::Model> =
        crate::auth::readable_account_rows(&caller, live!(accounts, &ctx));
    let contact_rows: Vec<contacts::Model> = readable_contacts(&caller, live!(contacts, &ctx));
    let touches = super::rollup::touches(crate::db::pool(&ctx)).await?;
    // A ticket the caller may not read is not counted (CRM-T321).
    let ticket_rows: Vec<tickets::Model> = crate::auth::readable_ticket_rows(
        &caller,
        crate::models::rows::open_tickets(crate::db::pool(&ctx)).await?,
    );
    let membership_rows: Vec<memberships::Model> = live!(memberships, &ctx);
    let membership_of: std::collections::BTreeMap<Uuid, &memberships::Model> =
        membership_rows.iter().map(|m| (m.account_pid, m)).collect();
    let account_of: std::collections::BTreeMap<Uuid, Option<Uuid>> = contact_rows
        .iter()
        .map(|c| (c.pid, c.account_pid))
        .collect();
    let mut last_touch: std::collections::BTreeMap<Uuid, crate::time::Timestamp> =
        std::collections::BTreeMap::new();
    let mut open_followups: std::collections::BTreeMap<Uuid, usize> =
        std::collections::BTreeMap::new();
    for touch in &touches {
        let at = touch.last_at;
        let account_pid = match touch.subject_kind.as_str() {
            "account" => Some(touch.subject_pid),
            "contact" => account_of.get(&touch.subject_pid).copied().flatten(),
            _ => None,
        };
        let Some(account_pid) = account_pid else {
            continue;
        };
        let entry = last_touch.entry(account_pid).or_insert(at);
        if at > *entry {
            *entry = at;
        }
        if touch.open_next > 0 {
            {
                let slot = open_followups.entry(account_pid).or_default();
                *slot = slot.tally(
                    usize::try_from(touch.open_next)
                        .ok()
                        .or_overflow("open_followups")?,
                );
            }
        }
    }
    let mut open_tickets: std::collections::BTreeMap<Uuid, usize> =
        std::collections::BTreeMap::new();
    for ticket in &ticket_rows {
        if let Some(account_pid) = ticket.account_pid {
            {
                let slot = &mut *open_tickets.entry(account_pid).or_default();
                *slot = slot.tally(1);
            }
        }
    }
    // One pass over the contacts, not one for each account.
    let mut contacts_of: std::collections::BTreeMap<Uuid, usize> =
        std::collections::BTreeMap::new();
    for account_pid in contact_rows.iter().filter_map(|c| c.account_pid) {
        let slot = contacts_of.entry(account_pid).or_default();
        *slot = slot.tally(1);
    }
    let mut rows: Vec<MemberAccount> = Vec::new();
    let mut silent = 0usize;
    for account in &account_rows {
        let days = last_touch.get(&account.pid).map_or_else(
            || crate::time::whole_days(now.duration_since(account.created_at)),
            |at| crate::time::whole_days(now.duration_since(*at)),
        );
        let is_silent = days > threshold;
        if is_silent {
            silent = silent.tally(1);
        }
        let membership = membership_of.get(&account.pid).map(|m| MemberMembership {
            status: m.status.clone(),
            joined_on: m.joined_on,
            renewal_on: m.renewal_on,
        });
        rows.push(MemberAccount {
            pid: account.pid,
            display_name: account.display_name.clone(),
            tier: account.tier.clone(),
            stakeholder_role: account.stakeholder_role.clone(),
            membership,
            contacts: contacts_of.get(&account.pid).copied().unwrap_or(0),
            days_since_touch: days,
            silent: is_silent,
            open_followups: open_followups.get(&account.pid).copied().unwrap_or(0),
            open_tickets: open_tickets.get(&account.pid).copied().unwrap_or(0),
        });
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.days_since_touch));
    Ok(conditional(
        &headers,
        serde_json::json!(MembersView {
            derivation: "account touch includes its contacts' activities; \
                         never-touched accounts age from creation",
            threshold_days: threshold,
            accounts: rows,
            silent_accounts: silent,
            as_of: None,
        }),
    ))
}
