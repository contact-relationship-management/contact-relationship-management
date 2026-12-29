//! The workflow engine (CRM-R40): runs the rules of [`crate::rules::workflows`] against the
//! database.
//!
//! A run happens inside the transaction of the write that triggered it, so the write, its actions
//! and the run log commit together or not at all. The actions of one run sit in a savepoint: if one
//! fails, none of them stays, the run is logged as failed, and the triggering write is unharmed.
//! A failed *log* write does fail the triggering write, like any audit row (CRM-R19).
//!
//! On `sqlx` since CRM-T215 (CRM-D24): a run takes the triggering write's connection, and its
//! savepoint is SQL.

use crate::arith::OrOverflow;
use crate::arith::Tally;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use serde::Serialize;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::models::_entities::{contacts, leads};
use crate::models::DateTimeWithTimeZone;
use crate::models::audit_logs::Model as Audit;
use crate::models::encrypted::EncryptedText;
use crate::models::rows;
use crate::rules::segment::{ContactFacts, clauses_match};
use crate::rules::workflows::{Action, Conditions, SCHEDULE_BATCH, SCHEDULE_SCAN, guard, pick};
use crate::streaming;

type Result<T> = axa::Result<T>;

/// What happened that may start a workflow.
#[derive(Debug, Clone)]
pub struct Event {
    /// One of [`crate::rules::workflows::TRIGGERS`].
    pub trigger: &'static str,
    /// The kind of record that changed.
    pub subject_kind: &'static str,
    /// The record that changed.
    pub subject_pid: Uuid,
    /// The contact the actions are about: the contact itself, or a deal's primary contact.
    pub contact_pid: Option<Uuid>,
}

impl Event {
    /// A contact was created or updated, or a scheduled workflow reached it.
    #[must_use]
    pub fn contact(trigger: &'static str, pid: Uuid) -> Self {
        Self {
            trigger,
            subject_kind: "contact",
            subject_pid: pid,
            contact_pid: Some(pid),
        }
    }

    /// A lead was captured (not imported).
    #[must_use]
    pub fn lead(pid: Uuid) -> Self {
        Self {
            trigger: "lead_created",
            subject_kind: "lead",
            subject_pid: pid,
            contact_pid: None,
        }
    }

    /// A deal moved to another (non-closing) stage.
    #[must_use]
    pub fn deal_stage(deal: Uuid, primary_contact: Option<Uuid>) -> Self {
        Self {
            trigger: "deal_stage_changed",
            subject_kind: "deal",
            subject_pid: deal,
            contact_pid: primary_contact,
        }
    }
}

/// One action of a run, or of a dry run.
#[derive(Debug, Clone, Serialize, serde::Deserialize, schemars::JsonSchema)]
#[schemars(rename = "WorkflowStep")]
pub struct Step {
    /// What the action does, in words.
    pub action: String,
    /// `done`, `skipped`, `failed`, `rolled_back` (a run that failed undid it), or, in a dry run,
    /// `would_do` or `would_skip`.
    pub result: String,
    /// Why, in words; never contact data.
    pub detail: String,
}

fn step(action: &Action, result: &str, detail: impl Into<String>) -> Step {
    Step {
        action: action.describe(),
        result: result.to_string(),
        detail: detail.into(),
    }
}

/// A stored workflow.
#[derive(Debug, Clone)]
pub struct Workflow {
    /// Its id.
    pub pid: Uuid,
    /// Its name.
    pub name: String,
    /// The trigger.
    pub trigger: String,
    /// What it looks at.
    pub conditions: Conditions,
    /// What it does.
    pub actions: Vec<Action>,
}

/// A row limit as the database takes it.
fn limit(n: usize) -> i64 {
    crate::rules::bounds::len_i64(n)
}

/// One `workflows` row as a run reads it.
struct Stored {
    pid: Uuid,
    name: String,
    trigger: String,
    conditions: serde_json::Value,
    actions: serde_json::Value,
}

impl TryFrom<Stored> for Workflow {
    type Error = axa::Error;

    fn try_from(row: Stored) -> Result<Self> {
        Ok(Self {
            pid: row.pid,
            name: row.name,
            trigger: row.trigger,
            conditions: crate::json::stored(row.conditions, "conditions")?,
            actions: crate::json::stored(row.actions, "actions")?,
        })
    }
}

/// The enabled workflows with this trigger.
async fn enabled<'e>(db: impl sqlx::PgExecutor<'e>, trigger: &str) -> Result<Vec<Workflow>> {
    sqlx::query_as!(
        Stored,
        "SELECT pid, name, trigger, conditions, actions FROM workflows \
         WHERE enabled AND trigger = $1 ORDER BY id",
        trigger,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(Workflow::try_from)
    .collect()
}

/// A contact and the tier of its account, if it is live. The contact is locked `FOR UPDATE` for the
/// run: every action that writes to it (a task, a field, an enrolment) then waits for an erasure
/// or merge under way, and one under way waits for the run (CRM-T409). A run fired inside a
/// contact's own create or update already holds this lock.
async fn load(
    db: &mut PgConnection,
    pid: Uuid,
) -> Result<Option<(contacts::Model, Option<String>)>> {
    let Some(contact) = sqlx::query_as!(
        contacts::Model,
        "SELECT created_at, updated_at, id, pid, person_ref, account_pid, owner_ref, display_name, \
        status, job_title, preferred_channel, marketing_consent, consent_changed_at AS \
        \"consent_changed_at: DateTimeWithTimeZone\", deleted_at AS \"deleted_at: \
        DateTimeWithTimeZone\", stakeholder_role, influence, interest, merged_into_pid, family_name, \
        given_name, consent_jurisdiction FROM contacts WHERE pid = $1 AND deleted_at IS NULL AND \
        merged_into_pid IS NULL FOR UPDATE",
        pid,
    )
    .fetch_optional(&mut *db)
    .await?
    else {
        return Ok(None);
    };
    let tier = match contact.account_pid {
        Some(account) => {
            sqlx::query_scalar!(
                "SELECT tier FROM accounts WHERE pid = $1 AND deleted_at IS NULL",
                account,
            )
            .fetch_optional(&mut *db)
            .await?
        }
        None => None,
    };
    Ok(Some((contact, tier)))
}

/// Whether the contact meets the conditions. Consent is not a condition (see
/// [`clauses_match`]); the actions that lead to a send check it.
fn meets(conditions: &Conditions, contact: &contacts::Model, tier: Option<String>) -> bool {
    clauses_match(
        &conditions.filter(),
        &ContactFacts {
            consent: String::new(),
            status: contact.status.clone(),
            channel: contact.preferred_channel.as_str().to_string(),
            account_tier: tier,
            // A workflow does not look at tags (CRM-R47).
            tags: Vec::new(),
            // Nor at employment: an action that leads to a send checks it (CRM-R92).
            employee: false,
        },
    )
}

/// What a run is about: a contact (and the tier of its account), or a lead.
enum Target {
    Contact(Box<contacts::Model>, Option<String>),
    Lead(Box<leads::Model>),
}

impl Target {
    /// The kind of record, as the run log and the notifications name it.
    const fn kind(&self) -> &'static str {
        match self {
            Self::Contact(..) => "contact",
            Self::Lead(_) => "lead",
        }
    }

    fn pid(&self) -> Uuid {
        match self {
            Self::Contact(contact, _) => contact.pid,
            Self::Lead(lead) => lead.pid,
        }
    }

    /// Whether the record meets the conditions: a contact by status, channel and tier, a lead by
    /// its source. (The rules refuse a clause that cannot apply to the trigger.)
    fn meets(&self, conditions: &Conditions) -> bool {
        match self {
            Self::Contact(contact, tier) => meets(conditions, contact, tier.clone()),
            Self::Lead(lead) => {
                conditions.sources.is_empty() || conditions.sources.contains(&lead.source)
            }
        }
    }
}

/// The record an event is about, when it is still there.
async fn load_target(db: &mut PgConnection, event: &Event) -> Result<Option<Target>> {
    if event.subject_kind == "lead" {
        return Ok(rows::lead(&mut *db, event.subject_pid)
            .await?
            .map(|lead| Target::Lead(Box::new(lead))));
    }
    let Some(contact_pid) = event.contact_pid else {
        return Ok(None);
    };
    Ok(load(db, contact_pid)
        .await?
        .map(|(contact, tier)| Target::Contact(Box::new(contact), tier)))
}

/// Run every enabled workflow whose trigger is `event.trigger`. `depth` counts the workflows that
/// fired this one (0 for a write by a person or the clock).
///
/// # Errors
///
/// A database error, including a failed write of the run log.
pub fn fire<'a>(
    txn: &'a mut PgConnection,
    event: &'a Event,
    depth: i32,
    actor: Option<&'a str>,
) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        for workflow in enabled(&mut *txn, event.trigger).await? {
            run_one(&mut *txn, &workflow, event, depth, actor).await?;
        }
        Ok(())
    })
}

/// How many runs of the workflow completed in the last minute with one of `outcomes`.
#[expect(
    clippy::as_conversions,
    reason = "`as &[T]` is sqlx's argument type override, not a conversion"
)]
async fn recent_runs(db: &mut PgConnection, workflow: Uuid, outcomes: &[&str]) -> Result<i64> {
    Ok(sqlx::query_scalar!(
        "SELECT count(*) AS \"n!\" FROM workflow_runs WHERE workflow_pid = $1 \
         AND outcome = ANY($2) AND created_at > now() - interval '1 minute'",
        workflow,
        outcomes as &[&str],
    )
    .fetch_one(db)
    .await?)
}

struct Logged<'a> {
    run: Uuid,
    workflow: &'a Workflow,
    event: &'a Event,
    depth: i32,
    outcome: &'a str,
    reason: &'a str,
    steps: &'a [Step],
}

/// Write the run log row and its audit row.
async fn log_run(txn: &mut PgConnection, log: &Logged<'_>, actor: Option<&str>) -> Result<()> {
    sqlx::query!(
        "INSERT INTO workflow_runs (pid, workflow_pid, workflow_name, trigger, subject_kind, \
         subject_pid, depth, outcome, reason, steps) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        log.run,
        log.workflow.pid,
        log.workflow.name,
        log.event.trigger,
        log.event.subject_kind,
        log.event.subject_pid,
        log.depth,
        log.outcome,
        log.reason,
        serde_json::json!(log.steps),
    )
    .execute(&mut *txn)
    .await?;
    let action = match log.outcome {
        "done" => "fired",
        other => other,
    };
    Audit::record_on(
        txn,
        "workflow_run",
        log.run,
        action,
        actor,
        Some(serde_json::json!({
            "workflow_pid": log.workflow.pid, "trigger": log.event.trigger,
            "subject_kind": log.event.subject_kind, "subject_pid": log.event.subject_pid,
            "depth": log.depth, "steps": log.steps.len(),
        })),
    )
    .await?;
    Ok(())
}

/// Run one workflow for one event. Returns whether it ran (met its conditions and was not held
/// back by the loop guard).
///
/// # Errors
///
/// A database error outside the actions, or a failed write of the run log.
pub async fn run_one(
    txn: &mut PgConnection,
    workflow: &Workflow,
    event: &Event,
    depth: i32,
    actor: Option<&str>,
) -> Result<bool> {
    let Some(target) = load_target(&mut *txn, event).await? else {
        return Ok(false);
    };
    if !target.meets(&workflow.conditions) {
        return Ok(false);
    }
    let run = Uuid::new_v4();
    let held = guard(
        depth,
        recent_runs(&mut *txn, workflow.pid, &["done", "failed"]).await?,
    );
    if let Some(why) = held {
        // One note a minute is enough; a storm must not fill the log.
        if recent_runs(&mut *txn, workflow.pid, &["blocked"]).await? == 0 {
            let log = Logged {
                run,
                workflow,
                event,
                depth,
                outcome: "blocked",
                reason: why,
                steps: &[],
            };
            log_run(&mut *txn, &log, actor).await?;
        }
        return Ok(false);
    }
    let reason = format!(
        "{} on a {}; conditions met ({})",
        event.trigger.replace('_', " "),
        event.subject_kind,
        workflow.conditions.describe()
    );
    let by = format!("workflow:{}", workflow.pid);
    // A savepoint written as SQL, named for the run, as a workflow's action can fire another
    // inside this one (CRM-D24). The name is the run's id in hex, so it is safe in the SQL.
    let savepoint = format!("workflow_{}", run.simple());
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("SAVEPOINT {savepoint}")))
        .execute(&mut *txn)
        .await?;
    let mut steps = Vec::new();
    let mut failed = false;
    for (index, action) in workflow.actions.iter().enumerate() {
        let ctx = ActionContext {
            workflow: workflow.pid,
            run,
            index,
            depth,
            by: &by,
        };
        match act(&mut *txn, &ctx, &target, action).await {
            Ok((result, detail)) => steps.push(step(action, result, detail)),
            Err(error) => {
                tracing::warn!(%error, workflow = %workflow.pid, "workflow action failed");
                steps.push(step(action, "failed", "the action could not be completed"));
                failed = true;
                break;
            }
        }
    }
    let end = if failed {
        format!("ROLLBACK TO SAVEPOINT {savepoint}; RELEASE SAVEPOINT {savepoint}")
    } else {
        format!("RELEASE SAVEPOINT {savepoint}")
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(end))
        .execute(&mut *txn)
        .await?;
    if failed {
        for s in &mut steps {
            if s.result == "done" {
                s.result = "rolled_back".to_string();
            }
        }
    }
    let outcome = if failed { "failed" } else { "done" };
    let log = Logged {
        run,
        workflow,
        event,
        depth,
        outcome,
        reason: &reason,
        steps: &steps,
    };
    log_run(&mut *txn, &log, actor).await?;
    Ok(true)
}

struct ActionContext<'a> {
    workflow: Uuid,
    run: Uuid,
    index: usize,
    depth: i32,
    by: &'a str,
}

/// Do one action; returns its result word and a reason.
async fn act(
    txn: &mut PgConnection,
    ctx: &ActionContext<'_>,
    target: &Target,
    action: &Action,
) -> Result<(&'static str, String)> {
    let (kind, subject) = (target.kind(), target.pid());
    match action {
        Action::CreateTask {
            summary,
            assignee_ref,
            due_in_days,
        } => {
            // Counted from the organization's "today": no caller's zone runs an automation
            // (CRM-T179).
            let due = match *due_in_days {
                Some(d) => Some(
                    crate::controllers::organization::organization_today(&mut *txn)
                        .await?
                        .checked_add_days(i64::from(d))
                        .or_overflow("due_date")?,
                ),
                None => None,
            };
            // `summary` is sealed: binding `EncryptedText` seals it (CRM-T41).
            let pid = Uuid::new_v4();
            sqlx::query!(
                "INSERT INTO activities (pid, subject_kind, subject_pid, kind, occurred_at, \
                 summary, due_on, assignee_ref, done) \
                 VALUES ($1, $2, $3, 'task', $4, $5, $6, $7, false)",
                pid,
                kind,
                subject,
                crate::clock::now(),
                EncryptedText(summary.clone()) as _,
                due,
                assignee_ref.as_deref(),
            )
            .execute(&mut *txn)
            .await?;
            Audit::record_on(txn, "activity", pid, "created", Some(ctx.by), None).await?;
            Ok(("done", "task created".to_string()))
        }
        Action::Notify { recipient_ref } => {
            let made = sqlx::query!(
                "INSERT INTO notifications (pid, recipient_ref, kind, subject_kind, \
                 subject_pid, source_pid, source_key, suppressed) \
                 VALUES ($1, $2, 'workflow', $3, $4, $5, $6, FALSE) \
                 ON CONFLICT DO NOTHING",
                Uuid::new_v4(),
                recipient_ref,
                kind,
                subject,
                ctx.run,
                ctx.index.to_string(),
            )
            .execute(&mut *txn)
            .await?
            .rows_affected();
            Ok(if made == 0 {
                ("skipped", "already notified".to_string())
            } else {
                ("done", "notification added".to_string())
            })
        }
        Action::SetField { field, value } => match target {
            Target::Contact(contact, _) => {
                set_field(txn, ctx, contact, field, value.as_ref()).await
            }
            Target::Lead(_) => Ok(not_a_contact()),
        },
        Action::EnrolNurture { sequence_pid } => match target {
            Target::Contact(contact, _) => enrol(txn, ctx, contact, *sequence_pid).await,
            Target::Lead(_) => Ok(not_a_contact()),
        },
        Action::AssignOwner {
            pool,
            strategy,
            notify,
        } => match target {
            Target::Lead(lead) => assign_owner(txn, ctx, lead, pool, strategy, *notify).await,
            Target::Contact(..) => Ok(("skipped", "assign_owner is about a lead".to_string())),
        },
        Action::SendWebhook { event } => {
            streaming::emit_in(
                txn,
                "workflow",
                event,
                &ctx.run.to_string(),
                "",
                Some(ctx.by),
                Some(serde_json::json!({
                    "workflow_pid": ctx.workflow, "subject_kind": kind,
                    "subject_pid": subject,
                })),
            )
            .await?;
            Ok(("done", "event emitted".to_string()))
        }
    }
}

/// What an action that needs a contact answers when the run is about a lead.
fn not_a_contact() -> (&'static str, String) {
    (
        "skipped",
        "this action is about a contact, not a lead".to_string(),
    )
}

/// How much work a worker has: open leads and open deals they own.
async fn open_load(db: &mut PgConnection, worker: &str) -> Result<i64> {
    Ok(sqlx::query_scalar!(
        "SELECT (SELECT count(*) FROM leads WHERE owner_ref = $1 AND deleted_at IS NULL \
                   AND status IN ('new', 'contacted', 'qualified')) \
              + (SELECT count(*) FROM deals WHERE owner_ref = $1 AND deleted_at IS NULL \
                   AND closed_at IS NULL) AS \"n!\"",
        worker,
    )
    .fetch_one(db)
    .await?)
}

/// Give the lead an owner from the pool; a lead that already has one is left alone.
async fn assign_owner(
    txn: &mut PgConnection,
    ctx: &ActionContext<'_>,
    lead: &leads::Model,
    pool: &[String],
    strategy: &str,
    notify: bool,
) -> Result<(&'static str, String)> {
    if lead.owner_ref.is_some() {
        return Ok(("skipped", "the lead already has an owner".to_string()));
    }
    // The row lock on the workflow serializes concurrent assignments, so no two leads take the
    // same turn.
    let cursor = sqlx::query_scalar!(
        "UPDATE workflows SET assign_cursor = assign_cursor + 1 WHERE pid = $1 \
         RETURNING assign_cursor - 1 AS \"turn!\"",
        ctx.workflow,
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(axa::Error::NotFound)?;
    let mut loads = Vec::new();
    if strategy == "least_open" {
        for worker in pool {
            loads.push(open_load(&mut *txn, worker).await?);
        }
    }
    let Some(chosen) = pick(strategy, pool.len(), cursor, &loads).and_then(|i| pool.get(i)) else {
        return Ok(("skipped", "the pool is empty".to_string()));
    };
    sqlx::query!(
        "UPDATE leads SET owner_ref = $2, updated_at = now() WHERE pid = $1 \
         AND deleted_at IS NULL",
        lead.pid,
        chosen,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        txn,
        "lead",
        lead.pid,
        "assigned",
        Some(ctx.by),
        Some(serde_json::json!({ "to": chosen, "strategy": strategy })),
    )
    .await?;
    if notify {
        sqlx::query!(
            "INSERT INTO notifications (pid, recipient_ref, kind, subject_kind, subject_pid, \
             source_pid, source_key, suppressed) \
             VALUES ($1, $2, 'workflow', 'lead', $3, $4, $5, FALSE) ON CONFLICT DO NOTHING",
            Uuid::new_v4(),
            chosen,
            lead.pid,
            ctx.run,
            format!("{}-assigned", ctx.index),
        )
        .execute(&mut *txn)
        .await?;
    }
    Ok(("done", format!("assigned to {chosen} ({strategy})")))
}

/// The value a contact field has now, as text.
fn current(contact: &contacts::Model, field: &str) -> Option<String> {
    match field {
        "job_title" => contact.job_title.clone(),
        "owner_ref" => contact.owner_ref.clone(),
        "preferred_channel" => Some(contact.preferred_channel.as_str().to_string()),
        _ => Some(contact.status.clone()),
    }
}

async fn set_field(
    txn: &mut PgConnection,
    ctx: &ActionContext<'_>,
    contact: &contacts::Model,
    field: &str,
    value: Option<&String>,
) -> Result<(&'static str, String)> {
    // The row as it is now, locked: the statement below writes all four fields, so starting from the
    // run's first read would put back what an earlier step of the same run, or anyone since, changed.
    let Some(contact) = rows::contact_for_update(&mut *txn, contact.pid).await? else {
        return Ok(("skipped", "the contact is gone".to_string()));
    };
    if current(&contact, field).as_ref() == value {
        return Ok(("skipped", format!("{field} already has that value")));
    }
    let mut next = contact.clone();
    match field {
        "job_title" => next.job_title = value.cloned(),
        "owner_ref" => next.owner_ref = value.cloned(),
        "preferred_channel" => {
            next.preferred_channel = value
                .cloned()
                .ok_or_else(|| {
                    axa::Error::string("the action sets preferred_channel with no value")
                })?
                .into();
        }
        _ => {
            next.status = value
                .cloned()
                .ok_or_else(|| axa::Error::string("the action sets status with no value"))?;
        }
    }
    // The four fields an action may set, from the row read above; `preferred_channel`
    // is sealed, and binding `EncryptedText` seals it (CRM-T41).
    let row = sqlx::query_as!(
        contacts::Model,
        "UPDATE contacts SET job_title = $2, owner_ref = $3, preferred_channel = $4, status = $5 \
            WHERE id = $1 AND deleted_at IS NULL RETURNING created_at, updated_at, id, pid, person_ref, account_pid, owner_ref, display_name, \
            status, job_title, preferred_channel, marketing_consent, consent_changed_at AS \
            \"consent_changed_at: DateTimeWithTimeZone\", deleted_at AS \"deleted_at: \
            DateTimeWithTimeZone\", stakeholder_role, influence, interest, merged_into_pid, family_name, \
            given_name, consent_jurisdiction",
        next.id,
        next.job_title,
        next.owner_ref,
        EncryptedText(next.preferred_channel.0.clone()) as _,
        next.status,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        txn,
        "contact",
        row.pid,
        "updated",
        Some(ctx.by),
        Some(serde_json::json!({ "fields": [field] })),
    )
    .await?;
    streaming::emit_in(
        txn,
        "contact",
        "updated",
        &row.pid.to_string(),
        &row.display_name,
        Some(ctx.by),
        None,
    )
    .await?;
    // The change is itself an event, one level deeper.
    fire(
        txn,
        &Event::contact("contact_updated", row.pid),
        ctx.depth.tally(1_i32),
        Some(ctx.by),
    )
    .await?;
    Ok(("done", format!("{field} changed")))
}

/// Why a contact cannot be enrolled in the sequence now, or the sequence if they can.
async fn enrolment_blocker(
    db: &mut PgConnection,
    contact: &contacts::Model,
    sequence_pid: Uuid,
) -> Result<std::result::Result<crate::models::_entities::nurture_sequences::Model, String>> {
    let Some(sequence) = rows::sequence(&mut *db, sequence_pid).await? else {
        return Ok(Err("the sequence no longer exists".to_string()));
    };
    // Consent is read now, inside the action, not taken from the trigger (CRM-R40, CRM-D21).
    let profiles = crate::consent_profiles::load(&mut *db).await?;
    let now = crate::clock::now();
    let day = crate::controllers::organization::organization_today(&mut *db).await?;
    let decision = crate::consent_profiles::decide(
        &mut *db,
        &profiles,
        contact,
        &sequence.purpose,
        crate::rules::consent_regime::SEND_CHANNEL,
        sequence.consent_jurisdiction.as_deref(),
        now,
        day,
    )
    .await?;
    if !decision.sends() {
        return Ok(Err(format!(
            "no {} consent at this moment",
            sequence.purpose
        )));
    }
    let active = sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM nurture_enrollments WHERE sequence_pid = $1 \
         AND contact_pid = $2 AND status = 'active' AND deleted_at IS NULL) AS \"found!\"",
        sequence_pid,
        contact.pid,
    )
    .fetch_one(&mut *db)
    .await?;
    if active {
        return Ok(Err("already enrolled in that sequence".to_string()));
    }
    Ok(Ok(sequence))
}

async fn enrol(
    txn: &mut PgConnection,
    ctx: &ActionContext<'_>,
    contact: &contacts::Model,
    sequence_pid: Uuid,
) -> Result<(&'static str, String)> {
    use crate::controllers::marketing::nurture::{Enrolled, enrol_in};
    let sequence = match enrolment_blocker(&mut *txn, contact, sequence_pid).await? {
        Ok(sequence) => sequence,
        Err(why) => return Ok(("skipped", why)),
    };
    let made = enrol_in(txn, &sequence, contact.pid, Some(ctx.by)).await?;
    Ok(match made {
        Enrolled::Made(_) => ("done", "enrolled".to_string()),
        Enrolled::NoSteps => ("skipped", "the sequence has no steps".to_string()),
        // Enrolled by someone else since the check above.
        Enrolled::AlreadyActive => ("skipped", "already enrolled in that sequence".to_string()),
    })
}

/// What a workflow would do for one contact, changing nothing.
async fn preview(
    db: &mut PgConnection,
    contact: &contacts::Model,
    action: &Action,
) -> Result<Step> {
    Ok(match action {
        Action::SetField { field, value } if current(contact, field) == *value => step(
            action,
            "would_skip",
            format!("{field} already has that value"),
        ),
        Action::EnrolNurture { sequence_pid } => {
            match enrolment_blocker(db, contact, *sequence_pid).await? {
                Ok(_) => step(action, "would_do", "the contact has consented"),
                Err(why) => step(action, "would_skip", why),
            }
        }
        _ => step(action, "would_do", ""),
    })
}

/// A contact the dry run examined that met the conditions.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "WorkflowDryRunSample")]
pub struct Sample {
    /// `contact` or `lead`.
    pub subject_kind: String,
    /// The contact or lead.
    pub subject_pid: Uuid,
    /// What each action would do for them.
    pub steps: Vec<Step>,
}

/// The result of a dry run.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "WorkflowDryRun")]
pub struct DryRun {
    /// How many contacts or leads were looked at (at most 500), of those the caller may read.
    pub examined: i64,
    /// How many of them meet the conditions.
    pub would_fire: i64,
    /// Whether there were more than 500 to look at, before those the caller may not read are left out.
    pub truncated: bool,
    /// The first few that meet them, with what would happen.
    pub samples: Vec<Sample>,
}

/// How many matching contacts a dry run describes in full.
const SAMPLES: usize = 5;

/// Whether the caller of a dry run may read a record with these attributes.
pub type MayRead<'a> = &'a (dyn Fn(&BTreeMap<String, Vec<String>>) -> bool + Send + Sync);

/// Whether `contact` is the primary contact of a deal that `may_read` lets through.
async fn has_readable_deal(
    db: &mut PgConnection,
    contact: Uuid,
    may_read: MayRead<'_>,
) -> Result<bool> {
    let deals = sqlx::query!(
        "SELECT DISTINCT owner_ref, CASE WHEN closed_at IS NULL THEN 'open' \
           WHEN won THEN 'won' ELSE 'lost' END AS \"status!\" \
         FROM deals WHERE primary_contact_pid = $1 AND deleted_at IS NULL",
        contact,
    )
    .fetch_all(db)
    .await?;
    Ok(deals.iter().any(|deal| {
        may_read(&crate::auth::record_attrs_of(
            deal.owner_ref.as_deref(),
            &[("status", Some(&deal.status))],
        ))
    }))
}

/// Try a workflow against the current data. Nothing is changed, sent or logged. A record that
/// `may_read` refuses is neither counted nor shown (CRM-T447).
///
/// # Errors
///
/// A database error.
pub async fn dry_run(
    db: &mut PgConnection,
    workflow: &Workflow,
    may_read: MayRead<'_>,
) -> Result<DryRun> {
    if workflow.trigger == "lead_created" {
        return dry_run_leads(db, workflow, may_read).await;
    }
    let of_deals = workflow.trigger == "deal_stage_changed";
    // A `deal_stage_changed` workflow looks only at contacts that are a deal's primary contact.
    let rows = sqlx::query_scalar!(
        "SELECT c.pid FROM contacts c WHERE c.deleted_at IS NULL \
         AND c.merged_into_pid IS NULL AND (NOT $2 OR EXISTS (SELECT 1 FROM deals d \
         WHERE d.primary_contact_pid = c.pid AND d.deleted_at IS NULL)) ORDER BY c.id LIMIT $1",
        limit(SCHEDULE_SCAN + 1),
        of_deals,
    )
    .fetch_all(&mut *db)
    .await?;
    let truncated = rows.len() > SCHEDULE_SCAN;
    let mut out = DryRun {
        examined: 0,
        would_fire: 0,
        truncated,
        samples: Vec::new(),
    };
    for row in rows.iter().take(SCHEDULE_SCAN) {
        let Some((contact, tier)) = load(&mut *db, *row).await? else {
            continue;
        };
        if !may_read(&crate::auth::contact_resource_attrs(&contact))
            || (of_deals && !has_readable_deal(&mut *db, contact.pid, may_read).await?)
        {
            continue;
        }
        out.examined = out.examined.tally(1);
        if !meets(&workflow.conditions, &contact, tier) {
            continue;
        }
        out.would_fire = out.would_fire.tally(1);
        if out.samples.len() < SAMPLES {
            let mut steps = Vec::new();
            for action in &workflow.actions {
                steps.push(preview(&mut *db, &contact, action).await?);
            }
            out.samples.push(Sample {
                subject_kind: "contact".to_string(),
                subject_pid: contact.pid,
                steps,
            });
        }
    }
    Ok(out)
}

/// The dry run of a `lead_created` workflow: the newest leads, and what would be done for each.
/// A lead that already has an owner shows the assignment skipped; for the others the pool is
/// walked from where the cursor now stands, without moving it.
async fn dry_run_leads(
    db: &mut PgConnection,
    workflow: &Workflow,
    may_read: MayRead<'_>,
) -> Result<DryRun> {
    let rows = rows::newest_leads(&mut *db, limit(SCHEDULE_SCAN + 1)).await?;
    let cursor = sqlx::query_scalar!(
        "SELECT assign_cursor FROM workflows WHERE pid = $1",
        workflow.pid,
    )
    .fetch_optional(&mut *db)
    .await?
    .unwrap_or(0);
    let mut out = DryRun {
        examined: 0,
        would_fire: 0,
        truncated: rows.len() > SCHEDULE_SCAN,
        samples: Vec::new(),
    };
    let mut projected = std::collections::HashMap::new();
    let mut turn = 0_i64;
    for lead in rows.iter().take(SCHEDULE_SCAN) {
        let shown = may_read(&crate::auth::lead_resource_attrs(lead));
        if shown {
            out.examined = out.examined.tally(1);
        }
        // A lead that is not shown still takes its turn, so the owner named for the next is right.
        if !Target::Lead(Box::new(lead.clone())).meets(&workflow.conditions) {
            continue;
        }
        if shown {
            out.would_fire = out.would_fire.tally(1);
        }
        let mut steps = Vec::new();
        for action in &workflow.actions {
            steps.push(match action {
                Action::AssignOwner { pool, strategy, .. } if lead.owner_ref.is_some() => {
                    let _ = (pool, strategy);
                    step(action, "would_skip", "the lead already has an owner")
                }
                Action::AssignOwner { pool, strategy, .. } => {
                    let mut loads = Vec::new();
                    if strategy == "least_open" {
                        for worker in pool {
                            let count = match projected.entry(worker) {
                                std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                                std::collections::hash_map::Entry::Vacant(entry) => {
                                    *entry.insert(open_load(&mut *db, worker).await?)
                                }
                            };
                            loads.push(count);
                        }
                    }
                    let chosen = pick(strategy, pool.len(), cursor.tally(turn), &loads)
                        .and_then(|i| pool.get(i));
                    if let Some(worker) = chosen
                        && matches!(lead.status.as_str(), "new" | "contacted" | "qualified")
                        && let Some(count) = projected.get_mut(worker)
                    {
                        *count = count.tally(1);
                    }
                    turn = turn.tally(1);
                    chosen.map_or_else(
                        || step(action, "would_skip", "the pool is empty"),
                        |w| step(action, "would_do", format!("would go to {w} ({strategy})")),
                    )
                }
                _ => step(action, "would_do", ""),
            });
        }
        if shown && out.samples.len() < SAMPLES {
            out.samples.push(Sample {
                subject_kind: "lead".to_string(),
                subject_pid: lead.pid,
                steps,
            });
        }
    }
    Ok(out)
}

/// Run the scheduled workflows that are due. Each looks at the next slice of contacts after where
/// it stopped, acts on at most [`SCHEDULE_BATCH`] of those it has not run for within its interval,
/// and remembers where it stopped, so a large book is worked through over several ticks. Returns
/// how many runs were made.
///
/// # Errors
///
/// A database error reading the workflows; a failure inside one workflow's slice is logged and
/// leaves that workflow for the next tick.
pub async fn run_due(pool: &PgPool) -> Result<u64> {
    let mut made = 0;
    for workflow in enabled(pool, "schedule").await? {
        match tick(pool, &workflow).await {
            Ok(n) => made = made.tally(n),
            Err(error) => {
                tracing::warn!(%error, workflow = %workflow.pid, "scheduled workflow failed");
            }
        }
    }
    Ok(made)
}

async fn tick(pool: &PgPool, workflow: &Workflow) -> Result<u64> {
    let mut txn = pool.begin().await?;
    // One replica at a time; the others skip this workflow until the next tick.
    let locked = sqlx::query_scalar!(
        "SELECT pg_try_advisory_xact_lock(hashtextextended($1, 0)) AS \"ok!\"",
        format!("workflow:{}", workflow.pid),
    )
    .fetch_one(&mut *txn)
    .await?;
    if !locked {
        return Ok(0);
    }
    let Some(state) = sqlx::query!(
        "SELECT scan_after_id, every_minutes FROM workflows WHERE pid = $1 AND enabled FOR UPDATE",
        workflow.pid,
    )
    .fetch_optional(&mut *txn)
    .await?
    else {
        return Ok(0);
    };
    let after = state.scan_after_id;
    let every = state.every_minutes.unwrap_or(60_i32);
    let rows = sqlx::query!(
        "SELECT c.id, c.pid FROM contacts c WHERE c.deleted_at IS NULL \
         AND c.merged_into_pid IS NULL AND c.id > $2 \
         AND NOT EXISTS (SELECT 1 FROM workflow_runs r WHERE r.workflow_pid = $1 \
             AND r.subject_pid = c.pid AND r.outcome IN ('done', 'failed') \
             AND r.created_at > now() - make_interval(mins => $3)) \
         ORDER BY c.id LIMIT $4",
        workflow.pid,
        after,
        every,
        limit(SCHEDULE_SCAN),
    )
    .fetch_all(&mut *txn)
    .await?;
    let exhausted = rows.len() < SCHEDULE_SCAN;
    let mut cursor = after;
    let mut ran = 0_usize;
    let mut stopped_early = false;
    for row in &rows {
        cursor = row.id;
        if run_one(
            &mut txn,
            workflow,
            &Event::contact("schedule", row.pid),
            0,
            None,
        )
        .await?
        {
            ran = ran.tally(1);
            if ran >= SCHEDULE_BATCH {
                stopped_early = true;
                break;
            }
        }
    }
    if exhausted && !stopped_early {
        cursor = 0_i32;
    }
    sqlx::query!(
        "UPDATE workflows SET scan_after_id = $2 WHERE pid = $1",
        workflow.pid,
        cursor,
    )
    .execute(&mut *txn)
    .await?;
    txn.commit().await?;
    Ok(u64::try_from(ran).unwrap_or(u64::MAX))
}
