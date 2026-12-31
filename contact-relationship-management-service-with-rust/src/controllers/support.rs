//! Customer service & support (CRM-R10–R12): tickets with derived
//! SLA deadlines and breach facts, SLA policies, the breach sweep,
//! and the versioned knowledge base.

use crate::arith::OrOverflow;
use crate::arith::Tally;
use crate::controllers::PidPath;
use crate::json::Json;
use axa::extract::Query;
use axa::prelude::*;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use super::paging::Page;
use super::relationships::Patch;

/// The label a ticket event carries. A ticket's title is free text that can name a person or a service they use, and the
/// event envelope is stored by the outbox and sent to webhooks, so it never goes in (CRM-T325).
const NO_TITLE: &str = "";

use super::{PidRef, StatusPayload, unprocessable};
use crate::auth::MaybeAuthUser;
use crate::db;
use crate::metrics::Metrics;
use crate::models::_entities::{activities, tickets};
use crate::models::DateTimeWithTimeZone;
use crate::models::audit_logs::Model as Audit;
use crate::models::rows;
use crate::rules::calendar::Calendar;
use crate::rules::{lifecycle, sla, tokens};
use crate::streaming;
use crate::validation::Problems;
use authentication_verifier::Action;

/// `POST /api/sla-policies` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PolicyPayload {
    priority: String,
    first_response_minutes: i32,
    resolution_minutes: i32,
    /// A business calendar (CRM-R45): the targets are then counted in its working time. Leave out
    /// for round-the-clock.
    #[serde(default)]
    calendar_pid: Option<Uuid>,
    /// The most minutes a ticket may wait for the customer (`pending`) before the sweep flags it
    /// (CRM-R64). Leave out for no limit.
    #[serde(default)]
    max_wait_minutes: Option<i32>,
    /// What the sweep does with a ticket past `max_wait_minutes` (CRM-R69): `flag` (the default),
    /// `resolve` it (a status change to `open` reopens it) or `escalate` it to `escalate_to`.
    #[serde(default)]
    wait_limit_action: Option<String>,
    /// The user (`person:<id>`; `worker:` is read as `person:`, CRM-D18) an `escalate` reassigns
    /// the ticket to; only with `escalate`.
    #[serde(default)]
    escalate_to: Option<String>,
    /// Days (1 to 365) a ticket may stay `resolved` before the sweep closes it (CRM-R82). Leave out
    /// to leave closing to a person.
    #[serde(default)]
    auto_close_days: Option<i32>,
}

/// `PUT /api/sla-policies/{pid}` body (CRM-T438): only the members present change; `null` clears an
/// optional one. The priority never changes, and the calendar has its own endpoint. Tickets already
/// open keep their deadlines; the wait limit and the days before closing apply from the next sweep.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PolicyChange {
    #[serde(default)]
    first_response_minutes: Option<i32>,
    #[serde(default)]
    resolution_minutes: Option<i32>,
    #[serde(default)]
    #[schemars(with = "Option<i32>")]
    max_wait_minutes: Patch<i32>,
    /// `flag`, `resolve` or `escalate`. Changing it from `escalate` clears `escalate_to`.
    #[serde(default)]
    wait_limit_action: Option<String>,
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    escalate_to: Patch<String>,
    #[serde(default)]
    #[schemars(with = "Option<i32>")]
    auto_close_days: Patch<i32>,
}

/// `PUT /api/sla-policies/{pid}/calendar` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PolicyCalendarPayload {
    /// The calendar, or `null` to go back to round-the-clock. Tickets already open keep their
    /// deadlines.
    calendar_pid: Option<Uuid>,
}

/// `POST /api/tickets` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TicketPayload {
    title: String,
    #[serde(default = "default_priority")]
    priority: String,
    #[serde(default = "default_ticket_channel")]
    channel: String,
    #[serde(default)]
    contact_pid: Option<Uuid>,
    #[serde(default)]
    assignee_ref: Option<String>,
    /// Optional owning team identifier for team-scoped ABAC policies (CRM-T326).
    #[serde(default)]
    team: Option<String>,
}

/// `POST /api/tickets/{pid}/assign` body (CRM-T317, CRM-T326): who (or which team) takes the
/// ticket over, and why.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AssignPayload {
    /// The new assignee, a `person:` URN, or `null` to leave the ticket unassigned; omit to keep.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    assignee_ref: Patch<String>,
    /// Optional owning team identifier, `null` to clear, or omit to keep (CRM-T326).
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    team: Patch<String>,
    /// Why; kept in the ticket's movement history.
    reason: String,
}

/// `PUT /api/tickets/{pid}/priority` body (audited; re-derives SLA).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PriorityPayload {
    priority: String,
    reason: String,
}

/// `POST /api/articles` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArticlePayload {
    title: String,
    body: String,
    #[serde(default)]
    keywords: Option<String>,
}

fn default_priority() -> String {
    "normal".to_string()
}
fn default_ticket_channel() -> String {
    "web".to_string()
}

/// Only the inputs that determined this ticket's deadlines. No mutable policy
/// reference or administrator details travel with a ticket.
#[derive(Deserialize)]
struct Terms {
    first_response_minutes: i32,
    resolution_minutes: i32,
    calendar: Option<WorkingHours>,
}

#[derive(Deserialize)]
struct WorkingHours {
    timezone: String,
    week: crate::rules::calendar::Week,
    holidays: Vec<crate::time::Date>,
}

impl Terms {
    fn read(value: serde_json::Value) -> Result<(sla::Targets, Option<Calendar>)> {
        let terms: Self = crate::json::stored(value, "sla_terms")?;
        let calendar = terms
            .calendar
            .map(|hours| {
                let days: Vec<_> = hours.holidays.into_iter().map(Into::into).collect();
                Calendar::build(&hours.timezone, &hours.week, &days)
                    .map_err(|_| Error::string("invalid stored SLA calendar"))
            })
            .transpose()?;
        Ok((
            sla::Targets {
                first_response_minutes: terms.first_response_minutes,
                resolution_minutes: terms.resolution_minutes,
            },
            calendar,
        ))
    }
}

/// Read policy and calendar in one snapshot at open or an audited priority change.
async fn promise(
    conn: &mut PgConnection,
    priority: &str,
    opened_at: DateTimeWithTimeZone,
    paused: sla::Paused,
) -> Result<(Option<sla::Deadlines>, Option<serde_json::Value>)> {
    let Some(mut terms) = sqlx::query_scalar!(
        r#"SELECT jsonb_build_object(
            'first_response_minutes', p.first_response_minutes,
            'resolution_minutes', p.resolution_minutes,
            'calendar', CASE WHEN c.pid IS NOT NULL THEN jsonb_build_object(
                'timezone', c.timezone, 'week', c.week, 'holidays', c.holidays) END) AS "terms!"
            FROM sla_policies p LEFT JOIN business_calendars c ON c.pid = p.calendar_pid
            WHERE p.deleted_at IS NULL AND p.priority = $1"#,
        priority
    )
    .fetch_optional(conn)
    .await?
    else {
        return Ok((None, None));
    };
    let (targets, calendar) = Terms::read(terms.clone())?;
    if let Some(calendar) = calendar {
        if let Some(due) = sla::working_deadlines(opened_at, targets, &calendar, paused) {
            return Ok((Some(due), Some(terms)));
        }
        tracing::warn!("SLA calendar horizon exceeded, using elapsed time for both deadlines");
        if let Some(fields) = terms.as_object_mut() {
            fields.remove("calendar");
        }
    }
    let due =
        sla::deadlines_paused(opened_at, targets, None, paused).or_overflow("ticket_deadlines")?;
    Ok((Some(due), Some(terms)))
}

/// The record-level decision on `ticket` for `caller` (CRM-T321): its obligations on an allow, a
/// `403` problem on a deny. A no-op returning no obligations while enforcement is off.
pub(super) fn authorize_ticket(
    caller: &MaybeAuthUser,
    action: Action,
    ticket: &tickets::Model,
) -> Result<Vec<String>> {
    crate::auth::authorize_record(caller, action, &crate::auth::ticket_resource_attrs(ticket))
        .map_err(super::record_rejection)
}

/// Whether a decision's obligations ask for the masked view.
fn masked(obligations: &[String]) -> bool {
    obligations.iter().any(|o| o == "mask")
}

/// The live ticket `pid`, or `404`.
async fn find_ticket<'e>(db: impl sqlx::PgExecutor<'e>, pid: Uuid) -> Result<tickets::Model> {
    rows::ticket(db, pid).await?.ok_or(Error::NotFound)
}

/// What is wrong with a policy's targets, its wait limit and its automatic closing, as made or as
/// a change would leave them.
fn check_policy(problems: &mut Problems, policy: &PolicyPayload) {
    if policy.first_response_minutes <= 0_i32 || policy.resolution_minutes <= 0_i32 {
        problems.push("SLA minutes must be positive".to_string());
    }
    if policy.first_response_minutes > policy.resolution_minutes {
        problems.push("first response target exceeds the resolution target".to_string());
    }
    if policy.max_wait_minutes.is_some_and(|m| m <= 0_i32) {
        problems.push_field("max_wait_minutes", "must be positive");
    }
    let action = policy.wait_limit_action.as_deref().unwrap_or("flag");
    if !["flag", "resolve", "escalate"].contains(&action) {
        problems.push_field("wait_limit_action", "one of flag, resolve, escalate");
    } else if action != "flag" && policy.max_wait_minutes.is_none() {
        problems.push_field("wait_limit_action", "needs a max_wait_minutes to act on");
    }
    if policy
        .auto_close_days
        .is_some_and(|d| !(1_i32..=365_i32).contains(&d))
    {
        problems.push_field("auto_close_days", "between 1 and 365");
    }
    if action == "escalate" {
        match policy.escalate_to.as_deref() {
            Some(user) => problems.require_user("escalate_to", user),
            None => problems.push_field("escalate_to", "escalating needs a worker"),
        }
    } else if policy.escalate_to.is_some() {
        problems.push_field("escalate_to", "only with the escalate action");
    }
}

/// `POST /api/sla-policies` — `422` naming `/priority` when that priority has a policy already.
#[debug_handler]
async fn create_policy(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(mut payload): Json<PolicyPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_token("priority", tokens::PRIORITIES, &payload.priority);
    payload.escalate_to = crate::rules::user_ref::normalise_opt(payload.escalate_to.take());
    check_policy(&mut problems, &payload);
    let action = payload.wait_limit_action.as_deref().unwrap_or("flag");
    problems.finish()?;
    let pool = db::pool(&ctx);
    let pid = Uuid::new_v4();
    let mut txn = pool.begin().await?;
    if let Some(calendar) = payload.calendar_pid
        && !super::calendars::hold(&mut txn, calendar).await?
    {
        return Err(unprocessable("that business calendar does not exist"));
    }
    // One live policy per priority (CRM-T427): with two, a deadline and a sweep could each go by
    // another one.
    let made = sqlx::query!(
        "INSERT INTO sla_policies (pid, priority, first_response_minutes, resolution_minutes, \
         calendar_pid, max_wait_minutes, wait_limit_action, escalate_to, auto_close_days) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
         ON CONFLICT (priority) WHERE deleted_at IS NULL DO NOTHING",
        pid,
        payload.priority,
        payload.first_response_minutes,
        payload.resolution_minutes,
        payload.calendar_pid,
        payload.max_wait_minutes,
        action,
        payload.escalate_to,
        payload.auto_close_days,
    )
    .execute(&mut *txn)
    .await?;
    if made.rows_affected() == 0 {
        return Err(super::invalid_field(
            "priority",
            "this priority already has an SLA policy",
        ));
    }
    Audit::record_on(&mut txn, "sla_policy", pid, "created", caller.actor(), None).await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// `PUT /api/sla-policies/{pid}` — change a policy's targets, its wait limit and its automatic
/// closing (CRM-T438). The audit row holds the numbers before and after, and not whom it escalates to.
#[debug_handler]
async fn update_policy(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(mut change): Json<PolicyChange>,
) -> Result<Response> {
    change.escalate_to.normalise_user();
    let mut txn = db::pool(&ctx).begin().await?;
    let held = sqlx::query_scalar!(
        "SELECT id FROM sla_policies WHERE pid = $1 AND deleted_at IS NULL FOR UPDATE",
        pid
    )
    .fetch_optional(&mut *txn)
    .await?;
    if held.is_none() {
        return Err(Error::NotFound);
    }
    let before = rows::sla_policy(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    let shown = |p: &crate::models::_entities::sla_policies::Model| {
        serde_json::json!({
            "first_response_minutes": p.first_response_minutes,
            "resolution_minutes": p.resolution_minutes,
            "max_wait_minutes": p.max_wait_minutes,
            "wait_limit_action": p.wait_limit_action,
            "auto_close_days": p.auto_close_days,
        })
    };
    let from = shown(&before);
    // The row is locked, so each column is written from it or from the change.
    let mut changed = Vec::new();
    let mut next = PolicyPayload {
        priority: before.priority,
        first_response_minutes: before.first_response_minutes,
        resolution_minutes: before.resolution_minutes,
        calendar_pid: before.calendar_pid,
        max_wait_minutes: before.max_wait_minutes,
        wait_limit_action: Some(before.wait_limit_action),
        escalate_to: before.escalate_to,
        auto_close_days: before.auto_close_days,
    };
    if let Some(minutes) = change.first_response_minutes {
        next.first_response_minutes = minutes;
        changed.push("first_response_minutes");
    }
    if let Some(minutes) = change.resolution_minutes {
        next.resolution_minutes = minutes;
        changed.push("resolution_minutes");
    }
    if change.max_wait_minutes.is_sent() {
        next.max_wait_minutes = change.max_wait_minutes.into_value();
        changed.push("max_wait_minutes");
    }
    if let Some(action) = change.wait_limit_action {
        // The person it went to belongs to the action being left.
        if action != "escalate" && !change.escalate_to.is_sent() {
            next.escalate_to = None;
        }
        next.wait_limit_action = Some(action);
        changed.push("wait_limit_action");
    }
    if change.escalate_to.is_sent() {
        next.escalate_to = change.escalate_to.into_value();
        changed.push("escalate_to");
    }
    if change.auto_close_days.is_sent() {
        next.auto_close_days = change.auto_close_days.into_value();
        changed.push("auto_close_days");
    }
    if changed.is_empty() {
        return Err(unprocessable("nothing to change"));
    }
    let mut problems = Problems::new();
    check_policy(&mut problems, &next);
    problems.finish()?;
    let row = sqlx::query_as!(
        crate::models::_entities::sla_policies::Model,
        "UPDATE sla_policies SET first_response_minutes = $2, resolution_minutes = $3, \
            max_wait_minutes = $4, wait_limit_action = $5, escalate_to = $6, auto_close_days = $7 \
            WHERE pid = $1 AND deleted_at IS NULL \
            RETURNING created_at, updated_at, id, pid, priority, first_response_minutes, \
            resolution_minutes, deleted_at AS \"deleted_at: DateTimeWithTimeZone\", calendar_pid, \
            max_wait_minutes, wait_limit_action, escalate_to, auto_close_days",
        pid,
        next.first_response_minutes,
        next.resolution_minutes,
        next.max_wait_minutes,
        next.wait_limit_action.as_deref().unwrap_or("flag"),
        next.escalate_to,
        next.auto_close_days,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "sla_policy",
        row.pid,
        "updated",
        caller.actor(),
        Some(serde_json::json!({ "fields": changed, "from": from, "to": shown(&row) })),
    )
    .await?;
    txn.commit().await?;
    format::json(row)
}

/// `DELETE /api/sla-policies/{pid}` — stop promising times for a priority (CRM-T438). Tickets
/// already open keep their deadlines; one opened later has none, and another policy can be made.
#[debug_handler]
async fn remove_policy(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let mut txn = db::pool(&ctx).begin().await?;
    let removed = sqlx::query_scalar!(
        "UPDATE sla_policies SET deleted_at = now() WHERE pid = $1 AND deleted_at IS NULL \
         RETURNING priority",
        pid
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?;
    Audit::record_on(
        &mut txn,
        "sla_policy",
        pid,
        "deleted",
        caller.actor(),
        Some(serde_json::json!({ "priority": removed })),
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// `PUT /api/sla-policies/{pid}/calendar` — count a policy's targets on a business calendar, or
/// stop (CRM-R45). Tickets already open keep the deadlines they were given.
#[debug_handler]
async fn set_policy_calendar(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<PolicyCalendarPayload>,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let mut txn = pool.begin().await?;
    if let Some(calendar) = payload.calendar_pid
        && !super::calendars::hold(&mut txn, calendar).await?
    {
        return Err(unprocessable("that business calendar does not exist"));
    }
    let row = sqlx::query_as!(
        crate::models::_entities::sla_policies::Model,
        "UPDATE sla_policies SET calendar_pid = $2 WHERE pid = $1 AND deleted_at IS NULL \
            RETURNING created_at, updated_at, id, pid, priority, first_response_minutes, \
            resolution_minutes, deleted_at AS \"deleted_at: DateTimeWithTimeZone\", calendar_pid, \
            max_wait_minutes, wait_limit_action, escalate_to, auto_close_days",
        pid,
        payload.calendar_pid,
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?;
    Audit::record_on(
        &mut txn,
        "sla_policy",
        row.pid,
        "calendar_set",
        caller.actor(),
        Some(serde_json::json!({ "calendar_pid": payload.calendar_pid })),
    )
    .await?;
    txn.commit().await?;
    format::json(row)
}

/// `GET /api/sla-policies`.
#[debug_handler]
async fn list_policies(State(ctx): State<AppContext>) -> Result<Response> {
    format::json(rows::sla_policies(db::pool(&ctx)).await?)
}

/// `POST /api/tickets` — open; deadlines derive from the priority's
/// policy at open (CRM-R11).
#[debug_handler]
async fn create_ticket(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(mut payload): Json<TicketPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_text("title", &payload.title);
    problems.require_token("priority", tokens::PRIORITIES, &payload.priority);
    problems.require_token("channel", tokens::TICKET_CHANNELS, &payload.channel);
    payload.assignee_ref = crate::rules::user_ref::normalise_opt(payload.assignee_ref.take());
    problems.user_opt("assignee_ref", payload.assignee_ref.as_deref());
    let team = payload
        .team
        .take()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(t) = team.as_deref() {
        problems.not_masked("team", t);
        if t.len() > 64 {
            problems.push_field("team", "must be at most 64 characters");
        }
    }
    problems.finish()?;
    let pool = db::pool(&ctx);
    let opened_at: DateTimeWithTimeZone = crate::clock::now();
    let mut txn = pool.begin().await?;
    // The contact must be live, and stays so until the ticket is saved: an erasure under way waits
    // for this ticket, then sees it open and is refused (CRM-T409).
    let account_pid = if let Some(contact) = payload.contact_pid {
        if !rows::hold_live_contact(&mut txn, contact).await? {
            return Err(Error::NotFound);
        }
        rows::contact(&mut *txn, contact)
            .await?
            .ok_or(Error::NotFound)?
            .account_pid
    } else {
        None
    };
    let (deadlines, terms) = promise(
        &mut txn,
        &payload.priority,
        opened_at,
        sla::Paused::default(),
    )
    .await?;
    let pid = Uuid::new_v4();
    sqlx::query!(
        "INSERT INTO tickets (pid, contact_pid, account_pid, assignee_ref, team, title, priority, \
         channel, status, opened_at, first_response_due_at, resolution_due_at, \
         first_response_breached, resolution_breached, sla_terms) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'open', $9, $10, $11, false, false, $12)",
        pid,
        payload.contact_pid,
        account_pid,
        payload.assignee_ref,
        team,
        payload.title,
        payload.priority,
        payload.channel,
        opened_at,
        deadlines.as_ref().map(|d| d.first_response_due_at),
        deadlines.as_ref().map(|d| d.resolution_due_at),
        terms,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "ticket",
        pid,
        "ticket_opened",
        caller.actor(),
        None,
    )
    .await?;
    streaming::emit_in(
        &mut txn,
        "ticket",
        "ticket_opened",
        &pid.to_string(),
        NO_TITLE,
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// `GET /api/tickets?status=` — the queue with **live** breach flags
/// (computed on read; the sweep persists + emits them).
#[derive(Debug, Deserialize)]
struct TicketListParams {
    #[serde(default)]
    status: Option<String>,
}

#[debug_handler]
async fn list_tickets(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Query(params): Query<TicketListParams>,
    uri: axum::http::Uri,
) -> Result<Response> {
    let page = Page::new(&uri, 1000)?;
    if let Some(status) = &params.status {
        let mut problems = Problems::new();
        problems.require_token("status", tokens::TICKET_STATUSES, status);
        problems.finish()?;
    }
    let pool = db::pool(&ctx);
    let (status, caller_ref) = (params.status.as_deref(), &caller);
    let now: DateTimeWithTimeZone = crate::clock::now();
    // Filled from tickets the caller may read (CRM-T326).
    let filled = page
        .fill(|limit, offset| async move {
            rows::tickets_page(pool, status, limit, offset)
                .await?
                .into_iter()
                .map(|ticket| listed_ticket(caller_ref, ticket, now))
                .collect::<Result<Vec<_>>>()
        })
        .await?;
    Audit::record_read_on(
        pool,
        "ticket",
        Uuid::nil(),
        "ticket_list_read",
        caller.actor(),
        Some(serde_json::json!({ "returned": filled.rows.len() })),
    )
    .await?;
    page.respond_filled(filled)
}

/// One ticket as `GET /api/tickets` lists it, with its live breach flags, or `None` when
/// `caller` may not read it, as a single read would refuse it (CRM-T321); a masked one has no
/// title.
fn listed_ticket(
    caller: &MaybeAuthUser,
    mut ticket: tickets::Model,
    now: DateTimeWithTimeZone,
) -> Result<Option<serde_json::Value>> {
    let Ok(obligations) = authorize_ticket(caller, Action::Read, &ticket) else {
        return Ok(None);
    };
    if masked(&obligations) {
        ticket.title = crate::auth::MASKED.to_string();
    }
    // A ticket waiting for the customer has a stopped clock (CRM-R55).
    let clock = sla::clock_now(now, ticket.paused_at);
    let live_first = ticket
        .first_response_due_at
        .is_some_and(|due| sla::first_response_breached(clock, due, ticket.first_responded_at));
    let live_resolution = ticket
        .resolution_due_at
        .is_some_and(|due| sla::resolution_breached(clock, due, ticket.resolved_at));
    let mut value =
        serde_json::to_value(&ticket).map_err(|_| Error::string("a ticket could not be shown"))?;
    if let Some(object) = value.as_object_mut() {
        object.insert("live_first_response_breached".into(), live_first.into());
        object.insert("live_resolution_breached".into(), live_resolution.into());
    }
    Ok(Some(value))
}

/// A deployment-set ticket theme definition (CRM-T319).
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub(crate) struct TicketTheme {
    pub key: String,
    pub label: String,
    pub active: bool,
}

/// `PUT /api/ticket-themes` body (CRM-T319).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TicketThemePayload {
    key: String,
    label: String,
    #[serde(default = "default_true")]
    active: bool,
}

const fn default_true() -> bool {
    true
}

/// A human-chosen theme assignment on a ticket (CRM-T319, CRM-D13: never inferred).
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub(crate) struct TicketThemeAssignment {
    pub theme_key: String,
    pub theme_label: String,
    pub action: Option<String>,
    pub closed_on: Option<crate::time::Date>,
}

/// `PUT /api/tickets/{pid}/theme` response (CRM-T319).
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct TicketThemeResponse {
    pub theme: Option<TicketThemeAssignment>,
}

/// `PUT /api/tickets/{pid}/theme` body (CRM-T319). Send `theme_key: null` to clear the assignment.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TicketThemeAssignPayload {
    theme_key: Option<String>,
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    closed_on: Option<crate::time::Date>,
}

/// `GET /api/tickets/{pid}`: the ticket and its activities, oldest first.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct TicketDetail {
    ticket: tickets::Model,
    /// What a customer's reply puts in its subject, in square brackets, so that the reply finds
    /// this ticket (CRM-R88).
    reference: String,
    activities: Vec<activities::Model>,
    /// Who the ticket was handed to, from whom, by whom and why, oldest first (CRM-T317).
    movements: Vec<crate::models::ticket_movements::Movement>,
    /// Each resolution a reopen undid, oldest first (CRM-T317).
    reopenings: Vec<crate::models::ticket_movements::Reopening>,
    /// How many times the ticket was reopened: the length of `reopenings`.
    reopen_count: usize,
    /// The human-chosen deployment theme, optional action, and closed-on date (CRM-T319).
    theme: Option<TicketThemeAssignment>,
}

/// What the sweep did with the tickets past their policy's wait limit.
#[derive(Debug, Default)]
struct WaitSweep {
    exceeded: u64,
    resolved: u64,
    escalated: u64,
}

/// Act on each `pending` ticket that has waited longer than its policy's `max_wait_minutes`, once
/// (CRM-R64, CRM-R69): `flag` stores the moment and emits `ticket_wait_limit_exceeded`; `escalate`
/// does that and hands the ticket to the policy's worker; `resolve` resolves it, the clock resuming
/// as for any status change. A ticket stays `pending` unless the policy resolves it.
async fn sweep_waiting(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    now: DateTimeWithTimeZone,
) -> Result<WaitSweep> {
    let pool = db::pool(ctx);
    let policies = rows::sla_policies(pool).await?;
    let mut done = WaitSweep::default();
    if policies.iter().all(|p| p.max_wait_minutes.is_none()) {
        return Ok(done);
    }
    let waiting = rows::tickets_with_status(pool, &["pending"]).await?;
    for ticket in waiting
        .into_iter()
        .filter(|t| t.wait_limit_exceeded_at.is_none())
    {
        let (Some(limit), Some(since)) = (
            policies
                .iter()
                .find(|p| p.priority == ticket.priority)
                .and_then(|p| p.max_wait_minutes),
            ticket.paused_at,
        ) else {
            continue;
        };
        let exceeded = |minutes: i32| {
            now.duration_since(since) > jiff::SignedDuration::from_mins(i64::from(minutes))
        };
        if !exceeded(limit) {
            continue;
        }
        let pid = ticket.pid;
        let mut txn = pool.begin().await?;
        let Some(locked) = rows::ticket_for_update(&mut *txn, pid).await? else {
            continue;
        };
        if locked.status != "pending"
            || locked.paused_at != Some(since)
            || locked.priority != ticket.priority
            || locked.wait_limit_exceeded_at.is_some()
        {
            continue;
        }
        let Some(policy) = rows::sla_policy_of_priority(&mut *txn, &locked.priority).await? else {
            continue;
        };
        if !policy.max_wait_minutes.is_some_and(exceeded) {
            continue;
        }
        let action = policy.wait_limit_action.as_str();
        if action == "resolve" {
            change_status(&mut txn, caller, locked, "resolved", Some("wait_limit")).await?;
            done.resolved = done.resolved.tally(1);
        } else {
            let escalate = action == "escalate";
            mark_wait_exceeded(
                &mut txn,
                caller,
                &locked,
                now,
                escalate,
                policy.escalate_to.as_deref(),
            )
            .await?;
            if escalate {
                done.escalated = done.escalated.tally(1);
            }
        }
        streaming::emit_in(
            &mut txn,
            "ticket",
            "ticket_wait_limit_exceeded",
            &pid.to_string(),
            NO_TITLE,
            caller.actor(),
            Some(serde_json::json!({ "waiting_since": since, "action": action })),
        )
        .await?;
        txn.commit().await?;
        done.exceeded = done.exceeded.tally(1);
    }
    Ok(done)
}

/// Flag a locked ticket and optionally hand it to the escalation worker.
async fn mark_wait_exceeded(
    txn: &mut PgConnection,
    caller: &MaybeAuthUser,
    locked: &tickets::Model,
    now: DateTimeWithTimeZone,
    escalate: bool,
    escalate_to: Option<&str>,
) -> Result<()> {
    let pid = locked.pid;
    sqlx::query!(
        "UPDATE tickets SET wait_limit_exceeded_at = $2, \
         assignee_ref = CASE WHEN $3 THEN $4 ELSE assignee_ref END \
         WHERE id = $1 AND deleted_at IS NULL",
        locked.id,
        now,
        escalate,
        escalate_to,
    )
    .execute(&mut *txn)
    .await?;
    if escalate {
        crate::models::ticket_movements::record(
            &mut *txn,
            crate::models::ticket_movements::Move {
                ticket_pid: pid,
                from_ref: locked.assignee_ref.as_deref(),
                to_ref: escalate_to,
                via: crate::models::ticket_movements::Via::Escalation,
                reason: "the ticket waited past its policy's limit",
                actor_ref: caller.actor(),
            },
        )
        .await?;
        Audit::record_on(
            &mut *txn,
            "ticket",
            pid,
            "ticket_escalated",
            caller.actor(),
            Some(serde_json::json!({ "to": escalate_to, "via": "wait_limit" })),
        )
        .await?;
    }
    Ok(())
}

/// Close each `resolved` ticket that has stayed so for longer than its policy's `auto_close_days`
/// (CRM-R82), as a status change audited with `via: auto_close`. Returns how many it closed. A
/// reopened ticket has no `resolved_at`, so it is not counted from its first resolution.
async fn sweep_closing(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    now: DateTimeWithTimeZone,
) -> Result<u64> {
    let pool = db::pool(ctx);
    let days: std::collections::HashMap<String, i32> = rows::sla_policies(pool)
        .await?
        .into_iter()
        .filter_map(|p| p.auto_close_days.map(|d| (p.priority, d)))
        .collect();
    if days.is_empty() {
        return Ok(0);
    }
    let resolved = rows::tickets_with_status(pool, &["resolved"]).await?;
    let mut closed = 0;
    for ticket in resolved {
        let (Some(limit), Some(since)) = (days.get(&ticket.priority), ticket.resolved_at) else {
            continue;
        };
        let Some(allowed) = crate::time::days(i64::from(*limit)) else {
            continue;
        };
        if now.duration_since(since) <= allowed {
            continue;
        }
        // As the ticket is now: another sweep or the customer may have moved it off `resolved`, or
        // it may have been resolved afresh since the list was read.
        let mut txn = pool.begin().await?;
        let Some(locked) = rows::ticket_for_update(&mut *txn, ticket.pid).await? else {
            continue;
        };
        if locked.status != "resolved"
            || locked.resolved_at != Some(since)
            || locked.priority != ticket.priority
        {
            continue;
        }
        let current = rows::sla_policy_of_priority(&mut *txn, &locked.priority).await?;
        if current.and_then(|p| p.auto_close_days) != Some(*limit) {
            continue;
        }
        change_status(&mut txn, caller, locked, "closed", Some("auto_close")).await?;
        txn.commit().await?;
        closed = closed.tally(1);
    }
    Ok(closed)
}

/// `POST /api/sla/sweep`: how many tickets crossed a deadline in this sweep.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[expect(
    clippy::struct_field_names,
    reason = "the `new_` names are what clients read"
)]
pub(crate) struct SlaSweep {
    new_breaches: u64,
    /// Waiting tickets found past their policy's `max_wait_minutes` in this sweep (CRM-R64).
    new_wait_limits_exceeded: u64,
    /// Of those, tickets the policy resolved (CRM-R69).
    new_wait_limit_resolved: u64,
    /// Of those, tickets the policy reassigned to its worker (CRM-R69).
    new_wait_limit_escalated: u64,
    /// Resolved tickets the policy closed after their days were up (CRM-R82).
    new_auto_closed: u64,
}

/// `GET /api/tickets/{pid}` — one ticket + its activities.
#[debug_handler]
async fn get_ticket(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let mut ticket = find_ticket(pool, pid).await?;
    // The record-level decision comes before anything is read or audited as read (CRM-T321).
    let obligations = authorize_ticket(&caller, Action::Read, &ticket)?;
    Audit::record_read_on(
        pool,
        "ticket",
        ticket.pid,
        "ticket_read",
        caller.actor(),
        None,
    )
    .await?;
    let mut activity_rows = rows::activities_of(pool, "ticket", ticket.pid).await?;
    let mut movements = crate::models::ticket_movements::of_ticket(pool, ticket.pid).await?;
    let reopenings = crate::models::ticket_movements::reopenings_of(pool, ticket.pid).await?;
    let mut theme = sqlx::query!(
        "SELECT a.theme_key, t.label AS theme_label, a.action, a.closed_on \
         FROM ticket_theme_assignments a JOIN ticket_themes t ON t.key = a.theme_key \
         WHERE a.ticket_pid = $1",
        ticket.pid,
    )
    .fetch_optional(pool)
    .await?
    .map(|row| -> Result<TicketThemeAssignment> {
        let action = row
            .action
            .as_deref()
            .map(crate::crypto::open)
            .transpose()
            .map_err(|e| Error::string(&e.to_string()))?;
        Ok(TicketThemeAssignment {
            theme_key: row.theme_key,
            theme_label: row.theme_label,
            action,
            closed_on: row.closed_on,
        })
    })
    .transpose()?;
    if masked(&obligations) {
        ticket.title = crate::auth::MASKED.to_string();
        for activity in &mut activity_rows {
            activity.summary = crate::auth::MASKED.to_string().into();
        }
        for movement in &mut movements {
            movement.reason = crate::auth::MASKED.to_string();
        }
        if let Some(ref mut t) = theme
            && t.action.is_some()
        {
            t.action = Some(crate::auth::MASKED.to_string());
        }
    }
    format::json(TicketDetail {
        reference: reference(ticket.pid),
        ticket,
        activities: activity_rows,
        movements,
        reopen_count: reopenings.len(),
        reopenings,
        theme,
    })
}

/// What leaving `pending` does to a ticket's clock.
struct Resumed {
    /// The waiting that now counts against each deadline, the earlier waiting included.
    paused: sla::Paused,
    /// The adjusted deadlines, absent for a ticket opened without targets.
    deadlines: Option<sla::Deadlines>,
}

/// Work out what resuming a ticket that was paused at `paused_at` does at `now`: each deadline moves
/// by the waiting that counted against it, in working time on the policy's calendar.
async fn resume_clock(
    conn: &mut PgConnection,
    ticket: &tickets::Model,
    paused_at: DateTimeWithTimeZone,
    now: DateTimeWithTimeZone,
) -> Result<Resumed> {
    let policy = sqlx::query_scalar!(
        "SELECT sla_terms FROM tickets WHERE id = $1 AND deleted_at IS NULL",
        ticket.id
    )
    .fetch_one(conn)
    .await?
    .map(Terms::read)
    .transpose()?;
    let calendar = policy.as_ref().and_then(|(_, calendar)| calendar.as_ref());
    let counted = |waited: i64, due, met| {
        sla::pause_counted(calendar, paused_at, now, due, met)
            .and_then(|more| waited.checked_add(more))
            .or_overflow("paused_seconds")
    };
    let paused = sla::Paused {
        first_response_seconds: counted(
            ticket.first_response_paused_seconds,
            ticket.first_response_due_at,
            ticket.first_responded_at.is_some(),
        )?,
        resolution_seconds: counted(
            ticket.resolution_paused_seconds,
            ticket.resolution_due_at,
            ticket.resolved_at.is_some(),
        )?,
    };
    let deadlines = if let Some((targets, calendar)) = policy {
        Some(
            sla::deadlines_paused(ticket.opened_at, targets, calendar.as_ref(), paused)
                .or_overflow("ticket_deadlines")?,
        )
    } else if let (Some(first), Some(resolution)) =
        (ticket.first_response_due_at, ticket.resolution_due_at)
    {
        // Before CRM-T450 the original calendar and targets were not stored.
        let extend = |due: DateTimeWithTimeZone, total: i64, previous: i64| {
            total
                .checked_sub(previous)
                .and_then(|more| due.checked_add(jiff::SignedDuration::from_secs(more)))
                .or_overflow("legacy_deadline")
        };
        Some(sla::Deadlines {
            first_response_due_at: extend(
                first,
                paused.first_response_seconds,
                ticket.first_response_paused_seconds,
            )?,
            resolution_due_at: extend(
                resolution,
                paused.resolution_seconds,
                ticket.resolution_paused_seconds,
            )?,
        })
    } else {
        None
    };
    Ok(Resumed { paused, deadlines })
}

/// `POST /api/tickets/{pid}/status` — one lifecycle transition;
/// `resolved` stamps `resolved_at`.
#[debug_handler]
async fn ticket_status(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<StatusPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_token("to", tokens::TICKET_STATUSES, &payload.to);
    problems.finish()?;
    transition(&ctx, &caller, pid, &payload.to, None, Mover::Person).await
}

/// The reference a reply carries for the ticket `pid` (CRM-R88): `T-` and the first eight hex
/// digits of its pid.
fn reference(pid: Uuid) -> String {
    format!(
        "T-{}",
        pid.simple().to_string().chars().take(8).collect::<String>()
    )
}

/// The first `[T-xxxxxxxx]` in `subject`, as its eight hex digits.
fn reference_in(subject: &str) -> Option<String> {
    let lower = subject.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(at) = rest.find("[t-") {
        let after = at.checked_add(3).and_then(|start| rest.get(start..))?;
        if let Some(digits) = after.get(..8)
            && after.get(8..9) == Some("]")
            && digits.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(digits.to_string());
        }
        rest = after;
    }
    None
}

/// The mailbox in a `From` value: what is inside `<...>` when there is such a part, in lower case.
/// `None` for a value whose brackets cannot be read (one alone, or `>` before `<`): malformed input
/// is rejected and never guessed at.
fn address_in(from: &str) -> Option<String> {
    let inner = match (from.rfind('<'), from.rfind('>')) {
        (Some(open), Some(close)) if open < close => from.get(open.checked_add(1)?..close)?,
        (None, None) => from,
        _ => return None,
    };
    Some(inner.trim().to_ascii_lowercase())
}

/// `POST /webhooks/inbound-email` body: the two things a reply is recognised by. Anything else a
/// sender includes (the text, the headers) is not read and is not kept.
#[derive(Debug, Deserialize)]
struct InboundMail {
    /// The sender's `From` value, with or without a display name.
    from: String,
    /// The subject, which carries the ticket's reference.
    subject: String,
}

/// What became of one inbound message (CRM-R88).
async fn recognise_reply(ctx: &AppContext, mail: &InboundMail) -> Result<&'static str> {
    let Some(digits) = reference_in(&mail.subject) else {
        return Ok("no_reference");
    };
    let pool = db::pool(ctx);
    let found = sqlx::query_scalar!(
        "SELECT pid FROM tickets WHERE deleted_at IS NULL AND pid::text LIKE $1 LIMIT 2",
        format!("{digits}%"),
    )
    .fetch_all(pool)
    .await?;
    let pid: Uuid = match found.as_slice() {
        [] => return Ok("unknown_ticket"),
        [one] => *one,
        _ => return Ok("ambiguous_reference"),
    };
    let ticket = find_ticket(pool, pid).await?;
    // The sender must be the person the ticket is about: the mailbox the person service gives for
    // its contact, not an address the message names for itself.
    let contact = match ticket.contact_pid {
        Some(contact_pid) => rows::contact(pool, contact_pid).await?,
        None => None,
    };
    let known = match &contact {
        Some(contact) => crate::clients::email_address(&contact.person_ref).await,
        None => None,
    };
    let sender = address_in(&mail.from);
    if sender.is_none() || known.and_then(|address| address_in(&address)) != sender {
        return Ok("unverified_sender");
    }
    match ticket.status.as_str() {
        "pending" => {
            transition(
                ctx,
                &MaybeAuthUser(None),
                ticket.pid,
                "open",
                Some("inbound_mail"),
                Mover::Service,
            )
            .await?;
            Ok("resumed")
        }
        "open" => Ok("already_open"),
        _ => Ok("ignored"),
    }
}

/// `POST /webhooks/inbound-email` — a customer's reply, as a mail service forwards it (CRM-R88).
/// Signed like `/webhooks/email`; `404` when no secret is configured. It answers `200` with the
/// outcome for every well-formed message, so a mail service does not retry one it was right to
/// ignore.
#[debug_handler]
async fn inbound_email(
    State(ctx): State<AppContext>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<Response> {
    use axum::http::StatusCode;
    match crate::webhook::signed_request(&headers, &body) {
        None => return Ok(StatusCode::NOT_FOUND.into_response()),
        Some(false) => return Ok(StatusCode::UNAUTHORIZED.into_response()),
        Some(true) => {}
    }
    let Ok(mail) = serde_json::from_slice::<InboundMail>(&body) else {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    };
    let result = recognise_reply(&ctx, &mail).await?;
    if result != "resumed" {
        // Only a resumed ticket changed, and its move is audited.
        crate::middleware::write_audit::nothing_changed();
    }
    format::json(serde_json::json!({ "result": result }))
}

/// `POST /api/tickets/{pid}/customer-reply` — the customer has answered (CRM-R63): a ticket
/// waiting for them goes back to `open` and its SLA clock starts again, exactly as a status
/// change would. A ticket already `open` is returned as it is; one that is resolved or closed is
/// refused, because a reply does not reopen it.
#[debug_handler]
async fn ticket_customer_reply(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let ticket = find_ticket(db::pool(&ctx), pid).await?;
    authorize_ticket(&caller, authentication_verifier::Action::Write, &ticket)?;
    match ticket.status.as_str() {
        "pending" => {
            transition(
                &ctx,
                &caller,
                pid,
                "open",
                Some("customer_reply"),
                Mover::Person,
            )
            .await
        }
        "open" => {
            // Already open: the reply moves nothing.
            crate::middleware::write_audit::nothing_changed();
            format::json(mask_ticket_if_needed(&caller, ticket))
        }
        other => Err(unprocessable(&format!(
            "a customer reply does not reopen a {other} ticket"
        ))),
    }
}

/// Move the ticket `pid` to `to`, resuming or stopping its SLA clock (CRM-R55); `via` names what
/// caused it. The ticket is read again and locked in the transaction that changes it, so the
/// change is decided on the row as it is.
/// Who moves a ticket, which decides whether a record-level decision applies (CRM-T321).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mover {
    /// A person, through the API: their record-level write decision on the ticket applies.
    Person,
    /// The service on its own rules (a sweep's policy, a verified customer reply): no person's
    /// decision applies, so one ticket a sweep's caller could not write cannot stop the sweep, and
    /// an inbound reply, which has no signed-in user, still reopens its ticket.
    Service,
}

/// Set `ticket.resolved_at` for a move from `from` to `to`: `resolved` stamps it, a reopen
/// (`resolved` to `open`) clears it. Returns the resolution a reopen undid, which the ticket's
/// history keeps (CRM-T317).
fn stamp_resolution(
    ticket: &mut tickets::Model,
    from: &str,
    to: &str,
) -> Option<DateTimeWithTimeZone> {
    if to == "resolved" {
        ticket.resolved_at = Some(crate::clock::now());
        None
    } else if to == "open" && from == "resolved" {
        ticket.resolved_at.take()
    } else {
        None
    }
}

async fn transition(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    pid: Uuid,
    to: &str,
    via: Option<&str>,
    mover: Mover,
) -> Result<Response> {
    let mut txn = db::pool(ctx).begin().await?;
    let ticket = rows::ticket_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    if mover == Mover::Person {
        authorize_ticket(caller, Action::Write, &ticket)?;
    }
    let row = change_status(&mut txn, caller, ticket, to, via).await?;
    txn.commit().await?;
    format::json(mask_ticket_for_mover(mover, caller, row))
}

/// Move `ticket`, which the caller's transaction has locked, to status `to`: the lifecycle check, the
/// SLA clock, the row, its audit and its event. `422` when the lifecycle does not allow it.
async fn change_status(
    txn: &mut PgConnection,
    caller: &MaybeAuthUser,
    ticket: tickets::Model,
    to: &str,
    via: Option<&str>,
) -> Result<tickets::Model> {
    lifecycle::check("ticket", lifecycle::TICKET, &ticket.status, to)
        .map_err(|e| unprocessable(&e.to_string()))?;
    // The SLA clock stops while the ticket waits for the customer and starts again when it leaves
    // `pending`, moving each deadline by the waiting that counted against it (CRM-R55).
    let now: DateTimeWithTimeZone = crate::clock::now();
    let resumed = match ticket.paused_at {
        Some(paused_at) if ticket.status == "pending" => {
            Some(resume_clock(&mut *txn, &ticket, paused_at, now).await?)
        }
        _ => None,
    };
    let from = ticket.status.clone();
    let mut next = ticket;
    next.status = to.to_string();
    if to == "pending" {
        next.paused_at = Some(now);
    } else if let Some(resumed) = resumed {
        next.paused_at = None;
        next.wait_limit_exceeded_at = None;
        next.first_response_paused_seconds = resumed.paused.first_response_seconds;
        next.resolution_paused_seconds = resumed.paused.resolution_seconds;
        if let Some(deadlines) = resumed.deadlines {
            next.first_response_due_at = Some(deadlines.first_response_due_at);
            next.resolution_due_at = Some(deadlines.resolution_due_at);
        }
    }
    let undone = stamp_resolution(&mut next, &from, to);
    let row = sqlx::query_as!(
        tickets::Model,
        "UPDATE tickets SET status = $2, paused_at = $3, wait_limit_exceeded_at = $4, \
            first_response_paused_seconds = $5, resolution_paused_seconds = $6, \
            first_response_due_at = $7, resolution_due_at = $8, resolved_at = $9 WHERE id = $1 \
            RETURNING created_at, updated_at, id, pid, contact_pid, account_pid, assignee_ref, team, title, \
            priority, channel, status, opened_at, first_response_due_at AS \"first_response_due_at: \
            DateTimeWithTimeZone\", resolution_due_at AS \"resolution_due_at: DateTimeWithTimeZone\", \
            first_responded_at AS \"first_responded_at: DateTimeWithTimeZone\", resolved_at AS \
            \"resolved_at: DateTimeWithTimeZone\", first_response_breached, resolution_breached, \
            deleted_at AS \"deleted_at: DateTimeWithTimeZone\", board_position, paused_at AS \"paused_at: \
            DateTimeWithTimeZone\", first_response_paused_seconds, resolution_paused_seconds, \
            wait_limit_exceeded_at AS \"wait_limit_exceeded_at: DateTimeWithTimeZone\"",
        next.id,
        next.status,
        next.paused_at,
        next.wait_limit_exceeded_at,
        next.first_response_paused_seconds,
        next.resolution_paused_seconds,
        next.first_response_due_at,
        next.resolution_due_at,
        next.resolved_at,
    )
    .fetch_one(&mut *txn)
    .await?;
    if let Some(resolved_at) = undone {
        crate::models::ticket_movements::record_reopening(
            &mut *txn,
            row.pid,
            resolved_at,
            caller.actor(),
        )
        .await?;
    }
    let kind = match to {
        "resolved" => "ticket_resolved",
        "closed" => "ticket_closed",
        _ => "ticket_status_changed",
    };
    Audit::record_on(
        &mut *txn,
        "ticket",
        row.pid,
        kind,
        caller.actor(),
        Some(match via {
            Some(via) => serde_json::json!({ "from": from, "via": via }),
            None => serde_json::json!({ "from": from }),
        }),
    )
    .await?;
    streaming::emit_in(
        &mut *txn,
        "ticket",
        kind,
        &row.pid.to_string(),
        NO_TITLE,
        caller.actor(),
        None,
    )
    .await?;
    Ok(row)
}

/// Mask `ticket.title` for API callers when their read decision carries a `mask` obligation.
fn mask_ticket_for_mover(
    mover: Mover,
    caller: &MaybeAuthUser,
    ticket: tickets::Model,
) -> tickets::Model {
    if matches!(mover, Mover::Person) {
        mask_ticket_if_needed(caller, ticket)
    } else {
        ticket
    }
}

/// Mask `ticket.title` when `caller`'s read decision on this ticket carries a `mask` obligation.
pub(super) fn mask_ticket_if_needed(
    caller: &MaybeAuthUser,
    mut ticket: tickets::Model,
) -> tickets::Model {
    if crate::auth::authorize_record(
        caller,
        authentication_verifier::Action::Read,
        &crate::auth::ticket_resource_attrs(&ticket),
    )
    .map_or(true, |obligations| obligations.iter().any(|o| o == "mask"))
    {
        ticket.title = crate::auth::MASKED.to_string();
    }
    ticket
}

/// `POST /api/tickets/{pid}/assign` — hand the ticket to another person, or to no one, with a reason
/// (CRM-T317). The move is the caller's: their record-level write decision applies (CRM-T321). It is
/// kept in the ticket's append-only movement history and audited with the two assignees, not the
/// reason; a reason is free text and stays in the history alone. A move to the assignee it already
/// has, or of a closed ticket, is `422`.
/// Validate and normalise the assignee and team patches for `POST /api/tickets/{pid}/assign`.
fn parse_assign_patches(
    payload: &mut AssignPayload,
    problems: &mut Problems,
) -> (Patch<String>, Patch<String>) {
    let assignee = match std::mem::take(&mut payload.assignee_ref) {
        Patch::Keep => Patch::Keep,
        Patch::Clear => Patch::Clear,
        Patch::Set(v) => match crate::rules::user_ref::normalise_opt(Some(v)) {
            Some(norm) => {
                problems.user_opt("assignee_ref", Some(&norm));
                Patch::Set(norm)
            }
            None => Patch::Clear,
        },
    };
    let team = match std::mem::take(&mut payload.team) {
        Patch::Keep => Patch::Keep,
        Patch::Clear => Patch::Clear,
        Patch::Set(v) => {
            let trimmed = v.trim().to_string();
            if trimmed.is_empty() {
                Patch::Clear
            } else {
                problems.not_masked("team", &trimmed);
                if trimmed.len() > 64 {
                    problems.push_field("team", "must be at most 64 characters");
                }
                Patch::Set(trimmed)
            }
        }
    };
    (assignee, team)
}

#[debug_handler]
async fn assign_ticket(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(mut payload): Json<AssignPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    let (next_assignee_patch, next_team_patch) = parse_assign_patches(&mut payload, &mut problems);
    problems.require_text("reason", &payload.reason);
    problems.not_masked("reason", &payload.reason);
    problems.finish()?;
    let mut txn = db::pool(&ctx).begin().await?;
    let ticket = rows::ticket_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    authorize_ticket(&caller, Action::Write, &ticket)?;
    if ticket.status == "closed" {
        return Err(unprocessable("a closed ticket is not reassigned"));
    }
    let next_assignee = match next_assignee_patch {
        Patch::Keep => ticket.assignee_ref.clone(),
        Patch::Clear => None,
        Patch::Set(v) => Some(v),
    };
    let next_team = match next_team_patch {
        Patch::Keep => ticket.team.clone(),
        Patch::Clear => None,
        Patch::Set(v) => Some(v),
    };
    if ticket.assignee_ref == next_assignee && ticket.team == next_team {
        return Err(unprocessable("the ticket is already with that assignee"));
    }
    sqlx::query!(
        "UPDATE tickets SET assignee_ref = $2, team = $3 WHERE id = $1 AND deleted_at IS NULL",
        ticket.id,
        next_assignee,
        next_team,
    )
    .execute(&mut *txn)
    .await?;
    crate::models::ticket_movements::record(
        &mut *txn,
        crate::models::ticket_movements::Move {
            ticket_pid: pid,
            from_ref: ticket.assignee_ref.as_deref(),
            to_ref: next_assignee.as_deref(),
            via: crate::models::ticket_movements::Via::Person,
            reason: payload.reason.trim(),
            actor_ref: caller.actor(),
        },
    )
    .await?;
    let mut handover = serde_json::json!({
        "from": ticket.assignee_ref,
        "to": next_assignee,
    });
    if ticket.team != next_team
        && let Some(map) = handover.as_object_mut()
    {
        map.insert("from_team".to_string(), serde_json::json!(ticket.team));
        map.insert("to_team".to_string(), serde_json::json!(next_team));
    }
    Audit::record_on(
        &mut txn,
        "ticket",
        pid,
        "reassigned",
        caller.actor(),
        Some(handover.clone()),
    )
    .await?;
    streaming::emit_in(
        &mut txn,
        "ticket",
        "ticket_reassigned",
        &pid.to_string(),
        NO_TITLE,
        caller.actor(),
        Some(handover),
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// `PUT /api/tickets/{pid}/priority` — audited priority change;
/// re-derives the deadlines from the opened time (CRM-R11).
#[debug_handler]
async fn ticket_priority(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<PriorityPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_token("priority", tokens::PRIORITIES, &payload.priority);
    problems.require_text("reason", &payload.reason);
    problems.finish()?;
    let mut txn = db::pool(&ctx).begin().await?;
    let ticket = rows::ticket_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    authorize_ticket(&caller, Action::Write, &ticket)?;
    // Waiting for the customer already counted stays counted (CRM-R55).
    let paused = sla::Paused {
        first_response_seconds: ticket.first_response_paused_seconds,
        resolution_seconds: ticket.resolution_paused_seconds,
    };
    let (deadlines, terms) = promise(&mut txn, &payload.priority, ticket.opened_at, paused).await?;
    let from = ticket.priority.clone();
    let row = sqlx::query_as!(
        tickets::Model,
        "UPDATE tickets SET priority = $2, first_response_due_at = $3, resolution_due_at = $4, sla_terms = $5 \
            WHERE id = $1 RETURNING created_at, updated_at, id, pid, contact_pid, account_pid, assignee_ref, team, title, \
            priority, channel, status, opened_at, first_response_due_at AS \"first_response_due_at: \
            DateTimeWithTimeZone\", resolution_due_at AS \"resolution_due_at: DateTimeWithTimeZone\", \
            first_responded_at AS \"first_responded_at: DateTimeWithTimeZone\", resolved_at AS \
            \"resolved_at: DateTimeWithTimeZone\", first_response_breached, resolution_breached, \
            deleted_at AS \"deleted_at: DateTimeWithTimeZone\", board_position, paused_at AS \"paused_at: \
            DateTimeWithTimeZone\", first_response_paused_seconds, resolution_paused_seconds, \
            wait_limit_exceeded_at AS \"wait_limit_exceeded_at: DateTimeWithTimeZone\"",
        ticket.id,
        payload.priority,
        deadlines.as_ref().map(|d| d.first_response_due_at),
        deadlines.as_ref().map(|d| d.resolution_due_at),
        terms,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "ticket",
        row.pid,
        "priority_changed",
        caller.actor(),
        Some(serde_json::json!({ "from": from, "to": payload.priority, "reason": payload.reason })),
    )
    .await?;
    streaming::emit_in(
        &mut txn,
        "ticket",
        "priority_changed",
        &row.pid.to_string(),
        NO_TITLE,
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(mask_ticket_if_needed(&caller, row))
}

/// `POST /api/sla/sweep` — persist breach facts and emit
/// `sla_breached` **once per breach** (idempotent: only rows whose
/// stored flag is still false flip and emit).
#[debug_handler]
async fn sla_sweep(State(ctx): State<AppContext>, caller: MaybeAuthUser) -> Result<Response> {
    let now: DateTimeWithTimeZone = crate::clock::now();
    let pool = db::pool(&ctx);
    let open = rows::tickets_with_status(pool, &["open", "pending", "resolved"]).await?;
    let mut breaches = 0_u64;
    for ticket in open {
        let clock = sla::clock_now(now, ticket.paused_at);
        let first = ticket
            .first_response_due_at
            .is_some_and(|due| sla::first_response_breached(clock, due, ticket.first_responded_at));
        let resolution = ticket
            .resolution_due_at
            .is_some_and(|due| sla::resolution_breached(clock, due, ticket.resolved_at));
        let new_first = first && !ticket.first_response_breached;
        let new_resolution = resolution && !ticket.resolution_breached;
        if !new_first && !new_resolution {
            continue;
        }
        let mut txn = pool.begin().await?;
        let Some(locked) = rows::ticket_for_update(&mut *txn, ticket.pid).await? else {
            continue;
        };
        let clock = sla::clock_now(now, locked.paused_at);
        let first = locked
            .first_response_due_at
            .is_some_and(|due| sla::first_response_breached(clock, due, locked.first_responded_at));
        let resolution = locked
            .resolution_due_at
            .is_some_and(|due| sla::resolution_breached(clock, due, locked.resolved_at));
        let new_first = first && !locked.first_response_breached;
        let new_resolution = resolution && !locked.resolution_breached;
        if !new_first && !new_resolution {
            continue;
        }
        sqlx::query!(
            "UPDATE tickets SET first_response_breached = first_response_breached OR $2, \
             resolution_breached = resolution_breached OR $3 WHERE id = $1 AND deleted_at IS NULL",
            locked.id,
            new_first,
            new_resolution,
        )
        .execute(&mut *txn)
        .await?;
        streaming::emit_in(
            &mut txn,
            "ticket",
            "sla_breached",
            &ticket.pid.to_string(),
            "",
            caller.actor(),
            Some(serde_json::json!({
                "first_response": new_first, "resolution": new_resolution,
            })),
        )
        .await?;
        txn.commit().await?;
        breaches = breaches
            .tally(u64::from(new_first))
            .tally(u64::from(new_resolution));
        Metrics::global().sla_breached_total.inc();
    }
    let waited = sweep_waiting(&ctx, &caller, now).await?;
    let auto_closed = sweep_closing(&ctx, &caller, now).await?;
    format::json(SlaSweep {
        new_breaches: breaches,
        new_wait_limits_exceeded: waited.exceeded,
        new_wait_limit_resolved: waited.resolved,
        new_wait_limit_escalated: waited.escalated,
        new_auto_closed: auto_closed,
    })
}

/// `POST /api/articles` — draft an article.
#[debug_handler]
async fn create_article(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<ArticlePayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_text("title", &payload.title);
    problems.require_text("body", &payload.body);
    problems.cap_opt("keywords", payload.keywords.as_deref());
    problems.finish()?;
    let pid = Uuid::new_v4();
    let mut txn = db::pool(&ctx).begin().await?;
    sqlx::query!(
        "INSERT INTO articles (pid, title, body, keywords, status, version) \
         VALUES ($1, $2, $3, $4, 'draft', 1)",
        pid,
        payload.title,
        payload.body,
        payload.keywords,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(&mut txn, "article", pid, "created", caller.actor(), None).await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// `PUT /api/articles/{pid}` — edit; a **published** edit bumps the
/// version (CRM-R12).
#[debug_handler]
async fn update_article(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<ArticlePayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_text("title", &payload.title);
    problems.require_text("body", &payload.body);
    problems.finish()?;
    let mut txn = db::pool(&ctx).begin().await?;
    let article = rows::article_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    if article.status == "archived" {
        return Err(unprocessable("archived articles are read-only"));
    }
    let version = if article.status == "published" {
        // The published text this edit replaces is kept, read-only (CRM-T313).
        sqlx::query!(
            "INSERT INTO article_versions (article_pid, version, title, body, keywords, replaced_by) \
             VALUES ($1, $2, $3, $4, $5, $6)",
            article.pid,
            article.version,
            article.title,
            article.body,
            article.keywords,
            caller.actor(),
        )
        .execute(&mut *txn)
        .await?;
        article.version.tally(1_i32)
    } else {
        article.version
    };
    let row = sqlx::query_as!(
        crate::models::_entities::articles::Model,
        "UPDATE articles SET title = $2, body = $3, keywords = $4, version = $5 WHERE id = $1 \
            RETURNING created_at, updated_at, id, pid, title, body, keywords, status, version, \
            deleted_at AS \"deleted_at: DateTimeWithTimeZone\"",
        article.id,
        payload.title,
        payload.body,
        payload.keywords,
        version,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "article",
        row.pid,
        "updated",
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(row)
}

/// `POST /api/articles/{pid}/status`: the status to move to, and why (CRM-T314).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArticleStatusPayload {
    to: String,
    /// Why: required to archive, kept in the audit snapshot; optional for any other move.
    #[serde(default)]
    reason: Option<String>,
}

/// `POST /api/articles/{pid}/status` — publish / archive. An archive takes a reason; the audit
/// snapshot holds the status before and after and the reason (CRM-T314).
#[debug_handler]
async fn article_status(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<ArticleStatusPayload>,
) -> Result<Response> {
    let reason = payload.reason.as_deref().map(str::trim);
    let mut problems = Problems::new();
    problems.require_token("to", tokens::ARTICLE_STATUSES, &payload.to);
    if payload.to == "archived" {
        match reason {
            Some(text) => problems.require_text("reason", text),
            None => problems.push_field("reason", "reason is required"),
        }
    }
    problems.cap_opt("reason", reason);
    problems.finish()?;
    let mut txn = db::pool(&ctx).begin().await?;
    let article = rows::article_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    lifecycle::check("article", lifecycle::ARTICLE, &article.status, &payload.to)
        .map_err(|e| unprocessable(&e.to_string()))?;
    let row = sqlx::query_as!(
        crate::models::_entities::articles::Model,
        "UPDATE articles SET status = $2 WHERE id = $1 RETURNING created_at, updated_at, id, pid, title, body, keywords, status, version, \
            deleted_at AS \"deleted_at: DateTimeWithTimeZone\"",
        article.id,
        payload.to,
    )
    .fetch_one(&mut *txn)
    .await?;
    let kind = if payload.to == "published" {
        "article_published"
    } else {
        "updated"
    };
    Audit::record_on(
        &mut txn,
        "article",
        row.pid,
        kind,
        caller.actor(),
        Some(serde_json::json!({ "from": article.status, "to": row.status, "reason": reason })),
    )
    .await?;
    streaming::emit_in(
        &mut txn,
        "article",
        kind,
        &row.pid.to_string(),
        &row.title,
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(row)
}

/// One earlier published version of an article (CRM-T313).
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct ArticleVersion {
    version: i32,
    title: String,
    body: String,
    keywords: Option<String>,
    /// When a published edit replaced this text, and who made the edit.
    #[schemars(with = "crate::time::Timestamp")]
    replaced_at: crate::time::Timestamp,
    replaced_by: Option<String>,
}

/// `GET /api/articles/{pid}/versions` — the published versions later edits replaced, oldest first
/// (CRM-T313). Read-only: nothing changes or removes one while its article is there. A draft's edits
/// are not versions; the current text is the article itself.
#[debug_handler]
async fn article_versions(
    State(ctx): State<AppContext>,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    rows::article(pool, pid).await?.ok_or(Error::NotFound)?;
    let versions = sqlx::query_as!(
        ArticleVersion,
        "SELECT version, title, body, keywords, replaced_at, replaced_by FROM article_versions \
         WHERE article_pid = $1 ORDER BY version",
        pid,
    )
    .fetch_all(pool)
    .await?;
    format::json(versions)
}

/// `GET /api/articles?q=` — keyword search (ILIKE-style contains over
/// title/keywords; published first).
#[derive(Debug, Deserialize)]
struct ArticleSearchParams {
    #[serde(default)]
    q: Option<String>,
}

#[debug_handler]
async fn list_articles(
    State(ctx): State<AppContext>,
    Query(params): Query<ArticleSearchParams>,
    uri: axum::http::Uri,
) -> Result<Response> {
    let page = Page::new(&uri, 500)?;
    let (limit, offset) = page.bounds();
    // Search in SQL, before the page is cut: filtering after the cut would
    // hide matches that sit beyond the first page.
    let pattern = params
        .q
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(|q| {
            format!(
                "%{}%",
                axa::cursor_pagination::escape_like(&q.to_lowercase())
            )
        });
    let rows = rows::articles_page(db::pool(&ctx), pattern.as_deref(), limit, offset).await?;
    let (rows, more) = page.split(rows);
    page.respond(rows, more)
}

/// An article that may answer a ticket.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct SuggestedArticle {
    #[schemars(with = "uuid::Uuid")]
    article_pid: String,
    title: String,
    /// Words of the ticket's title the article shares; headline words count 2, text words 1.
    score: u32,
    matched: Vec<String>,
}

/// `GET /api/tickets/{pid}/suggested-articles` — the published articles that share words with the
/// ticket's title, best first, at most 5 (CRM-R66).
#[debug_handler]
async fn suggested_articles(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let ticket = find_ticket(pool, pid).await?;
    let obligations = authorize_ticket(&caller, Action::Read, &ticket)?;
    if obligations.iter().any(|o| o == "mask") {
        // A masked ticket's title is hidden; matching articles against it would leak its words.
        return format::json(Vec::<SuggestedArticle>::new());
    }
    let published = rows::published_articles_by_id(pool).await?;
    let texts: Vec<_> = published
        .iter()
        .map(|a| (a.title.clone(), a.keywords.clone(), a.body.clone()))
        .collect();
    format::json(
        crate::rules::suggest::suggest(&ticket.title, &texts)
            .into_iter()
            .filter_map(|m| {
                let article = published.get(m.index)?;
                Some(SuggestedArticle {
                    article_pid: article.pid.to_string(),
                    title: article.title.clone(),
                    score: m.score,
                    matched: m.matched,
                })
            })
            .collect::<Vec<_>>(),
    )
}

/// The public route for a customer's reply by e-mail (outside `/api`; see `auth::is_public_path`).
pub fn public_routes() -> Routes {
    Routes::new().add("/webhooks/inbound-email", post(inbound_email))
}

fn valid_theme_key(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_lowercase()
        && key.len() <= 64
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
}

fn validate_theme_action(raw: Option<String>, problems: &mut Problems) -> Option<String> {
    let trimmed = raw?.trim().to_string();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() > 500 {
        problems.push_field("action", "action exceeds 500 characters");
    }
    if trimmed.chars().any(char::is_control) {
        problems.push_field("action", "action contains a control character");
    }
    problems.not_masked("action", &trimmed);
    Some(trimmed)
}

/// `GET /api/ticket-themes` — list all deployment-defined ticket themes (CRM-T319).
#[debug_handler]
async fn list_ticket_themes(State(ctx): State<AppContext>) -> Result<Response> {
    let rows = sqlx::query!("SELECT key, label, active FROM ticket_themes ORDER BY key")
        .fetch_all(db::pool(&ctx))
        .await?
        .into_iter()
        .map(|row| TicketTheme {
            key: row.key,
            label: row.label,
            active: row.active,
        })
        .collect::<Vec<_>>();
    format::json(rows)
}

/// `PUT /api/ticket-themes` — create, rename, or retire a deployment ticket theme (CRM-T319).
#[debug_handler]
async fn upsert_ticket_theme(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<TicketThemePayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    if !valid_theme_key(&payload.key) {
        problems.push_field(
            "key",
            "key must be 1 to 64 lowercase ASCII letters, digits, _ or -, starting with a letter",
        );
    }
    let label = payload.label.trim().to_string();
    if label.is_empty() {
        problems.push_field("label", "label cannot be blank");
    } else if label.chars().count() > 120 {
        problems.push_field("label", "label exceeds 120 characters");
    } else if label.chars().any(char::is_control) {
        problems.push_field("label", "label contains a control character");
    }
    problems.finish()?;
    let now = crate::clock::now();
    let actor = caller.actor().map(ToString::to_string);
    let mut txn = db::pool(&ctx).begin().await?;
    sqlx::query!(
        "INSERT INTO ticket_themes (key, label, active, updated_at, set_by) \
         VALUES ($1, $2, $3, $4, $5) \
         ON CONFLICT (key) DO UPDATE SET \
           label = EXCLUDED.label, \
           active = EXCLUDED.active, \
           updated_at = EXCLUDED.updated_at, \
           set_by = EXCLUDED.set_by",
        payload.key,
        label,
        payload.active,
        now,
        actor,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "ticket_theme",
        Uuid::nil(),
        "set",
        caller.actor(),
        Some(serde_json::json!({ "key": payload.key, "active": payload.active })),
    )
    .await?;
    txn.commit().await?;
    format::json(TicketTheme {
        key: payload.key,
        label,
        active: payload.active,
    })
}

async fn clear_ticket_theme(
    txn: &mut PgConnection,
    ticket_pid: Uuid,
    actor: Option<&str>,
) -> Result<()> {
    sqlx::query!(
        "DELETE FROM ticket_theme_assignments WHERE ticket_pid = $1",
        ticket_pid,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(txn, "ticket", ticket_pid, "theme_cleared", actor, None).await?;
    Ok(())
}

/// `PUT /api/tickets/{pid}/theme` — assign or clear a human-chosen theme, optional action, and
/// closed-on date on a ticket (CRM-T319, CRM-D13: never inferred).
#[debug_handler]
async fn set_ticket_theme(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<TicketThemeAssignPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    let action = validate_theme_action(payload.action, &mut problems);
    if payload.theme_key.is_none() && (action.is_some() || payload.closed_on.is_some()) {
        problems.push_field(
            "theme_key",
            "theme_key is required when action or closed_on is set",
        );
    }
    problems.finish()?;
    let mut txn = db::pool(&ctx).begin().await?;
    let ticket = rows::ticket_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    authorize_ticket(&caller, Action::Write, &ticket)?;
    let Some(theme_key) = payload.theme_key else {
        clear_ticket_theme(&mut txn, ticket.pid, caller.actor()).await?;
        txn.commit().await?;
        return format::json(TicketThemeResponse { theme: None });
    };
    let Some(theme) = sqlx::query!(
        "SELECT key, label, active FROM ticket_themes WHERE key = $1",
        theme_key,
    )
    .fetch_optional(&mut *txn)
    .await?
    else {
        return Err(crate::controllers::invalid_field(
            "theme_key",
            "theme_key must be a defined ticket theme",
        ));
    };
    if !theme.active {
        let already = sqlx::query_scalar!(
            "SELECT EXISTS (SELECT 1 FROM ticket_theme_assignments \
             WHERE ticket_pid = $1 AND theme_key = $2) AS \"found!\"",
            ticket.pid,
            theme.key,
        )
        .fetch_one(&mut *txn)
        .await?;
        if !already {
            return Err(crate::controllers::invalid_field(
                "theme_key",
                "cannot assign a retired ticket theme",
            ));
        }
    }
    let now = crate::clock::now();
    let actor = caller.actor().map(ToString::to_string);
    let stored_action = action
        .as_deref()
        .map(crate::crypto::seal)
        .transpose()
        .map_err(|e| Error::string(&e.to_string()))?;
    sqlx::query!(
        "INSERT INTO ticket_theme_assignments \
         (ticket_pid, theme_key, action, closed_on, updated_at, set_by) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (ticket_pid) DO UPDATE SET \
           theme_key = EXCLUDED.theme_key, \
           action = EXCLUDED.action, \
           closed_on = EXCLUDED.closed_on, \
           updated_at = EXCLUDED.updated_at, \
           set_by = EXCLUDED.set_by",
        ticket.pid,
        theme.key,
        stored_action,
        payload.closed_on,
        now,
        actor,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "ticket",
        ticket.pid,
        "theme_updated",
        caller.actor(),
        Some(serde_json::json!({
            "theme_key": theme.key,
            "closed_on": payload.closed_on,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(TicketThemeResponse {
        theme: Some(TicketThemeAssignment {
            theme_key: theme.key,
            theme_label: theme.label,
            action,
            closed_on: payload.closed_on,
        }),
    })
}

/// The support routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/sla-policies", post(create_policy))
        .add("/sla-policies", get(list_policies))
        .add("/sla-policies/{pid}", put(update_policy))
        .add("/sla-policies/{pid}", delete(remove_policy))
        .add("/sla-policies/{pid}/calendar", put(set_policy_calendar))
        .add("/ticket-themes", get(list_ticket_themes))
        .add("/ticket-themes", put(upsert_ticket_theme))
        .add("/tickets", post(create_ticket))
        .add("/tickets", get(list_tickets))
        .add("/tickets/{pid}", get(get_ticket))
        .add("/tickets/{pid}/theme", put(set_ticket_theme))
        .add("/tickets/{pid}/suggested-articles", get(suggested_articles))
        .add("/tickets/{pid}/status", post(ticket_status))
        .add("/tickets/{pid}/customer-reply", post(ticket_customer_reply))
        .add("/tickets/{pid}/priority", put(ticket_priority))
        .add("/tickets/{pid}/assign", post(assign_ticket))
        .add("/sla/sweep", post(sla_sweep))
        .add("/articles", post(create_article))
        .add("/articles", get(list_articles))
        .add("/articles/{pid}", put(update_article))
        .add("/articles/{pid}/status", post(article_status))
        .add("/articles/{pid}/versions", get(article_versions))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_is_t_and_eight_hex_digits_of_the_pid() {
        let pid = Uuid::parse_str("0a1b2c3d-1111-2222-3333-444455556666").unwrap();
        assert_eq!(reference(pid), "T-0a1b2c3d");
    }

    #[test]
    fn a_reply_is_found_by_the_reference_in_its_subject_however_it_is_dressed() {
        for subject in [
            "Re: Your request [T-0a1b2c3d]",
            "RE: [t-0A1B2C3D] printer",
            "Fwd: Re: Re: [T-0a1b2c3d] and more",
            "[T-zzzzzzzz] [T-0a1b2c3d]",
        ] {
            assert_eq!(
                reference_in(subject).as_deref(),
                Some("0a1b2c3d"),
                "{subject}"
            );
        }
        for subject in [
            "no reference",
            "T-0a1b2c3d without brackets",
            "[T-0a1b2c]",
            "[T-0a1b2c3d4]",
            "[T-0a1b2c3g]",
            "[CRM-0a1b2c3d]",
            "",
        ] {
            assert_eq!(reference_in(subject), None, "{subject}");
        }
    }

    #[test]
    fn the_sender_is_the_address_not_the_display_name() {
        assert_eq!(
            address_in("Ada Lovelace <Ada@Example.test>").as_deref(),
            Some("ada@example.test")
        );
        assert_eq!(
            address_in("  ada@example.test ").as_deref(),
            Some("ada@example.test")
        );
        assert_eq!(
            address_in("\"Ada <x@y.z>\" <ada@example.test>").as_deref(),
            Some("ada@example.test")
        );
        assert_eq!(
            address_in("<ada@example.test>").as_deref(),
            Some("ada@example.test")
        );
    }

    /// A value whose brackets cannot be read is no mailbox, never the whole value (RCA-IN-2).
    #[test]
    fn a_from_value_with_unreadable_brackets_has_no_address() {
        for malformed in [
            "ada@example.test>",
            "<ada@example.test",
            "> ada@example.test <",
            "a<b",
        ] {
            assert_eq!(address_in(malformed), None, "{malformed}");
        }
    }
}
