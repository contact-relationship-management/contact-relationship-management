//! Nurture sequences: create, enrol, and the idempotent advance sweep (CRM-R9, CRM-D8).

use super::{
    AppContext, Audit, Deserialize, Error, MaybeAuthUser, Metrics, PidRef, Problems, Response,
    Result, State, Uuid, clients, contacts, debug_handler, deliveries, format, mail,
    nurture_enrollments, nurture_sequences, nurture_steps, streaming, tokens, unprocessable,
    with_unsubscribe,
};
use crate::arith::OrOverflow;
use crate::arith::Tally;
use crate::models::deliveries::Settlement;
use crate::rules::templates::CommercialMail;
use sqlx::PgConnection;

use crate::controllers::PidPath;
use crate::controllers::templates;
use crate::db;
use crate::json::Json;
use crate::models::DateTimeWithTimeZone;
use crate::models::encrypted::EncryptedText;
use crate::models::rows;

/// `POST /api/nurture-sequences` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SequencePayload {
    name: String,
    steps: Vec<StepPayload>,
    /// The consent purpose it is sent under (`marketing` when absent).
    #[serde(default)]
    purpose: Option<String>,
    /// Registered fallback code for recipients without their own. Requires administrator or service permission.
    consent_jurisdiction: Option<String>,
}

/// One nurture step.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StepPayload {
    delay_hours: i32,
    /// A label for the step; the email template's id when `template_pid` is given and this is absent.
    #[serde(default)]
    template_ref: String,
    subject: Option<String>,
    body: Option<String>,
    /// An email template (CRM-R36) to make the message from instead of `subject` and `body`.
    #[serde(default)]
    template_pid: Option<Uuid>,
}

/// `POST /api/nurture-sequences/{pid}/enrollments` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct EnrollPayload {
    contact_pid: Uuid,
}

/// The longest delay a step may have, in hours: a year of 365 days (CRM-T426).
const MAX_DELAY_HOURS: i32 = 8_760;

fn validate_sequence_payload(payload: &SequencePayload) -> Result<()> {
    let mut problems = Problems::new();
    problems.require_text("name", &payload.name);
    if payload.steps.is_empty() || payload.steps.len() > 32 {
        problems.push("a sequence needs 1-32 steps".to_string());
    }
    for step in &payload.steps {
        if step.template_pid.is_none() {
            problems.require_text("steps[].template_ref", &step.template_ref);
        } else if step.subject.is_some() || step.body.is_some() {
            problems
                .push("steps[].template_pid cannot be given with a subject or body".to_string());
        }
        if step.delay_hours < 0_i32 {
            problems.push("delay_hours must be non-negative".to_string());
        }
        if step.delay_hours > MAX_DELAY_HOURS {
            problems.push(format!(
                "delay_hours must be at most {MAX_DELAY_HOURS} (a year)"
            ));
        }
        if let Some(subject) = &step.subject
            && (subject.contains(['\r', '\n']) || subject.len() > 998)
        {
            problems.push("steps[].subject must be a single line".to_string());
        }
        if step.body.as_ref().is_some_and(|b| b.len() > 20_000) {
            problems.push("steps[].body is too long".to_string());
        }
    }
    if mail::current().needs_address()
        && payload.steps.iter().any(|s| {
            s.template_pid.is_none() && s.body.as_deref().is_none_or(|b| b.trim().is_empty())
        })
    {
        problems.push("every step needs a body when real mail is on".to_string());
    }
    problems.finish()
}

/// `POST /api/nurture-sequences` — create with ordered steps.
#[debug_handler]
pub(super) async fn create_sequence(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<SequencePayload>,
) -> Result<Response> {
    validate_sequence_payload(&payload)?;
    let sequence = Uuid::new_v4();
    let mut txn = db::pool(&ctx).begin().await?;
    let purpose_key = payload
        .purpose
        .as_deref()
        .unwrap_or(tokens::DEFAULT_PURPOSE);
    let Some(purpose_def) = crate::consent_profiles::purpose(&mut *txn, purpose_key).await? else {
        return Err(crate::controllers::invalid_field(
            "purpose",
            "purpose must be a defined consent purpose",
        ));
    };
    if !purpose_def.active {
        return Err(crate::controllers::invalid_field(
            "purpose",
            "cannot create a nurture sequence with a retired consent purpose",
        ));
    }
    let snapshot =
        super::send_jurisdiction(&mut txn, &caller, payload.consent_jurisdiction.as_deref())
            .await?;
    for step in &payload.steps {
        if let Some(template) = step.template_pid
            && !templates::hold(&mut txn, template).await?
        {
            return Err(unprocessable(
                "steps[].template_pid is not an email template",
            ));
        }
    }
    sqlx::query!(
        "INSERT INTO nurture_sequences (pid, name, purpose, consent_jurisdiction) VALUES ($1, $2, $3, $4)",
        sequence,
        payload.name,
        payload
            .purpose
            .as_deref()
            .unwrap_or(tokens::DEFAULT_PURPOSE),
        payload.consent_jurisdiction,
    )
    .execute(&mut *txn)
    .await?;
    for (position, step) in payload.steps.iter().enumerate() {
        let template_ref = if step.template_ref.trim().is_empty() {
            step.template_pid.map_or_default(|p| p.to_string())
        } else {
            step.template_ref.clone()
        };
        sqlx::query!(
            "INSERT INTO nurture_steps (pid, sequence_pid, position, delay_hours, template_ref, \
             subject, body, template_pid) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            Uuid::new_v4(),
            sequence,
            i32::try_from(position).unwrap_or(i32::MAX),
            step.delay_hours,
            template_ref,
            step.subject,
            step.body,
            step.template_pid,
        )
        .execute(&mut *txn)
        .await?;
    }
    Audit::record_on(
        &mut txn,
        "nurture_sequence",
        sequence,
        "created",
        caller.actor(),
        snapshot,
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: sequence.to_string(),
    })
}

/// `POST /api/nurture-sequences/{pid}/enrollments` — enrol a
/// consented contact; the first step is due immediately + its delay.
#[debug_handler]
pub(super) async fn enroll(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<EnrollPayload>,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let sequence = rows::sequence(pool, pid).await?.ok_or(Error::NotFound)?;
    let contact = rows::contact(pool, payload.contact_pid)
        .await?
        .ok_or(Error::NotFound)?;
    // Before the consent answer, which would say what the contact consented to (CRM-T426).
    crate::auth::authorize_record(
        &caller,
        authentication_verifier::Action::Write,
        &crate::auth::contact_resource_attrs(&contact),
    )
    .map_err(crate::controllers::record_rejection)?;
    let mut txn = pool.begin().await?;
    let profiles = crate::consent_profiles::load(&mut txn).await?;
    let now = crate::clock::now();
    let day = crate::controllers::organization::organization_today(&mut *txn).await?;
    let decision = crate::consent_profiles::decide(
        &mut txn,
        &profiles,
        &contact,
        &sequence.purpose,
        crate::rules::consent_regime::SEND_CHANNEL,
        sequence.consent_jurisdiction.as_deref(),
        now,
        day,
    )
    .await?;
    if !decision.sends() {
        return Err(unprocessable(&format!(
            "contact has not granted {} consent",
            sequence.purpose
        )));
    }
    let pid = match enrol_in(&mut txn, &sequence, contact.pid, caller.actor()).await? {
        Enrolled::Made(pid) => pid,
        Enrolled::NoSteps => return Err(unprocessable("sequence has no steps")),
        Enrolled::AlreadyActive => {
            return Err(unprocessable(
                "contact is already enrolled in this sequence",
            ));
        }
    };
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// What [`enrol_in`] did.
pub(crate) enum Enrolled {
    /// A new enrolment, by its pid.
    Made(Uuid),
    /// Nothing: the sequence has no steps.
    NoSteps,
    /// Nothing: the contact is in the sequence already (CRM-T426).
    AlreadyActive,
}

/// Start `contact` on `sequence`, due after its first step's delay, inside the caller's
/// transaction, unless they are in it already. The caller has checked consent.
pub(crate) async fn enrol_in(
    txn: &mut PgConnection,
    sequence: &nurture_sequences::Model,
    contact: Uuid,
    actor: Option<&str>,
) -> Result<Enrolled> {
    // The contact must be live, and stays so until the enrolment is saved: an erasure under way
    // waits for it, then sees it active and is refused (CRM-T409).
    if !rows::hold_live_contact(&mut *txn, contact).await? {
        return Err(Error::NotFound);
    }
    let Some(first) = rows::steps_of(&mut *txn, sequence.pid)
        .await?
        .into_iter()
        .next()
    else {
        return Ok(Enrolled::NoSteps);
    };
    let due = crate::clock::now()
        .checked_add(jiff::SignedDuration::from_hours(i64::from(
            first.delay_hours,
        )))
        .or_overflow("due")?;
    let pid = Uuid::new_v4();
    let made = sqlx::query!(
        "INSERT INTO nurture_enrollments (pid, sequence_pid, contact_pid, current_step, \
         next_due_at, status) VALUES ($1, $2, $3, 0, $4, 'active') \
         ON CONFLICT (sequence_pid, contact_pid) WHERE status = 'active' AND deleted_at IS NULL \
         DO NOTHING",
        pid,
        sequence.pid,
        contact,
        due,
    )
    .execute(&mut *txn)
    .await?;
    if made.rows_affected() == 0 {
        return Ok(Enrolled::AlreadyActive);
    }
    Audit::record_on(txn, "nurture_enrollment", pid, "created", actor, None).await?;
    Ok(Enrolled::Made(pid))
}

/// Result of preparing one step under the enrolment lock.
enum PreparedSend {
    /// A previous enrolment sent this step or the provider may have accepted it.
    Passed,
    /// No network call needed. Finish the simulated step in this transaction.
    Simulated(String),
    /// Claimed for delivery; ready to execute network I/O after the transaction commits.
    Ready(Claim),
    /// Could not be sent right now; the enrolment stays due.
    Retry(&'static str),
    /// A new message needs a sender setting. No new delivery was created.
    Missing(&'static str),
    /// Never going to be sent; the enrolment is exited.
    Exit,
}

/// Outcome of a provider call made outside the database transaction.
enum DispatchedSend {
    Sent {
        message_id: String,
        provider_id: Option<String>,
    },
    Failed {
        failure: Settlement,
        detail: String,
    },
    /// The provider's answer was lost, so the message may have gone (CRM-T426).
    Unknown(String),
}

/// Whether a delivery row may be claimed.
enum ClaimState {
    Passed,
    Exhausted,
    /// Nobody holds it, or whoever did stopped before the hand-off.
    Free,
    /// Claimed, and inside its lease.
    InFlight,
    /// Abandoned at or after the hand-off, so the message may have gone (CRM-T366).
    Unknown,
}

/// Read, and lock, what an earlier attempt left on a delivery row.
async fn claim_state(txn: &mut PgConnection, row_id: i32) -> Result<ClaimState> {
    let (state, handed_off, failure, attempts, abandoned): (String, bool, Option<String>, i32, bool) = sqlx::query_as(
        "SELECT state, handed_off, failure_kind, attempts, updated_at < now() - make_interval(mins => $2) \
         FROM email_deliveries WHERE id = $1 FOR UPDATE",
    )
    .bind(row_id)
    .bind(deliveries::ABANDONED_MINUTES)
    .fetch_one(txn)
    .await?;
    Ok(match (state.as_str(), abandoned) {
        ("sent", _) => ClaimState::Passed,
        ("failed", _) if failure.as_deref() == Some("unknown_final") => ClaimState::Passed,
        ("failed", _) if attempts >= deliveries::MAX_ATTEMPTS => ClaimState::Exhausted,
        ("sending", false) => ClaimState::InFlight,
        ("sending", true) if handed_off => ClaimState::Unknown,
        _ => ClaimState::Free,
    })
}

/// Whether `attempt` is still the latest claim on a delivery row; locks the row.
async fn is_latest_attempt(txn: &mut PgConnection, row_id: i32, attempt: i32) -> Result<bool> {
    let latest: i32 =
        sqlx::query_scalar("SELECT attempts FROM email_deliveries WHERE id = $1 FOR UPDATE")
            .bind(row_id)
            .fetch_one(txn)
            .await?;
    Ok(latest == attempt)
}

/// Step positions are fixed at sequence creation. Progress, including a step passed
/// after a lost answer, outlives the delivery log.
async fn step_passed(
    txn: &mut PgConnection,
    contact: &contacts::Model,
    step: &nurture_steps::Model,
) -> Result<bool> {
    let passed = sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM nurture_enrollments \
         WHERE sequence_pid = $1 AND contact_pid = $2 AND current_step > $3 \
         AND deleted_at IS NULL) AS \"passed!\"",
        step.sequence_pid,
        contact.pid,
        step.position,
    )
    .fetch_one(txn)
    .await?;
    Ok(passed)
}

/// Check durable progress before creating a delivery or requiring sender details.
async fn prepare_step_send(
    txn: &mut PgConnection,
    sender: &mail::Sender,
    contact: &contacts::Model,
    step: &nurture_steps::Model,
    basis: std::result::Result<serde_json::Value, &'static str>,
) -> Result<PreparedSend> {
    if step_passed(txn, contact, step).await? {
        return Ok(PreparedSend::Passed);
    }
    // A new sender requirement cannot undo progress or turn an uncertain hand-off
    // into a retry. Inspect any existing delivery, but never queue a blocked one.
    let (row_id, _, _) = match basis {
        Ok(_) => deliveries::row_for(txn, step.pid, contact.pid).await?,
        Err(field) => {
            let Some(row) = deliveries::existing_row(txn, step.pid, contact.pid).await? else {
                return Ok(PreparedSend::Missing(field));
            };
            row
        }
    };
    // Inspect before any update renews the lease, even when switching to simulation.
    match claim_state(txn, row_id).await? {
        ClaimState::Free => {}
        ClaimState::Passed => return Ok(PreparedSend::Passed),
        ClaimState::Exhausted => return Ok(PreparedSend::Exit),
        ClaimState::InFlight => return Ok(PreparedSend::Retry("delivery already in flight")),
        ClaimState::Unknown => {
            let why = "permanent: outcome unknown; the sweep stopped during the hand-off";
            deliveries::settle(&mut *txn, row_id, Settlement::UnknownFinal, None, Some(why))
                .await?;
            tracing::warn!(
                delivery = row_id,
                "nurture step outcome unknown; not sent again"
            );
            return Ok(PreparedSend::Passed);
        }
    }
    let basis = match basis {
        Ok(value) => value,
        Err(field) => return Ok(PreparedSend::Missing(field)),
    };
    deliveries::note_basis(&mut *txn, row_id, &basis).await?;
    if !sender.needs_address() {
        let id = sender.new_message_id();
        deliveries::settle(&mut *txn, row_id, Settlement::Sent, Some(&id), None).await?;
        return Ok(PreparedSend::Simulated(id));
    }
    if deliveries::is_suppressed(&mut *txn, contact).await? {
        deliveries::settle(
            &mut *txn,
            row_id,
            Settlement::Suppressed,
            None,
            Some("mailbox suppressed"),
        )
        .await?;
        return Ok(PreparedSend::Exit);
    }
    // The unsubscribe token names the step where a campaign would be named.
    let unsubscribe_url = crate::unsubscribe::current().map(|u| u.url(contact.pid, step.pid));
    let content = if let Some(template) = step.template_pid {
        let made =
            templates::content_for(txn, template, contact, unsubscribe_url.as_deref()).await?;
        let Some(content) = made else {
            let why = "permanent: the email template is gone";
            deliveries::settle(&mut *txn, row_id, Settlement::Permanent, None, Some(why)).await?;
            return Ok(PreparedSend::Exit);
        };
        content
    } else if let Some(body) = step.body.as_deref().filter(|b| !b.trim().is_empty()) {
        CommercialMail {
            subject: step
                .subject
                .clone()
                .unwrap_or_else(|| step.template_ref.clone()),
            text: with_unsubscribe(body.to_string(), unsubscribe_url.as_deref()),
            language: None,
        }
    } else {
        deliveries::settle(
            &mut *txn,
            row_id,
            Settlement::Permanent,
            None,
            Some("permanent: step has no body"),
        )
        .await?;
        return Ok(PreparedSend::Retry("step has no body"));
    };
    // Sweeps take this enrolment's lock first, so the row is still as `claim_state` found it.
    let claimed: Option<i32> = sqlx::query_scalar(
        "UPDATE email_deliveries SET state = 'sending', attempts = attempts + 1, \
           error = $2, failure_kind = NULL, handed_off = false, updated_at = now() \
         WHERE id = $1 AND state <> 'sent' RETURNING attempts",
    )
    .bind(row_id)
    .bind(deliveries::NOT_YET_HANDED_OFF)
    .fetch_optional(&mut *txn)
    .await?;
    let Some(attempt) = claimed else {
        return Ok(PreparedSend::Retry("delivery already in flight"));
    };
    Ok(PreparedSend::Ready(Claim {
        row_id,
        attempt,
        content,
        unsubscribe_url,
    }))
}

/// Settle eligibility at the hand-off (CRM-T365). The address lookup can take seconds with no lock
/// held, and in that time consent can be withdrawn, the mailbox suppressed, or the enrolment or
/// contact ended. Record the decision even on a failed lookup. Return a contact and address only
/// after recording the hand-off, otherwise settle the claim here. Changes during the provider
/// call are outside this transaction.
async fn recheck_at_hand_off(
    pool: &sqlx::PgPool,
    row: &nurture_enrollments::Model,
    (row_id, attempt): (i32, i32),
    message_id: &str,
    resolved_for: &str,
    lookup: std::result::Result<Option<String>, String>,
) -> Result<std::result::Result<(contacts::Model, String, super::MessageSettings), Step>> {
    let mut txn = pool.begin().await?;
    // Lock in the same order as a withdrawal, only until the hand-off commits.
    let contact = rows::contact_for_update(&mut *txn, row.contact_pid).await?;
    let current = lock_active_enrollment(&mut txn, row.pid)
        .await?
        .filter(|r| r.current_step == row.current_step && r.contact_pid == row.contact_pid);
    if !is_latest_attempt(&mut txn, row_id, attempt).await? {
        txn.commit().await?;
        return Ok(Err(Step::Skipped));
    }
    // A withdrawal can have closed the enrollment during lookup. Preserve the
    // final decision even then, without reviving the enrollment.
    let gate = match contact.as_ref() {
        Some(person) => Some(send_gate(&mut txn, person, row.sequence_pid, Some(row_id)).await?),
        None => None,
    };
    let lookup_error;
    let (state, why, step) = match (current, contact) {
        (Some(_), Some(contact)) if contact.person_ref != resolved_for => (
            Settlement::Pending,
            "recipient changed before the hand-off",
            Step::Held,
        ),
        (Some(current), Some(contact)) => {
            if deliveries::is_suppressed(&mut txn, &contact).await? {
                exit_enrollment(&current, &mut txn).await?;
                (Settlement::Suppressed, "mailbox suppressed", Step::Skipped)
            } else {
                match (gate.unwrap_or(Gate::Exit), lookup) {
                    (Gate::Go(_), Ok(None)) => {
                        (Settlement::NoAddress, "no address on file", Step::Held)
                    }
                    (Gate::Go(_), Err(why)) => {
                        lookup_error = format!("transient: address lookup: {why}");
                        let step = if attempt >= deliveries::MAX_ATTEMPTS {
                            exit_enrollment(&current, &mut txn).await?;
                            Step::Skipped
                        } else {
                            Step::Held
                        };
                        (Settlement::Transient, lookup_error.as_str(), step)
                    }
                    (Gate::Go(decision), Ok(Some(address))) => {
                        // From here a stopped process leaves the outcome unknown.
                        let claim = deliveries::Claimed {
                            id: row_id,
                            contact_pid: contact.pid,
                            attempt,
                        };
                        let held = deliveries::hold(&mut *txn, &claim, message_id).await?;
                        txn.commit().await?;
                        return Ok(if held {
                            Ok((contact, address, decision.settings))
                        } else {
                            Err(Step::Skipped)
                        });
                    }
                    (Gate::Hold, _) => {
                        (Settlement::Pending, "held before the hand-off", Step::Held)
                    }
                    (Gate::Missing(field), _) => (Settlement::Pending, field, Step::Missing(field)),
                    (Gate::Exit, _) => {
                        exit_enrollment(&current, &mut txn).await?;
                        (
                            Settlement::Permanent,
                            "permanent: not allowed at the hand-off",
                            Step::Skipped,
                        )
                    }
                }
            }
        }
        _ => (
            Settlement::Permanent,
            "permanent: the enrolment ended before the hand-off",
            Step::Skipped,
        ),
    };
    deliveries::settle(&mut *txn, row_id, state, None, Some(why)).await?;
    txn.commit().await?;
    Ok(Err(step))
}

/// Hand one message to the mail provider, with no database transaction held.
async fn dispatch_step_send(
    sender: &mail::Sender,
    contact: &contacts::Model,
    address: String,
    subject: String,
    text: String,
    unsubscribe_url: Option<String>,
    message_id: String,
) -> DispatchedSend {
    let message = mail::Message {
        to: address,
        to_name: contact.display_name.clone(),
        subject,
        text,
        unsubscribe_url,
        message_id,
    };
    match sender.send(&message).await {
        Ok(provider_id) => DispatchedSend::Sent {
            message_id: message.message_id,
            provider_id,
        },
        Err(error @ mail::SendError::Unknown(_)) => DispatchedSend::Unknown(error.describe()),
        Err(error) => DispatchedSend::Failed {
            failure: if matches!(error, mail::SendError::Permanent(_)) {
                Settlement::Permanent
            } else {
                Settlement::Transient
            },
            detail: error.describe(),
        },
    }
}

/// Record the touch activity, emit the event, and advance the enrolment to the next step
/// (or `completed`) inside an open transaction. Returns `true` when the enrolment completed.
#[expect(
    clippy::too_many_arguments,
    reason = "advances one enrolment with its loaded step, contact, and message metadata"
)]
async fn finish_sent_step(
    txn: &mut PgConnection,
    row: &nurture_enrollments::Model,
    contact_pid: Uuid,
    steps: &[nurture_steps::Model],
    step: &nurture_steps::Model,
    message_id: Option<String>,
    actor: Option<&str>,
    now: DateTimeWithTimeZone,
) -> Result<bool> {
    record_step_touch(&mut *txn, contact_pid, step, now).await?;
    streaming::emit_in(
        &mut *txn,
        "nurture_enrollment",
        "nurture_step_sent",
        &row.pid.to_string(),
        &step.template_ref,
        actor,
        Some(serde_json::json!({ "step": step.position, "message_id": message_id })),
    )
    .await?;
    move_to_next_step(txn, row, steps, now).await
}

/// Move an enrolment past its current step. Returns `true` when that completed it.
async fn move_to_next_step(
    txn: &mut PgConnection,
    row: &nurture_enrollments::Model,
    steps: &[nurture_steps::Model],
    now: DateTimeWithTimeZone,
) -> Result<bool> {
    let ((current_step, next_due_at, status), finished) =
        advance_enrollment(row, steps, now).or_overflow("next_step")?;
    sqlx::query!(
        "UPDATE nurture_enrollments SET current_step = $2, next_due_at = $3, status = $4 \
         WHERE id = $1 AND deleted_at IS NULL",
        row.id,
        current_step,
        next_due_at,
        status,
    )
    .execute(&mut *txn)
    .await?;
    Ok(finished)
}

/// Pass over the current step with no touch, event or count, because no message went for it now.
async fn pass_over(
    txn: &mut PgConnection,
    row: &nurture_enrollments::Model,
    steps: &[nurture_steps::Model],
    now: DateTimeWithTimeZone,
) -> Result<Step> {
    let finished = move_to_next_step(txn, row, steps, now).await?;
    Ok(if finished {
        Step::Completed
    } else {
        Step::Skipped
    })
}

/// The touch activity for a nurture step that went out. `summary` is sealed: binding
/// `EncryptedText` seals it (CRM-T41).
pub(super) async fn record_step_touch(
    txn: &mut PgConnection,
    contact_pid: Uuid,
    step: &nurture_steps::Model,
    now: DateTimeWithTimeZone,
) -> Result<()> {
    sqlx::query!(
        "INSERT INTO activities (pid, subject_kind, subject_pid, kind, occurred_at, summary, \
         done) VALUES ($1, 'contact', $2, 'email', $3, $4, false)",
        Uuid::new_v4(),
        contact_pid,
        now,
        EncryptedText(format!(
            "Nurture step {} ({})",
            step.position, step.template_ref
        )) as _,
    )
    .execute(txn)
    .await?;
    Ok(())
}

/// End an enrolment early (consent withdrawn, mailbox suppressed, send refused).
pub(super) async fn exit_enrollment(
    row: &nurture_enrollments::Model,
    txn: &mut PgConnection,
) -> Result<()> {
    sqlx::query!(
        "UPDATE nurture_enrollments SET status = 'exited', next_due_at = NULL \
         WHERE id = $1 AND deleted_at IS NULL",
        row.id,
    )
    .execute(txn)
    .await?;
    Ok(())
}

/// Where an enrolment goes past the step just sent: the next step (due after its delay) or
/// `completed`, as `(current_step, next_due_at, status)`; and whether it completed.
/// The next `(current_step, next_due_at, status)` of an enrolment, and whether it completed.
pub(super) type Advanced = ((i32, Option<DateTimeWithTimeZone>, &'static str), bool);

/// The step at a stored index; `None` past the last. A negative index is invalid data, so an
/// error (RCA-IN-6), not "past the last".
fn step_at(steps: &[nurture_steps::Model], index: i32) -> Result<Option<&nurture_steps::Model>> {
    Ok(steps.get(usize::try_from(index).ok().or_overflow("current_step")?))
}

pub(super) fn advance_enrollment(
    row: &nurture_enrollments::Model,
    steps: &[nurture_steps::Model],
    now: DateTimeWithTimeZone,
) -> Option<Advanced> {
    let next_index = row.current_step.checked_add(1)?;
    match step_at(steps, next_index).ok()? {
        Some(next_step) => {
            let next_due = now.checked_add(jiff::SignedDuration::from_hours(i64::from(
                next_step.delay_hours,
            )))?;
            Some(((next_index, Some(next_due), "active"), false))
        }
        None => Some(((next_index, None, "completed"), true)),
    }
}

/// `POST /api/nurture/advance`: what one sweep did.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct NurtureSweep {
    sent: u64,
    completed: u64,
    /// Steps that did not go this time, because the mail sender could not send them, the contact is
    /// paused, or the enrolment could not be advanced; they are tried again on a later sweep.
    held: u64,
}

/// What the send-time checks say of a due step.
enum Gate {
    /// No consent for the sequence's purpose: the enrolment ends (CRM-D6).
    Exit,
    /// An employee, by the worker service: the step waits, and goes on when the employment ends
    /// (CRM-R92), under the consent they still have.
    Hold,
    /// Send it, recording this immutable consent-decision snapshot.
    Go(super::EmailDecision),
    /// Keep it due until the administrator supplies the required sender field.
    Missing(&'static str),
}

/// The send-time checks for a step of `sequence_pid` to `contact`: consent for the sequence's
/// purpose, then employment.
async fn send_gate(
    txn: &mut PgConnection,
    contact: &contacts::Model,
    sequence_pid: Uuid,
    delivery: Option<i32>,
) -> Result<Gate> {
    // A deleted sequence keeps its purpose for an enrolment still under way, as before.
    let sequence = sqlx::query!(
        "SELECT purpose, consent_jurisdiction, deleted_at FROM nurture_sequences WHERE pid = $1",
        sequence_pid,
    )
    .fetch_optional(&mut *txn)
    .await?;
    let purpose = sequence
        .as_ref()
        .map_or(tokens::DEFAULT_PURPOSE, |q| q.purpose.as_str());
    let send_code = sequence
        .as_ref()
        .and_then(|q| q.consent_jurisdiction.as_deref());
    let decision = super::email_decision(txn, contact, purpose, send_code).await?;
    if let Some(id) = delivery {
        deliveries::note_basis(&mut *txn, id, &decision.basis).await?;
    }
    if !decision.sends {
        return Ok(Gate::Exit);
    }
    if crate::models::employments::is_employee(&mut *txn, contact.pid).await? {
        return Ok(Gate::Hold);
    }
    if let Some(field) = decision.missing {
        return Ok(Gate::Missing(field));
    }
    Ok(Gate::Go(decision))
}

/// `POST /api/nurture/advance` — the **idempotent advance sweep**
/// (CRM-R9, CRM-D8): for each active enrolment past its `next_due_at`,
/// simulate the step send (touch activity + `nurture_step_sent`),
/// advance to the next step or complete. Consent is re-checked at
/// send time; each (enrolment, step) sends at most once because the
/// row's `current_step` advances in the same transaction.
#[debug_handler]
pub(super) async fn advance_nurture(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
) -> Result<Response> {
    let now: DateTimeWithTimeZone = crate::clock::now();
    let pool = db::pool(&ctx);
    let due = next_due_batch(pool, now).await?;
    let sender = mail::current();
    let mut sent = 0_u64;
    let mut completed = 0_u64;
    let mut held = 0_u64;
    let mut missing = None;
    let mut all_missing = true;
    for enrollment in due {
        // One enrolment that cannot be advanced does not stop the others (CRM-T426): what it had
        // under way is rolled back, and a later sweep tries it again.
        let step = match advance_one(pool, &sender, &caller, enrollment, now).await {
            Ok(step) => step,
            Err(error) => {
                tracing::error!(enrolment = %enrollment, %error, "nurture enrolment not advanced");
                Step::Held
            }
        };
        if !matches!(step, Step::Missing(_)) {
            all_missing = false;
        }
        match step {
            Step::Sent { finished } => {
                sent = sent.tally(1);
                completed = completed.tally(u64::from(finished));
            }
            Step::Completed => completed = completed.tally(1),
            Step::Held => held = held.tally(1),
            Step::Missing(field) => {
                held = held.tally(1);
                missing = Some(field);
            }
            Step::Skipped => {}
        }
    }
    if all_missing && let Some(field) = missing {
        return Err(super::missing_sender(field));
    }
    format::json(NurtureSweep {
        sent,
        completed,
        held,
    })
}

/// Select up to 500 due active nurture enrolments in id order after the persisted ring-wrapping
/// cursor, wrapping to the beginning of the table when fewer than 500 rows lie past the cursor so
/// held enrolments cannot starve later recipients (CRM-T389).
async fn next_due_batch(pool: &sqlx::PgPool, now: DateTimeWithTimeZone) -> Result<Vec<Uuid>> {
    const BATCH: i64 = 500;
    let mut txn = pool.begin().await?;
    sqlx::query!(
        "INSERT INTO nurture_sweep (id, scan_after_id) VALUES (1, 0) ON CONFLICT (id) DO NOTHING"
    )
    .execute(&mut *txn)
    .await?;
    let after =
        sqlx::query_scalar!("SELECT scan_after_id FROM nurture_sweep WHERE id = 1 FOR UPDATE",)
            .fetch_one(&mut *txn)
            .await?;
    let mut rows = sqlx::query!(
        "SELECT id, pid FROM nurture_enrollments \
         WHERE status = 'active' AND deleted_at IS NULL AND next_due_at <= $1 AND id > $2 \
         ORDER BY id LIMIT $3",
        now,
        after,
        BATCH,
    )
    .fetch_all(&mut *txn)
    .await?
    .into_iter()
    .map(|row| (row.id, row.pid))
    .collect::<Vec<_>>();
    let remaining = usize::try_from(BATCH)
        .ok()
        .and_then(|limit| limit.checked_sub(rows.len()))
        .and_then(|rest| i64::try_from(rest).ok())
        .or_overflow("nurture_batch")?;
    if remaining > 0_i64 && after > 0_i32 {
        let wrapped = sqlx::query!(
            "SELECT id, pid FROM nurture_enrollments \
             WHERE status = 'active' AND deleted_at IS NULL AND next_due_at <= $1 AND id <= $2 \
             ORDER BY id LIMIT $3",
            now,
            after,
            remaining,
        )
        .fetch_all(&mut *txn)
        .await?
        .into_iter()
        .map(|row| (row.id, row.pid));
        rows.extend(wrapped);
    }
    let next_after = rows.last().map_or(0_i32, |&(id, _)| id);
    sqlx::query!(
        "UPDATE nurture_sweep SET scan_after_id = $1 WHERE id = 1",
        next_after,
    )
    .execute(&mut *txn)
    .await?;
    txn.commit().await?;
    Ok(rows.into_iter().map(|(_, pid)| pid).collect())
}

/// What the sweep did with one due enrolment.
enum Step {
    /// The step went out; `finished` when it was the last.
    Sent {
        /// Whether the enrolment completed with it.
        finished: bool,
    },
    /// No step was left, so the enrolment completed.
    Completed,
    /// The step waits: an employee, or a send to try again.
    Held,
    /// The applicable profile needs a sender setting that is missing.
    Missing(&'static str),
    /// Nothing to count: another sweep had it, or the enrolment ended.
    Skipped,
}

/// Load and lock an active, non-deleted nurture enrolment row for update.
async fn lock_active_enrollment(
    txn: &mut PgConnection,
    enrollment: Uuid,
) -> Result<Option<nurture_enrollments::Model>> {
    Ok(sqlx::query_as!(
        nurture_enrollments::Model,
        "SELECT created_at, updated_at, id, pid, sequence_pid, contact_pid, current_step, next_due_at \
        AS \"next_due_at: DateTimeWithTimeZone\", status, deleted_at AS \"deleted_at: \
        DateTimeWithTimeZone\" FROM nurture_enrollments WHERE pid = $1 AND status = 'active' AND \
        deleted_at IS NULL FOR UPDATE",
        enrollment,
    )
    .fetch_optional(txn)
    .await?)
}

/// A withdrawal can end enrolment while the provider is answering. Preserve progress
/// without reviving the enrolment or creating a touch after withdrawal.
async fn advance_exited_enrollment(
    txn: &mut sqlx::PgConnection,
    row: &nurture_enrollments::Model,
) -> Result<()> {
    sqlx::query!(
        "UPDATE nurture_enrollments SET current_step = current_step + 1 \
             WHERE id = $1 AND current_step = $2 AND status = 'exited' AND deleted_at IS NULL",
        row.id,
        row.current_step,
    )
    .execute(txn)
    .await?;
    Ok(())
}

/// Settle the outcome of an outbound nurture send in a second short transaction (Phase 3).
#[expect(
    clippy::too_many_arguments,
    reason = "settles one claimed delivery row and advances its enrolment"
)]
async fn settle_dispatched_step(
    pool: &sqlx::PgPool,
    row: &nurture_enrollments::Model,
    contact_pid: Uuid,
    steps: &[nurture_steps::Model],
    step: &nurture_steps::Model,
    (row_id, attempt): (i32, i32),
    dispatched: DispatchedSend,
    actor: Option<&str>,
    now: DateTimeWithTimeZone,
) -> Result<Step> {
    let mut txn = pool.begin().await?;
    // A later claim settles the row itself. A sent message is recorded whoever holds it.
    if !matches!(dispatched, DispatchedSend::Sent { .. })
        && !is_latest_attempt(&mut txn, row_id, attempt).await?
    {
        txn.commit().await?;
        return Ok(Step::Skipped);
    }
    if matches!(
        dispatched,
        DispatchedSend::Sent { .. } | DispatchedSend::Unknown(_)
    ) {
        advance_exited_enrollment(&mut txn, row).await?;
    }
    match dispatched {
        DispatchedSend::Failed { failure, detail } => {
            deliveries::settle(&mut *txn, row_id, failure, None, Some(&detail)).await?;
            if failure == Settlement::Permanent || attempt >= deliveries::MAX_ATTEMPTS {
                exit_enrollment(row, &mut txn).await?;
                txn.commit().await?;
                Ok(Step::Skipped)
            } else {
                txn.commit().await?;
                tracing::warn!(
                    enrolment = %row.pid,
                    why = "send failed",
                    "nurture step not sent; retry next sweep"
                );
                Ok(Step::Held)
            }
        }
        DispatchedSend::Unknown(why) => {
            // As for a claim abandoned at the hand-off (CRM-T366): not sent again, and no touch.
            let why = format!("permanent: outcome {why}");
            deliveries::settle(
                &mut *txn,
                row_id,
                Settlement::UnknownFinal,
                None,
                Some(&why),
            )
            .await?;
            let current = lock_active_enrollment(&mut txn, row.pid).await?;
            let step = match current.filter(|r| r.current_step == row.current_step) {
                Some(current) => pass_over(&mut txn, &current, steps, now).await?,
                None => Step::Skipped,
            };
            txn.commit().await?;
            tracing::warn!(enrolment = %row.pid, "nurture step outcome unknown; not sent again");
            Ok(step)
        }
        DispatchedSend::Sent {
            message_id,
            provider_id,
        } => {
            deliveries::settle(&mut *txn, row_id, Settlement::Sent, Some(&message_id), None)
                .await?;
            if let Some(provider_id) = provider_id {
                deliveries::note_provider_id(&mut *txn, row_id, &provider_id).await?;
            }
            let current = lock_active_enrollment(&mut txn, row.pid).await?;
            let Some(current) = current.filter(|r| r.current_step == row.current_step) else {
                txn.commit().await?;
                return Ok(Step::Skipped);
            };
            let finished = finish_sent_step(
                &mut txn,
                &current,
                contact_pid,
                steps,
                step,
                Some(message_id),
                actor,
                now,
            )
            .await?;
            txn.commit().await?;
            Metrics::global().nurture_step_sent_total.inc();
            Ok(Step::Sent { finished })
        }
    }
}

/// A claimed delivery and the message made for it.
struct Claim {
    row_id: i32,
    attempt: i32,
    content: CommercialMail,
    unsubscribe_url: Option<String>,
}

/// The network half of a real send, with no transaction held: the address first, then the last
/// check, then the hand-off (CRM-T365). `Err` is what the sweep did when the step may no longer go.
async fn send_claimed(
    pool: &sqlx::PgPool,
    sender: &mail::Sender,
    row: &nurture_enrollments::Model,
    contact: &contacts::Model,
    claim: Claim,
) -> Result<std::result::Result<DispatchedSend, Step>> {
    let lookup = clients::look_up_address(&contact.person_ref).await;
    let message_id = sender.new_message_id();
    let ids = (claim.row_id, claim.attempt);
    let (current, address, settings) = match recheck_at_hand_off(
        pool,
        row,
        ids,
        &message_id,
        &contact.person_ref,
        lookup,
    )
    .await?
    {
        Ok(current) => current,
        Err(step) => return Ok(Err(step)),
    };
    let mut content = claim.content;
    content.finish(&settings.sender, &settings.rules);
    Ok(Ok(dispatch_step_send(
        sender,
        &current,
        address,
        content.subject,
        content.text,
        claim.unsubscribe_url,
        message_id,
    )
    .await))
}

/// End an enrolment that has no step left.
async fn complete_enrolment(
    txn: &mut PgConnection,
    row: &nurture_enrollments::Model,
) -> Result<()> {
    sqlx::query!(
        "UPDATE nurture_enrollments SET status = 'completed', next_due_at = NULL \
         WHERE id = $1 AND deleted_at IS NULL",
        row.id,
    )
    .execute(txn)
    .await?;
    Ok(())
}

/// Advance one due enrolment. Simulated sends complete in one short transaction; real sends
/// claim the delivery row, commit to release the DB connection and `FOR UPDATE` lock, perform
/// outbound HTTP/SMTP I/O, and settle/advance in a second short transaction (AG-13).
async fn advance_one(
    pool: &sqlx::PgPool,
    sender: &mail::Sender,
    caller: &MaybeAuthUser,
    enrollment: Uuid,
    now: DateTimeWithTimeZone,
) -> Result<Step> {
    let mut txn = pool.begin().await?;
    // Re-load + lock: the sweep is safe to run concurrently.
    let Some(row) = lock_active_enrollment(&mut txn, enrollment).await? else {
        txn.commit().await?;
        return Ok(Step::Skipped);
    };
    if row.next_due_at.is_none_or(|d| d > now) {
        txn.commit().await?;
        return Ok(Step::Skipped); // another sweep advanced it already
    }
    // Send-time consent re-check (CRM-D6).
    let Some(contact) = rows::contact(&mut *txn, row.contact_pid).await? else {
        exit_enrollment(&row, &mut txn).await?;
        txn.commit().await?;
        return Ok(Step::Skipped);
    };
    let basis = match send_gate(&mut txn, &contact, row.sequence_pid, None).await? {
        Gate::Go(decision) => Ok(decision.basis),
        Gate::Missing(field) => Err(field),
        Gate::Hold => {
            txn.commit().await?;
            return Ok(Step::Held);
        }
        Gate::Exit => {
            exit_enrollment(&row, &mut txn).await?;
            txn.commit().await?;
            return Ok(Step::Skipped);
        }
    };
    let steps = rows::steps_of(&mut *txn, row.sequence_pid).await?;
    let Some(step) = step_at(&steps, row.current_step)?.cloned() else {
        complete_enrolment(&mut txn, &row).await?;
        txn.commit().await?;
        return Ok(Step::Completed);
    };
    let message_id = match prepare_step_send(&mut txn, sender, &contact, &step, basis).await? {
        PreparedSend::Missing(field) => {
            txn.commit().await?;
            return Ok(Step::Missing(field));
        }
        PreparedSend::Simulated(id) => id,
        PreparedSend::Passed => {
            let passed = pass_over(&mut txn, &row, &steps, now).await?;
            txn.commit().await?;
            return Ok(passed);
        }
        PreparedSend::Ready(claim) => {
            txn.commit().await?;
            let ids = (claim.row_id, claim.attempt);
            let dispatched = match send_claimed(pool, sender, &row, &contact, claim).await? {
                Ok(dispatched) => dispatched,
                Err(step) => return Ok(step),
            };
            return settle_dispatched_step(
                pool,
                &row,
                contact.pid,
                &steps,
                &step,
                ids,
                dispatched,
                caller.actor(),
                now,
            )
            .await;
        }
        PreparedSend::Retry(why) => {
            txn.commit().await?;
            tracing::warn!(enrolment = %row.pid, why, "nurture step not sent; retry next sweep");
            return Ok(Step::Held);
        }
        PreparedSend::Exit => {
            exit_enrollment(&row, &mut txn).await?;
            txn.commit().await?;
            return Ok(Step::Skipped);
        }
    };
    let finished = finish_sent_step(
        &mut txn,
        &row,
        contact.pid,
        &steps,
        &step,
        Some(message_id),
        caller.actor(),
        now,
    )
    .await?;
    txn.commit().await?;
    Metrics::global().nurture_step_sent_total.inc();
    Ok(Step::Sent { finished })
}

/// A nurture sequence with its steps and how many enrolments are active.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct SequenceView {
    sequence: nurture_sequences::Model,
    steps: Vec<nurture_steps::Model>,
    active_enrollments: u64,
}

/// `GET /api/nurture-sequences` — sequences with steps + live
/// enrolment counts.
#[debug_handler]
pub(super) async fn list_sequences(State(ctx): State<AppContext>) -> Result<Response> {
    let pool = db::pool(&ctx);
    let rows = rows::sequences(pool).await?;
    let mut out = Vec::with_capacity(rows.len());
    for sequence in rows {
        let steps = rows::steps_of(pool, sequence.pid).await?;
        let active = sqlx::query_scalar!(
            "SELECT COUNT(*) AS \"n!\" FROM nurture_enrollments WHERE sequence_pid = $1 \
             AND status = 'active' AND deleted_at IS NULL",
            sequence.pid,
        )
        .fetch_one(pool)
        .await?;
        out.push(SequenceView {
            sequence,
            steps,
            active_enrollments: u64::try_from(active)
                .ok()
                .or_overflow("active_enrollments")?,
        });
    }
    format::json(out)
}

#[cfg(test)]
mod tests {
    use super::step_at;

    /// Past the last step is "none left"; a negative stored index is an error, not "none left".
    #[test]
    fn a_negative_stored_step_is_an_error_not_the_end() {
        assert!(step_at(&[], 0).unwrap().is_none());
        assert!(step_at(&[], -1).is_err());
    }
}
