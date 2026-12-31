//! Support insights: the SLA register and per-assignee workload, the tickets nothing has touched
//! for a while, and service level attainment over a period.

use super::{AppContext, HeaderMap, Response, Result, State, conditional, debug_handler, tickets};
use crate::arith::OrOverflow;
use crate::arith::Tally;
use crate::rules::sla;

// Each view carries `as_of: Option<..>`, left `None` here: [`conditional`] stamps it after the
// `ETag` is taken, and the schema says it is always there.

/// An open ticket past a due stamp.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "SlaBreach")]
pub(crate) struct Breach {
    pid: uuid::Uuid,
    title: String,
    priority: String,
    status: String,
    assignee_ref: Option<String>,
    /// The worst deadline missed: `first_response` or `resolution`.
    breached: &'static str,
    overdue_hours: i64,
}

/// One assignee's open load.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "SlaWorkload")]
pub(crate) struct Workload {
    assignee_ref: String,
    open: usize,
    breached: usize,
    at_risk_4h: usize,
}

/// `GET /api/insights/sla`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct SlaRegister {
    derivation: &'static str,
    breaches: Vec<Breach>,
    workload: Vec<Workload>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::time::Timestamp")]
    as_of: Option<crate::time::Timestamp>,
}

/// `GET /api/insights/sla` — the breach register (open/pending tickets
/// past a due stamp, most-overdue first) and the per-assignee
/// workload (open counts, due-within-4h at-risk counts — the window
/// is disclosed).
#[debug_handler]
pub(super) async fn sla_register(
    State(ctx): State<AppContext>,
    caller: crate::auth::MaybeAuthUser,
    headers: HeaderMap,
) -> Result<Response> {
    let now = crate::clock::now();
    let at_risk_horizon = now
        .checked_add(jiff::SignedDuration::from_hours(4))
        .or_overflow("at_risk_horizon")?;
    let open: Vec<tickets::Model> =
        crate::models::rows::open_tickets(crate::db::pool(&ctx)).await?;
    let mut breaches: Vec<(i64, Breach)> = Vec::new();
    let mut workload: std::collections::BTreeMap<String, (usize, usize, usize)> =
        std::collections::BTreeMap::new();
    for ticket in &open {
        // Record-level read decision per ticket (CRM-T321), as the ticket list makes it: a denied
        // ticket is in neither the register nor the workload counts, so a count does not reveal it
        // (owner's decision, 2026-11-26); a masked one keeps its row without the title.
        let Ok(obligations) = crate::auth::authorize_record(
            &caller,
            authentication_verifier::Action::Read,
            &crate::auth::ticket_resource_attrs(ticket),
        ) else {
            continue;
        };
        let key = ticket
            .assignee_ref
            .clone()
            .unwrap_or_else(|| "unassigned".to_string());
        let entry = workload.entry(key).or_default();
        entry.0 = entry.0.tally(1);
        let mut worst_overdue: Option<(&str, i64)> = None;
        let mut at_risk = false;
        // A ticket waiting for the customer has a stopped clock, so it is not running toward a
        // deadline (CRM-R55); one that was already late when paused stays late.
        let clock = sla::clock_now(now, ticket.paused_at);
        for (which, due, met_at) in [
            (
                "first_response",
                ticket.first_response_due_at,
                ticket.first_responded_at,
            ),
            ("resolution", ticket.resolution_due_at, ticket.resolved_at),
        ] {
            let Some(due) = due else { continue };
            // What was done is judged by when it was done, not by the time since (CRM-T427), as
            // `sla::first_response_breached` and the sweep judge it.
            let reached = met_at.unwrap_or(clock);
            if reached > due {
                let hours = reached.duration_since(due).as_hours();
                if worst_overdue.is_none_or(|(_, worst)| hours > worst) {
                    worst_overdue = Some((which, hours));
                }
            } else if met_at.is_none() && ticket.paused_at.is_none() && due <= at_risk_horizon {
                at_risk = true;
            }
        }
        if at_risk {
            entry.2 = entry.2.tally(1);
        }
        if let Some((which, hours)) = worst_overdue {
            entry.1 = entry.1.tally(1);
            let title = if obligations.iter().any(|o| o == "mask") {
                crate::auth::MASKED.to_string()
            } else {
                ticket.title.clone()
            };
            breaches.push((
                hours,
                Breach {
                    pid: ticket.pid,
                    title,
                    priority: ticket.priority.clone(),
                    status: ticket.status.clone(),
                    assignee_ref: ticket.assignee_ref.clone(),
                    breached: which,
                    overdue_hours: hours,
                },
            ));
        }
    }
    breaches.sort_by_key(|(hours, _)| std::cmp::Reverse(*hours));
    let workload_view: Vec<Workload> = workload
        .into_iter()
        .map(|(assignee_ref, (open, breached, at_risk_4h))| Workload {
            assignee_ref,
            open,
            breached,
            at_risk_4h,
        })
        .collect();
    Ok(conditional(
        &headers,
        serde_json::json!(SlaRegister {
            derivation: "breach = an open/pending ticket past a due stamp (worst deadline \
                         reported; a first response already given is judged by when it was \
                         given); at_risk = tickets with a deadline still to meet within the \
                         disclosed 4h window",
            breaches: breaches.into_iter().map(|(_, v)| v).collect(),
            workload: workload_view,
            as_of: None,
        }),
    ))
}

/// An open or pending ticket nothing has touched for a while (CRM-T317).
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "StuckTicket")]
pub(crate) struct Stuck {
    pid: uuid::Uuid,
    title: String,
    priority: String,
    status: String,
    assignee_ref: Option<String>,
    /// The latest of the ticket's own last change, its last activity and its last handover.
    #[schemars(with = "crate::time::Timestamp")]
    last_touched_at: crate::time::Timestamp,
    /// Whole days since then.
    idle_days: i64,
}

/// `GET /api/insights/stuck-tickets`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct StuckTickets {
    derivation: &'static str,
    days: i64,
    tickets: Vec<Stuck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::time::Timestamp")]
    as_of: Option<crate::time::Timestamp>,
}

/// `GET /api/insights/stuck-tickets?days=` — the open and pending tickets nothing has touched for
/// `days` (7 by default, 1 to 365) or more, the longest idle first (CRM-T317). A touch is a change
/// to the ticket, an activity on it, or a handover; the list names tickets, never ranks the people
/// who hold them. Each ticket takes its record-level read decision (CRM-T321): one the caller may not
/// read is left out, one read masked shows no title.
#[debug_handler]
pub(super) async fn stuck_tickets(
    axa::extract::Query(query): axa::extract::Query<super::DaysQuery>,
    State(ctx): State<AppContext>,
    caller: crate::auth::MaybeAuthUser,
    headers: HeaderMap,
) -> Result<Response> {
    let days = super::days_or(query.days, 7)?;
    let pool = crate::db::pool(&ctx);
    let now = crate::clock::now();
    let open = crate::models::rows::open_tickets(pool).await?;
    let touched: std::collections::HashMap<uuid::Uuid, crate::time::Timestamp> = sqlx::query!(
        "SELECT t.pid AS \"pid!\", GREATEST(t.updated_at, \
           (SELECT max(a.occurred_at) FROM activities a WHERE a.subject_kind = 'ticket' \
              AND a.subject_pid = t.pid AND a.deleted_at IS NULL), \
           (SELECT max(m.created_at) FROM ticket_movements m WHERE m.ticket_pid = t.pid)) \
           AS \"last!: crate::models::DateTimeWithTimeZone\" \
         FROM tickets t WHERE t.deleted_at IS NULL AND t.status IN ('open', 'pending')",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|row| (row.pid, row.last))
    .collect();
    let mut stuck: Vec<Stuck> = Vec::new();
    for ticket in &open {
        let Some(&last) = touched.get(&ticket.pid) else {
            continue; // changed status since the first read
        };
        let idle_days = crate::time::whole_days(now.duration_since(last));
        if idle_days < days {
            continue;
        }
        let Ok(obligations) = crate::auth::authorize_record(
            &caller,
            authentication_verifier::Action::Read,
            &crate::auth::ticket_resource_attrs(ticket),
        ) else {
            continue;
        };
        let title = if obligations.iter().any(|o| o == "mask") {
            crate::auth::MASKED.to_string()
        } else {
            ticket.title.clone()
        };
        stuck.push(Stuck {
            pid: ticket.pid,
            title,
            priority: ticket.priority.clone(),
            status: ticket.status.clone(),
            assignee_ref: ticket.assignee_ref.clone(),
            last_touched_at: last,
            idle_days,
        });
    }
    stuck.sort_by_key(|s| (s.last_touched_at, s.pid));
    Ok(conditional(
        &headers,
        serde_json::json!(StuckTickets {
            derivation: "stuck = an open or pending ticket whose latest change, activity or \
                         handover is at least `days` whole days old; longest idle first",
            days,
            tickets: stuck,
            as_of: None,
        }),
    ))
}

/// One measure's attainment over the window (CRM-T315).
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "SlaAttainmentMeasure")]
pub(crate) struct Measure {
    met: u64,
    missed: u64,
    /// Due in the window but neither done nor past due on the SLA clock (a waiting ticket's clock
    /// is stopped); counted apart, never as met or missed.
    undecided: u64,
    /// `met / (met + missed)`; no value when nothing was decided.
    attained: crate::rules::analytics::Ratio,
}

/// One deadline counted in the window.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "SlaAttainmentDeadline")]
pub(crate) struct Deadline {
    pid: uuid::Uuid,
    title: String,
    priority: String,
    status: String,
    /// `first_response` or `resolution`.
    measure: &'static str,
    #[schemars(with = "crate::time::Timestamp")]
    due_at: crate::time::Timestamp,
    /// `met`, `missed` or `undecided`.
    outcome: &'static str,
}

/// The window the attainment covers.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "SlaAttainmentWindow")]
pub(crate) struct Window {
    #[schemars(with = "crate::time::Timestamp")]
    from: crate::time::Timestamp,
    #[schemars(with = "crate::time::Timestamp")]
    to: crate::time::Timestamp,
}

/// `GET /api/insights/sla-attainment`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct SlaAttainment {
    derivation: &'static str,
    window: Window,
    first_response: Measure,
    resolution: Measure,
    /// Every deadline counted, earliest due first.
    deadlines: Vec<Deadline>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::time::Timestamp")]
    as_of: Option<crate::time::Timestamp>,
}

/// Running counts for one measure.
#[derive(Default)]
struct Counts {
    met: u64,
    missed: u64,
    undecided: u64,
}

impl Counts {
    fn add(&mut self, outcome: crate::rules::sla::Outcome) {
        use crate::rules::sla::Outcome;
        let slot = match outcome {
            Outcome::Met => &mut self.met,
            Outcome::Missed => &mut self.missed,
            Outcome::Undecided => &mut self.undecided,
        };
        *slot = slot.tally(1);
    }

    fn measure(self) -> Result<Measure> {
        let met = i64::try_from(self.met).ok().or_overflow("met")?;
        let decided = self
            .met
            .checked_add(self.missed)
            .and_then(|n| i64::try_from(n).ok())
            .or_overflow("decided")?;
        Ok(Measure {
            met: self.met,
            missed: self.missed,
            undecided: self.undecided,
            attained: crate::rules::analytics::ratio(met, decided),
        })
    }
}

/// `GET /api/insights/sla-attainment?from=&to=` — for the first-response and resolution deadlines
/// that fall in the window (the trailing 30 days by default), how many were met, missed or are not
/// yet decided, the share met of those decided, and the deadlines behind the figures (CRM-T315).
/// Deleted tickets are left out; each ticket takes its record-level read decision (CRM-T321): one
/// the caller may not read is not counted, one read masked shows no title.
#[debug_handler]
pub(super) async fn sla_attainment(
    axa::extract::Query(query): axa::extract::Query<super::WindowQuery>,
    State(ctx): State<AppContext>,
    caller: crate::auth::MaybeAuthUser,
    headers: HeaderMap,
) -> Result<Response> {
    let now = crate::clock::now();
    // A date bound is the caller's day (CRM-R117).
    let zone =
        crate::controllers::organization::caller_zone(crate::db::pool(&ctx), &headers).await?;
    let to = super::window_bound(query.to.as_deref(), "to", true, &zone)?.unwrap_or(now);
    let from = match super::window_bound(query.from.as_deref(), "from", false, &zone)? {
        Some(from) => from,
        None => to.checked_sub_days(30).or_overflow("from")?,
    };
    if from > to {
        return Err(super::super::unprocessable("from must not be after to"));
    }
    let rows = sqlx::query!(
        "SELECT pid, title, priority, status, channel, assignee_ref, team, paused_at, \
           first_response_due_at, first_responded_at, resolution_due_at, resolved_at \
         FROM tickets WHERE deleted_at IS NULL AND \
           (first_response_due_at BETWEEN $1 AND $2 OR resolution_due_at BETWEEN $1 AND $2)",
        from,
        to,
    )
    .fetch_all(crate::db::pool(&ctx))
    .await?;
    let in_window = |at: &crate::time::Timestamp| *at >= from && *at <= to;
    let (mut first, mut resolution) = (Counts::default(), Counts::default());
    let mut deadlines = Vec::new();
    for row in rows {
        let Ok(obligations) = crate::auth::authorize_record(
            &caller,
            authentication_verifier::Action::Read,
            &crate::auth::ticket_attrs_of(
                row.assignee_ref.as_deref(),
                &row.status,
                &row.priority,
                &row.channel,
                row.team.as_deref(),
            ),
        ) else {
            continue;
        };
        let title = if obligations.iter().any(|o| o == "mask") {
            crate::auth::MASKED.to_string()
        } else {
            row.title.clone()
        };
        let clock = crate::rules::sla::clock_now(now, row.paused_at);
        for (measure, counts, due, done) in [
            (
                "first_response",
                &mut first,
                row.first_response_due_at,
                row.first_responded_at,
            ),
            (
                "resolution",
                &mut resolution,
                row.resolution_due_at,
                row.resolved_at,
            ),
        ] {
            let Some(due) = due.filter(in_window) else {
                continue;
            };
            let outcome = crate::rules::sla::outcome(clock, due, done);
            counts.add(outcome);
            deadlines.push(Deadline {
                pid: row.pid,
                title: title.clone(),
                priority: row.priority.clone(),
                status: row.status.clone(),
                measure,
                due_at: due,
                outcome: match outcome {
                    crate::rules::sla::Outcome::Met => "met",
                    crate::rules::sla::Outcome::Missed => "missed",
                    crate::rules::sla::Outcome::Undecided => "undecided",
                },
            });
        }
    }
    deadlines.sort_by_key(|d| (d.due_at, d.pid, d.measure));
    Ok(conditional(
        &headers,
        serde_json::json!(SlaAttainment {
            derivation: "a deadline counts when it falls in the window; met = done on or before \
                         it, missed = done after it or past it undone on the SLA clock (stopped \
                         while a ticket waits), undecided = neither yet; attained = met / (met + \
                         missed)",
            window: Window { from, to },
            first_response: first.measure()?,
            resolution: resolution.measure()?,
            deadlines,
            as_of: None,
        }),
    ))
}

/// One theme row in `GET /api/insights/ticket-themes` (CRM-T319).
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct TicketThemeCount {
    key: String,
    label: String,
    count: usize,
    open: usize,
    closed_with_action: usize,
}

/// `GET /api/insights/ticket-themes?from=&to=` (CRM-T319).
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct TicketThemeRecurrence {
    derivation: &'static str,
    window: Window,
    time_zone: String,
    /// The tickets counted, or `null` while any group is left out (CRM-R78).
    total: Option<usize>,
    min_cell_size: i64,
    suppressed: usize,
    /// Unthemed tickets in the window, or `null` when suppressed by `min_cell_size` (CRM-R78).
    no_theme: Option<usize>,
    themes: Vec<TicketThemeCount>,
    as_of: Option<crate::time::Timestamp>,
}

/// How `ticket-theme-recurrence` counts.
const THEME_RECURRENCE_DERIVATION: &str = "visible tickets opened in the window, grouped by \
    human-chosen deployment theme; unthemed tickets are counted in no_theme; any non-empty group \
    below min_cell_size is omitted and counted in suppressed, and then no total is given (CRM-R78)";

/// `GET /api/insights/ticket-themes?from=&to=` — recurrence of human-chosen deployment themes
/// among visible tickets opened in the window (default trailing 30 days), with `no_theme` counted
/// explicitly and small-group suppression (`min_cell_size`, CRM-R78) applied (CRM-T319).
#[debug_handler]
pub(super) async fn ticket_theme_recurrence(
    axa::extract::Query(query): axa::extract::Query<super::WindowQuery>,
    State(ctx): State<AppContext>,
    caller: crate::auth::MaybeAuthUser,
    headers: HeaderMap,
) -> Result<Response> {
    let now = crate::clock::now();
    let pool = crate::db::pool(&ctx);
    let zone = crate::controllers::organization::caller_zone(pool, &headers).await?;
    let to = super::window_bound(query.to.as_deref(), "to", true, &zone)?.unwrap_or(now);
    let from = match super::window_bound(query.from.as_deref(), "from", false, &zone)? {
        Some(from) => from,
        None => to.checked_sub_days(30).or_overflow("from")?,
    };
    if from > to {
        return Err(super::super::unprocessable("from must not be after to"));
    }
    let rows = sqlx::query!(
        "SELECT t.assignee_ref, t.status, t.priority, t.channel, t.team, \
           a.theme_key, th.label AS theme_label, a.action, a.closed_on \
         FROM tickets t \
         LEFT JOIN ticket_theme_assignments a ON a.ticket_pid = t.pid \
         LEFT JOIN ticket_themes th ON th.key = a.theme_key \
         WHERE t.deleted_at IS NULL AND t.opened_at BETWEEN $1 AND $2",
        from,
        to,
    )
    .fetch_all(pool)
    .await?;
    let mut total = 0_usize;
    let mut no_theme_count = 0_usize;
    let mut by_theme: std::collections::BTreeMap<String, TicketThemeCount> =
        std::collections::BTreeMap::new();
    for row in rows {
        if crate::auth::authorize_record(
            &caller,
            authentication_verifier::Action::Read,
            &crate::auth::ticket_attrs_of(
                row.assignee_ref.as_deref(),
                &row.status,
                &row.priority,
                &row.channel,
                row.team.as_deref(),
            ),
        )
        .is_err()
        {
            continue;
        }
        total = total.tally(1);
        let Some(key) = row.theme_key else {
            no_theme_count = no_theme_count.tally(1);
            continue;
        };
        let label = row.theme_label.unwrap_or_else(|| key.clone());
        let entry = by_theme.entry(key.clone()).or_insert(TicketThemeCount {
            key,
            label,
            count: 0,
            open: 0,
            closed_with_action: 0,
        });
        entry.count = entry.count.tally(1);
        if matches!(row.status.as_str(), "open" | "pending") {
            entry.open = entry.open.tally(1);
        }
        if row.closed_on.is_some() && row.action.is_some() {
            entry.closed_with_action = entry.closed_with_action.tally(1);
        }
    }
    let min_cell_size = crate::settings::current().min_cell_size;
    let threshold = usize::try_from(min_cell_size.max(0)).unwrap_or(usize::MAX);
    let mut suppressed = 0_usize;
    let mut themes = Vec::new();
    for item in by_theme.into_values() {
        if threshold > 0 && item.count < threshold {
            suppressed = suppressed.tally(1);
        } else {
            themes.push(item);
        }
    }
    themes.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.key.cmp(&b.key)));
    let no_theme = if threshold > 0 && no_theme_count > 0 && no_theme_count < threshold {
        suppressed = suppressed.tally(1);
        None
    } else {
        Some(no_theme_count)
    };
    Ok(conditional(
        &headers,
        serde_json::json!(TicketThemeRecurrence {
            derivation: THEME_RECURRENCE_DERIVATION,
            window: Window { from, to },
            time_zone: crate::rules::periods::zone_name(&zone).to_owned(),
            total: (suppressed == 0).then_some(total),
            min_cell_size,
            suppressed,
            no_theme,
            themes,
            as_of: None,
        }),
    ))
}

/// Query parameters for `GET /api/insights/leadership-outcomes` (CRM-T320).
#[derive(Debug, serde::Deserialize)]
pub(super) struct LeadershipOutcomesQuery {
    from: Option<String>,
    to: Option<String>,
    stuck_days: Option<u32>,
    limit: Option<u32>,
}

/// A reopened ticket listed in `GET /api/insights/leadership-outcomes` (CRM-T320).
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct LeadershipReopened {
    pid: uuid::Uuid,
    title: String,
    priority: String,
    status: String,
    reopen_count: i64,
    #[schemars(with = "crate::time::Timestamp")]
    last_reopened_at: crate::time::Timestamp,
}

/// An oldest open/pending ticket listed in `GET /api/insights/leadership-outcomes` (CRM-T320).
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct LeadershipOldestOpen {
    pid: uuid::Uuid,
    title: String,
    priority: String,
    status: String,
    #[schemars(with = "crate::time::Timestamp")]
    opened_at: crate::time::Timestamp,
    age_days: i64,
}

/// Returning themes (count >= 2) in the window, under CRM-R78 small-group suppression (CRM-T320).
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct LeadershipThemesReturned {
    min_cell_size: i64,
    suppressed: usize,
    no_theme: Option<usize>,
    themes: Vec<TicketThemeCount>,
}

/// `GET /api/insights/leadership-outcomes` (CRM-T320, idea 6).
///
/// No combined health figure: each outcome carries its own count and the visible list behind it.
/// `resolved_and_not_told` (CRM-T318) and `commitments_moved` (CRM-T322) await owner decisions and
/// are not fabricated here.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct LeadershipOutcomes {
    derivation: &'static str,
    window: Window,
    time_zone: String,
    stuck_days: i64,
    limit: usize,
    breached_count: usize,
    breached: Vec<Breach>,
    reopened_count: usize,
    reopened: Vec<LeadershipReopened>,
    stuck_count: usize,
    stuck: Vec<Stuck>,
    oldest_open_count: usize,
    oldest_open: Vec<LeadershipOldestOpen>,
    themes_returned: LeadershipThemesReturned,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::time::Timestamp")]
    as_of: Option<crate::time::Timestamp>,
}

/// Worst SLA breach `(measure, overdue_hours)` for an open/pending ticket at `now`, if any.
fn ticket_worst_overdue(
    ticket: &tickets::Model,
    now: crate::time::Timestamp,
) -> Option<(&'static str, i64)> {
    let clock = sla::clock_now(now, ticket.paused_at);
    let mut worst: Option<(&'static str, i64)> = None;
    for (which, due, met_at) in [
        (
            "first_response",
            ticket.first_response_due_at,
            ticket.first_responded_at,
        ),
        ("resolution", ticket.resolution_due_at, ticket.resolved_at),
    ] {
        let Some(due) = due else { continue };
        let reached = met_at.unwrap_or(clock);
        if reached > due {
            let hours = reached.duration_since(due).as_hours();
            if worst.is_none_or(|(_, prev)| hours > prev) {
                worst = Some((which, hours));
            }
        }
    }
    worst
}

/// Partition open/pending visible tickets into breached, stuck, and oldest-open buckets (CRM-T320).
async fn leadership_open_outcomes(
    pool: &sqlx::PgPool,
    caller: &crate::auth::MaybeAuthUser,
    now: crate::time::Timestamp,
    stuck_days: i64,
    limit: usize,
) -> Result<(
    usize,
    Vec<Breach>,
    usize,
    Vec<Stuck>,
    usize,
    Vec<LeadershipOldestOpen>,
)> {
    let open = crate::models::rows::open_tickets(pool).await?;
    let touched: std::collections::HashMap<uuid::Uuid, crate::time::Timestamp> = sqlx::query!(
        "SELECT t.pid AS \"pid!\", GREATEST(t.updated_at, \
           (SELECT max(a.occurred_at) FROM activities a WHERE a.subject_kind = 'ticket' \
              AND a.subject_pid = t.pid AND a.deleted_at IS NULL), \
           (SELECT max(m.created_at) FROM ticket_movements m WHERE m.ticket_pid = t.pid)) \
           AS \"last!: crate::models::DateTimeWithTimeZone\" \
         FROM tickets t WHERE t.deleted_at IS NULL AND t.status IN ('open', 'pending')",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|row| (row.pid, row.last))
    .collect();

    let mut breached_all: Vec<(i64, Breach)> = Vec::new();
    let mut stuck_all: Vec<Stuck> = Vec::new();
    let mut oldest_all: Vec<LeadershipOldestOpen> = Vec::new();

    for ticket in &open {
        let Ok(obligations) = crate::auth::authorize_record(
            caller,
            authentication_verifier::Action::Read,
            &crate::auth::ticket_resource_attrs(ticket),
        ) else {
            continue;
        };
        let title = if obligations.iter().any(|o| o == "mask") {
            crate::auth::MASKED.to_string()
        } else {
            ticket.title.clone()
        };

        if let Some((which, hours)) = ticket_worst_overdue(ticket, now) {
            breached_all.push((
                hours,
                Breach {
                    pid: ticket.pid,
                    title: title.clone(),
                    priority: ticket.priority.clone(),
                    status: ticket.status.clone(),
                    assignee_ref: ticket.assignee_ref.clone(),
                    breached: which,
                    overdue_hours: hours,
                },
            ));
        }

        if let Some(&last) = touched.get(&ticket.pid) {
            let idle_days = crate::time::whole_days(now.duration_since(last));
            if idle_days >= stuck_days {
                stuck_all.push(Stuck {
                    pid: ticket.pid,
                    title: title.clone(),
                    priority: ticket.priority.clone(),
                    status: ticket.status.clone(),
                    assignee_ref: ticket.assignee_ref.clone(),
                    last_touched_at: last,
                    idle_days,
                });
            }
        }

        oldest_all.push(LeadershipOldestOpen {
            pid: ticket.pid,
            title,
            priority: ticket.priority.clone(),
            status: ticket.status.clone(),
            opened_at: ticket.opened_at,
            age_days: crate::time::whole_days(now.duration_since(ticket.opened_at)),
        });
    }

    breached_all.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.pid.cmp(&b.1.pid)));
    let breached_count = breached_all.len();
    let breached: Vec<Breach> = breached_all
        .into_iter()
        .take(limit)
        .map(|(_, b)| b)
        .collect();

    stuck_all.sort_by_key(|s| (s.last_touched_at, s.pid));
    let stuck_count = stuck_all.len();
    stuck_all.truncate(limit);

    oldest_all.sort_by_key(|o| (o.opened_at, o.pid));
    let oldest_open_count = oldest_all.len();
    oldest_all.truncate(limit);

    Ok((
        breached_count,
        breached,
        stuck_count,
        stuck_all,
        oldest_open_count,
        oldest_all,
    ))
}

/// Visible tickets reopened in `[from, to]` (CRM-T320).
async fn leadership_reopened(
    pool: &sqlx::PgPool,
    caller: &crate::auth::MaybeAuthUser,
    from: crate::time::Timestamp,
    to: crate::time::Timestamp,
    limit: usize,
) -> Result<(usize, Vec<LeadershipReopened>)> {
    let reopened_rows = sqlx::query!(
        "SELECT t.pid, t.title, t.priority, t.status, t.channel, t.assignee_ref, t.team, \
           COUNT(r.id) AS \"reopen_count!\", \
           MAX(r.reopened_at) AS \"last_reopened_at!: crate::models::DateTimeWithTimeZone\" \
         FROM ticket_reopenings r \
         JOIN tickets t ON t.pid = r.ticket_pid \
         WHERE t.deleted_at IS NULL AND r.reopened_at BETWEEN $1 AND $2 \
         GROUP BY t.pid, t.title, t.priority, t.status, t.channel, t.assignee_ref, t.team",
        from,
        to,
    )
    .fetch_all(pool)
    .await?;
    let mut reopened_all: Vec<LeadershipReopened> = Vec::new();
    for row in reopened_rows {
        let Ok(obligations) = crate::auth::authorize_record(
            caller,
            authentication_verifier::Action::Read,
            &crate::auth::ticket_attrs_of(
                row.assignee_ref.as_deref(),
                &row.status,
                &row.priority,
                &row.channel,
                row.team.as_deref(),
            ),
        ) else {
            continue;
        };
        let title = if obligations.iter().any(|o| o == "mask") {
            crate::auth::MASKED.to_string()
        } else {
            row.title
        };
        reopened_all.push(LeadershipReopened {
            pid: row.pid,
            title,
            priority: row.priority,
            status: row.status,
            reopen_count: row.reopen_count,
            last_reopened_at: row.last_reopened_at,
        });
    }
    reopened_all.sort_by(|a, b| {
        b.reopen_count
            .cmp(&a.reopen_count)
            .then_with(|| b.last_reopened_at.cmp(&a.last_reopened_at))
            .then_with(|| a.pid.cmp(&b.pid))
    });
    let reopened_count = reopened_all.len();
    reopened_all.truncate(limit);
    Ok((reopened_count, reopened_all))
}

/// Returning themes (count >= 2 in `[from, to]`) under CRM-R78 small-group suppression (CRM-T320).
async fn leadership_returning_themes(
    pool: &sqlx::PgPool,
    caller: &crate::auth::MaybeAuthUser,
    from: crate::time::Timestamp,
    to: crate::time::Timestamp,
) -> Result<LeadershipThemesReturned> {
    let theme_rows = sqlx::query!(
        "SELECT t.assignee_ref, t.status, t.priority, t.channel, t.team, \
           a.theme_key, th.label AS theme_label, a.action, a.closed_on \
         FROM tickets t \
         LEFT JOIN ticket_theme_assignments a ON a.ticket_pid = t.pid \
         LEFT JOIN ticket_themes th ON th.key = a.theme_key \
         WHERE t.deleted_at IS NULL AND t.opened_at BETWEEN $1 AND $2",
        from,
        to,
    )
    .fetch_all(pool)
    .await?;
    let mut no_theme_count = 0_usize;
    let mut by_theme: std::collections::BTreeMap<String, TicketThemeCount> =
        std::collections::BTreeMap::new();
    for row in theme_rows {
        if crate::auth::authorize_record(
            caller,
            authentication_verifier::Action::Read,
            &crate::auth::ticket_attrs_of(
                row.assignee_ref.as_deref(),
                &row.status,
                &row.priority,
                &row.channel,
                row.team.as_deref(),
            ),
        )
        .is_err()
        {
            continue;
        }
        let Some(key) = row.theme_key else {
            no_theme_count = no_theme_count.tally(1);
            continue;
        };
        let label = row.theme_label.unwrap_or_else(|| key.clone());
        let entry = by_theme.entry(key.clone()).or_insert(TicketThemeCount {
            key,
            label,
            count: 0,
            open: 0,
            closed_with_action: 0,
        });
        entry.count = entry.count.tally(1);
        if matches!(row.status.as_str(), "open" | "pending") {
            entry.open = entry.open.tally(1);
        }
        if row.closed_on.is_some() && row.action.is_some() {
            entry.closed_with_action = entry.closed_with_action.tally(1);
        }
    }
    let min_cell_size = crate::settings::current().min_cell_size;
    let threshold = usize::try_from(min_cell_size.max(0)).unwrap_or(usize::MAX);
    let mut suppressed = 0_usize;
    let mut returning_themes = Vec::new();
    for item in by_theme.into_values() {
        if item.count < 2 {
            continue;
        }
        if threshold > 0 && item.count < threshold {
            suppressed = suppressed.tally(1);
        } else {
            returning_themes.push(item);
        }
    }
    returning_themes.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.key.cmp(&b.key)));
    let no_theme = if threshold > 0 && no_theme_count > 0 && no_theme_count < threshold {
        suppressed = suppressed.tally(1);
        None
    } else {
        Some(no_theme_count)
    };
    Ok(LeadershipThemesReturned {
        min_cell_size,
        suppressed,
        no_theme,
        themes: returning_themes,
    })
}

/// `GET /api/insights/leadership-outcomes?from=&to=&stuck_days=&limit=` — operational outcomes
/// for the leadership pack: breached, reopened, stuck, oldest open, and returning ticket themes,
/// each with its visible list and no combined health figure (CRM-T320).
#[debug_handler]
pub(super) async fn leadership_outcomes(
    axa::extract::Query(query): axa::extract::Query<LeadershipOutcomesQuery>,
    State(ctx): State<AppContext>,
    caller: crate::auth::MaybeAuthUser,
    headers: HeaderMap,
) -> Result<Response> {
    let stuck_days = super::days_or(query.stuck_days, 7)?;
    let limit = match query.limit {
        None => 25_usize,
        Some(n) => {
            let valid = crate::rules::bounds::within(n, 1..=100)
                .ok_or_else(|| crate::arith::out_of_range("limit", 1, 100))?;
            usize::try_from(valid).ok().or_overflow("limit")?
        }
    };
    let now = crate::clock::now();
    let pool = crate::db::pool(&ctx);
    let zone = crate::controllers::organization::caller_zone(pool, &headers).await?;
    let to = super::window_bound(query.to.as_deref(), "to", true, &zone)?.unwrap_or(now);
    let from = match super::window_bound(query.from.as_deref(), "from", false, &zone)? {
        Some(from) => from,
        None => to.checked_sub_days(30).or_overflow("from")?,
    };
    if from > to {
        return Err(super::super::unprocessable("from must not be after to"));
    }

    let (breached_count, breached, stuck_count, stuck, oldest_open_count, oldest_open) =
        leadership_open_outcomes(pool, &caller, now, stuck_days, limit).await?;
    let (reopened_count, reopened) = leadership_reopened(pool, &caller, from, to, limit).await?;
    let themes_returned = leadership_returning_themes(pool, &caller, from, to).await?;

    Ok(conditional(
        &headers,
        serde_json::json!(LeadershipOutcomes {
            derivation: "visible operational outcomes (breached, reopened, stuck, oldest open, \
                         and returning themes with count >= 2 under CRM-R78 suppression); no \
                         combined health figure; resolved-and-not-told (CRM-T318) and \
                         commitments-moved (CRM-T322) await owner decisions",
            window: Window { from, to },
            time_zone: crate::rules::periods::zone_name(&zone).to_owned(),
            stuck_days,
            limit,
            breached_count,
            breached,
            reopened_count,
            reopened,
            stuck_count,
            stuck,
            oldest_open_count,
            oldest_open,
            themes_returned,
            as_of: None,
        }),
    ))
}
