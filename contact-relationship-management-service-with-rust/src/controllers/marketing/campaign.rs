//! Campaigns: create, status, the send run and its worker, deliveries, suppression, funnel (CRM-R8).

use super::{
    AppContext, Audit, BackgroundWorker, Deserialize, Error, MaybeAuthUser, PidRef, Problems,
    Response, Result, State, StatusPayload, Uuid, analytics, async_trait, campaigns, clients,
    contacts, debug_handler, deliveries, evaluate_segment, format, lifecycle, mail, streaming,
    tokens, unprocessable,
};
use crate::arith::OrOverflow;
use crate::arith::Tally;
use crate::models::deliveries::Settlement;
use crate::rules::absent::OrEmpty;
use crate::rules::templates::CommercialMail;
use sqlx::PgConnection;

use crate::controllers::PidPath;
use crate::controllers::templates;
use crate::db;
use crate::json::Json;
use crate::models::DateTimeWithTimeZone;
use crate::models::encrypted::EncryptedText;
use crate::models::rows;

/// The live campaign `pid`, or `404`.
pub(super) async fn find_campaign<'e>(
    db: impl sqlx::PgExecutor<'e>,
    pid: Uuid,
) -> Result<campaigns::Model> {
    rows::campaign(db, pid).await?.ok_or(Error::NotFound)
}

/// `POST /api/campaigns` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CampaignPayload {
    name: String,
    #[serde(default = "default_kind")]
    kind: String,
    #[serde(default)]
    cost_minor: i64,
    /// The ISO 4217 code the cost and the ROI are in (CRM-T168): required, never assumed.
    currency: String,
    #[serde(default)]
    segment_pid: Option<Uuid>,
    /// Message subject; the campaign name when absent.
    #[serde(default)]
    subject: Option<String>,
    /// Plain-text message body. Required before a campaign can really send.
    #[serde(default)]
    body: Option<String>,
    /// An email template (CRM-R36) to make the message from instead of `subject` and `body`.
    #[serde(default)]
    template_pid: Option<Uuid>,
    /// The consent purpose it is sent under (`marketing` when absent): only contacts who
    /// granted *that* purpose are sent to (CRM-R29).
    #[serde(default)]
    purpose: Option<String>,
    /// Registered fallback code for recipients without their own. Requires administrator or service permission.
    consent_jurisdiction: Option<String>,
    /// What a delivery whose outcome is unknown gets (CRM-T380): `resend`, for a message that must
    /// reach the person, or `do_not_resend` (when absent), for one where a second copy does more harm.
    #[serde(default)]
    #[schemars(with = "Option<campaigns::UnknownOutcome>")]
    unknown_outcome: Option<String>,
}

/// Longest campaign message body accepted.
pub(super) const MAX_BODY_LEN: usize = 20_000;

pub(super) fn default_kind() -> String {
    "email".to_string()
}

/// `POST /api/campaigns`.
fn validate_campaign_payload(payload: &CampaignPayload) -> Result<()> {
    let mut problems = Problems::new();
    problems.require_text("name", &payload.name);
    problems.currency("currency", &payload.currency);
    problems.token_opt(
        "unknown_outcome",
        tokens::UNKNOWN_OUTCOMES,
        payload.unknown_outcome.as_deref(),
    );
    if payload.kind != "email" {
        problems.push("kind must be email (v1)".to_string());
    }
    if payload.cost_minor < 0 {
        problems.push("cost_minor must be non-negative".to_string());
    }
    if let Some(subject) = payload.subject.as_deref() {
        problems.cap_opt("subject", Some(subject));
        if subject.contains(['\r', '\n']) {
            problems.push("subject must be a single line".to_string());
        }
    }
    if payload
        .body
        .as_deref()
        .is_some_and(|body| body.len() > MAX_BODY_LEN)
    {
        problems.push(format!("body exceeds {MAX_BODY_LEN} characters"));
    }
    if payload.template_pid.is_some() && (payload.subject.is_some() || payload.body.is_some()) {
        problems.push_field(
            "template_pid",
            "cannot be given together with a subject or body",
        );
    }
    problems.finish()
}

#[debug_handler]
pub(super) async fn create_campaign(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<CampaignPayload>,
) -> Result<Response> {
    validate_campaign_payload(&payload)?;
    let pool = db::pool(&ctx);
    if let Some(segment) = payload.segment_pid {
        rows::segment(pool, segment).await?.ok_or(Error::NotFound)?;
    }
    let pid = Uuid::new_v4();
    let mut txn = pool.begin().await?;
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
            "cannot create a campaign with a retired consent purpose",
        ));
    }
    let snapshot =
        super::send_jurisdiction(&mut txn, &caller, payload.consent_jurisdiction.as_deref())
            .await?;
    if let Some(template) = payload.template_pid
        && !templates::hold(&mut txn, template).await?
    {
        return Err(unprocessable("template_pid is not an email template"));
    }
    sqlx::query!(
        "INSERT INTO campaigns (pid, kind, purpose, name, status, cost_minor, currency, \
         segment_pid, recipients, delivered, opened, clicked, unsubscribed, subject, body, \
         template_pid, unknown_outcome, consent_jurisdiction) \
         VALUES ($1, $2, $3, $4, 'draft', $5, $6, $7, 0, 0, 0, 0, 0, $8, $9, $10, $11, $12)",
        pid,
        payload.kind,
        payload
            .purpose
            .as_deref()
            .unwrap_or(tokens::DEFAULT_PURPOSE),
        payload.name,
        payload.cost_minor,
        payload.currency,
        payload.segment_pid,
        payload.subject,
        payload.body,
        payload.template_pid,
        payload
            .unknown_outcome
            .as_deref()
            .unwrap_or(tokens::DEFAULT_UNKNOWN_OUTCOME),
        payload.consent_jurisdiction,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "campaign",
        pid,
        "created",
        caller.actor(),
        snapshot,
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// `GET /api/campaigns`.
#[debug_handler]
pub(super) async fn list_campaigns(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
) -> Result<Response> {
    let masked =
        crate::auth::aggregate_masked(&caller).map_err(crate::controllers::record_rejection)?;
    let rows = rows::campaigns(db::pool(&ctx)).await?;
    if masked {
        let masked_rows: Vec<serde_json::Value> = rows
            .iter()
            .map(|row| crate::auth::mask_json(serde_json::json!(row), &["cost_minor"]))
            .collect();
        return format::json(masked_rows);
    }
    format::json(rows)
}

/// `POST /api/campaigns/{pid}/status` — one lifecycle transition.
#[debug_handler]
pub(super) async fn campaign_status(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<StatusPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_token("to", tokens::CAMPAIGN_STATUSES, &payload.to);
    problems.finish()?;
    let mut txn = db::pool(&ctx).begin().await?;
    let campaign = rows::campaign_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    lifecycle::check(
        "campaign",
        lifecycle::CAMPAIGN,
        &campaign.status,
        &payload.to,
    )
    .map_err(|e| unprocessable(&e.to_string()))?;
    let from = campaign.status.clone();
    let name = campaign.name.clone();
    let row = sqlx::query_as!(
        campaigns::Model,
        "UPDATE campaigns SET status = $2 WHERE id = $1 RETURNING created_at, updated_at, id, pid, kind, name, status, cost_minor, currency, \
            segment_pid, recipients, delivered, opened, clicked, unsubscribed, deleted_at AS \
            \"deleted_at: DateTimeWithTimeZone\", subject, body, purpose, template_pid, \
            consent_jurisdiction, unknown_outcome",
        campaign.id,
        payload.to,
    )
    .fetch_one(&mut *txn)
    .await?;
    let kind = match payload.to.as_str() {
        "running" => "campaign_started",
        "completed" => "campaign_completed",
        _ => "campaign_status_changed",
    };
    Audit::record_on(
        &mut txn,
        "campaign",
        row.pid,
        kind,
        caller.actor(),
        Some(serde_json::json!({ "from": from })),
    )
    .await?;
    streaming::emit_in(
        &mut txn,
        "campaign",
        kind,
        &row.pid.to_string(),
        &name,
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(mask_campaign(&caller, &row)?)
}

/// `PUT /api/campaigns/{pid}/unknown-outcome` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UnknownOutcomePayload {
    /// `resend` or `do_not_resend` (CRM-T380).
    #[schemars(with = "campaigns::UnknownOutcome")]
    unknown_outcome: String,
}

/// `PUT /api/campaigns/{pid}/unknown-outcome` — change what a delivery whose outcome is unknown
/// gets (CRM-T380, CRM-T413), while the campaign can still send: a draft, scheduled or running
/// campaign. A running one's next batch follows the new rule. Audited with the rule before and after.
#[debug_handler]
pub(super) async fn campaign_unknown_outcome(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<UnknownOutcomePayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_token(
        "unknown_outcome",
        tokens::UNKNOWN_OUTCOMES,
        &payload.unknown_outcome,
    );
    problems.finish()?;
    let mut txn = db::pool(&ctx).begin().await?;
    let campaign = rows::campaign_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    if campaign.status == "completed" || campaign.status == "cancelled" {
        return Err(unprocessable(&format!(
            "campaign is {}: it sends nothing more, so its rule cannot change",
            campaign.status
        )));
    }
    let row = sqlx::query_as!(
        campaigns::Model,
        "UPDATE campaigns SET unknown_outcome = $2 WHERE id = $1 RETURNING created_at, updated_at, id, pid, kind, name, status, cost_minor, currency, \
            segment_pid, recipients, delivered, opened, clicked, unsubscribed, deleted_at AS \
            \"deleted_at: DateTimeWithTimeZone\", subject, body, purpose, template_pid, \
            consent_jurisdiction, unknown_outcome",
        campaign.id,
        payload.unknown_outcome,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "campaign",
        row.pid,
        "campaign_unknown_outcome_changed",
        caller.actor(),
        Some(serde_json::json!({
            "from": campaign.unknown_outcome,
            "to": row.unknown_outcome,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(mask_campaign(&caller, &row)?)
}

/// Serialise a campaign, masking `cost_minor` when the caller's aggregate reads are masked.
fn mask_campaign(caller: &MaybeAuthUser, row: &campaigns::Model) -> Result<serde_json::Value> {
    let mut body = serde_json::to_value(row).map_err(Error::wrap)?;
    if crate::auth::aggregate_masked(caller).unwrap_or(true) {
        body = crate::auth::mask_json(body, &["cost_minor"]);
    }
    Ok(body)
}

/// Contacts handled per `run` call when mail really leaves
/// (`CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_BATCH`, default 200): a send is network I/O inside a request, so
/// a long audience is walked in several calls, each resuming where the last
/// stopped.
pub(super) fn batch_size() -> i64 {
    crate::settings::current().mail_batch
}

/// What one `run` call did.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct RunOutcome {
    sent: u64,
    failed: u64,
    no_address: u64,
    suppressed: u64,
    /// Of the failed, those the provider may have taken and that are not sent again.
    unknown_not_resent: u64,
}

/// The body with the unsubscribe line every message ends with.
pub(super) fn with_unsubscribe(body: String, url: Option<&str>) -> String {
    match url {
        Some(url) => format!("{body}\n\n--\nTo stop receiving these emails: {url}\n"),
        None => body,
    }
}

/// The subject and text of a campaign's message for one contact: from its email template when it
/// has one (which carries its own unsubscribe link), else its own subject and body with the
/// generic unsubscribe footer. `None` when the template is gone.
async fn campaign_content(
    db: &mut PgConnection,
    campaign: &campaigns::Model,
    contact: &contacts::Model,
    unsubscribe_url: Option<&str>,
) -> Result<Option<CommercialMail>> {
    if let Some(template) = campaign.template_pid {
        return templates::content_for(db, template, contact, unsubscribe_url).await;
    }
    Ok(Some(CommercialMail {
        subject: campaign
            .subject
            .clone()
            .unwrap_or_else(|| campaign.name.clone()),
        text: with_unsubscribe(campaign.body.clone().or_empty(), unsubscribe_url),
        language: None,
    }))
}

/// Why a consented contact is still not mailed this time, if so.
pub(super) async fn skip_reason(
    conn: &mut PgConnection,
    contact: &contacts::Model,
    audience: &std::collections::HashSet<Uuid>,
) -> Result<Option<&'static str>> {
    match deliveries::suppression(&mut *conn, contact).await? {
        Some((reason, _)) if reason == crate::do_not_contact::REASON => {
            return Ok(Some("asked not to be contacted before an earlier erasure"));
        }
        Some(_) => return Ok(Some("mailbox suppressed after a bounce or complaint")),
        None => {}
    }
    if crate::models::employments::is_employee(&mut *conn, contact.pid).await? {
        return Ok(Some("an employee, by the worker service: marketing paused"));
    }
    if !audience.contains(&contact.pid) {
        return Ok(Some("no longer in the segment"));
    }
    Ok(None)
}

/// The batch shares its campaign, sender and starting audience. The consent profile
/// and organization date are live inputs to every final decision.
pub(super) struct Run<'a> {
    pub(super) campaign: &'a campaigns::Model,
    pub(super) sender: &'a mail::Sender,
    pub(super) audience: &'a std::collections::HashSet<Uuid>,
}

/// The claimed delivery's contact, when the message may go to them now (CRM-D6): they are still
/// here, the consent profile allows it, and nothing skips them. Otherwise the delivery is settled
/// as suppressed and there is none.
async fn eligible(
    conn: &mut PgConnection,
    run: &Run<'_>,
    item: &deliveries::Claimed,
    outcome: &mut RunOutcome,
    resolved_for: Option<&str>,
) -> Result<Option<(contacts::Model, super::MessageSettings)>> {
    let Run {
        campaign, audience, ..
    } = *run;
    // The audience was listed a moment ago and consent can change at any time,
    // so read the contact again immediately before sending (CRM-D6).
    // Keep the final recipient stable until the claim is marked handed off. The
    // caller opens this transaction only after the person service has answered.
    let contact = if resolved_for.is_some() {
        rows::contact_for_update(&mut *conn, item.contact_pid).await?
    } else {
        rows::contact(&mut *conn, item.contact_pid).await?
    };
    let Some(contact) = contact else {
        if settle(
            &mut *conn,
            item,
            Settlement::Suppressed,
            Some("contact is no longer available"),
        )
        .await?
        {
            outcome.suppressed = outcome.suppressed.tally(1);
        }
        return Ok(None);
    };
    if resolved_for.is_some_and(|person| person != contact.person_ref) {
        if settle(
            conn,
            item,
            Settlement::Transient,
            Some("transient: recipient changed"),
        )
        .await?
        {
            outcome.failed = outcome.failed.tally(1);
        }
        return Ok(None);
    }
    let decision = super::email_decision(
        conn,
        &contact,
        &campaign.purpose,
        campaign.consent_jurisdiction.as_deref(),
    )
    .await?;
    if !deliveries::note_claim_basis(&mut *conn, item, &decision.basis).await? {
        lost_claim(item);
        return Ok(None);
    }
    if !decision.sends {
        let why = "consent profile blocked the send at send time";
        if settle(&mut *conn, item, Settlement::Suppressed, Some(why)).await? {
            outcome.suppressed = outcome.suppressed.tally(1);
        }
        return Ok(None);
    }
    if let Some(reason) = skip_reason(&mut *conn, &contact, audience).await? {
        if settle(&mut *conn, item, Settlement::Suppressed, Some(reason)).await? {
            outcome.suppressed = outcome.suppressed.tally(1);
        }
        return Ok(None);
    }
    if let Some(field) = decision.missing {
        // A setting or profile changed after the request passed its preflight.
        let why = format!("transient: missing sender setting {field}");
        if settle(&mut *conn, item, Settlement::Transient, Some(&why)).await? {
            outcome.failed = outcome.failed.tally(1);
        }
        return Ok(None);
    }
    Ok(Some((contact, decision.settings)))
}

/// Whether the campaign is still `running` now. Read immediately before each hand-off, so a
/// cancellation (or a deletion) committed since the batch was claimed stops the next message
/// (CRM-T394).
async fn still_running(conn: &mut PgConnection, campaign_id: i32) -> Result<bool> {
    let status = sqlx::query_scalar!(
        "SELECT status FROM campaigns WHERE id = $1 AND deleted_at IS NULL",
        campaign_id,
    )
    .fetch_optional(conn)
    .await?;
    Ok(status.as_deref() == Some("running"))
}

/// Settle one claimed delivery: re-check consent against the live row,
/// resolve the address, hand the message to the sender, and record the result.
/// `false` when the campaign was no longer running at the hand-off: nothing was sent and the
/// claim is the caller's to release.
pub(super) async fn deliver_one(
    ctx: &AppContext,
    run: &Run<'_>,
    item: deliveries::Claimed,
    outcome: &mut RunOutcome,
) -> Result<bool> {
    let Run {
        campaign, sender, ..
    } = *run;
    let pool = db::pool(ctx);
    let mut conn = pool.acquire().await?;
    let Some((contact, _)) = eligible(&mut conn, run, &item, outcome, None).await? else {
        return Ok(true);
    };
    let (contact, message_id, provider_id) = if sender.needs_address() {
        // The lookup can take seconds. No connection is held through it, and what was decided
        // before it is decided again after it: consent can be withdrawn meanwhile (CRM-T365).
        drop(conn);
        let address = clients::look_up_address(&contact.person_ref).await;
        let mut txn = pool.begin().await?;
        let Some((contact, settings)) =
            eligible(&mut txn, run, &item, outcome, Some(&contact.person_ref)).await?
        else {
            txn.commit().await?;
            return Ok(true);
        };
        let address = match address {
            Ok(address) => address,
            Err(why) => {
                // No answer is not "no address": it is tried again (CRM-T426).
                let why = format!("transient: address lookup: {why}");
                if settle(&mut txn, &item, Settlement::Transient, Some(&why)).await? {
                    outcome.failed = outcome.failed.tally(1);
                }
                txn.commit().await?;
                return Ok(true);
            }
        };
        let Some(address) = address else {
            if settle(
                &mut txn,
                &item,
                Settlement::NoAddress,
                Some("no address on file"),
            )
            .await?
            {
                outcome.no_address = outcome.no_address.tally(1);
            }
            txn.commit().await?;
            return Ok(true);
        };
        if !still_running(&mut txn, campaign.id).await? {
            return Ok(false);
        }
        // The connection goes in, and is given back before the provider is called (CRM-T414).
        match send_mail(pool, txn, run, &contact, address, settings, &item, outcome).await? {
            Some((message_id, provider_id)) => (contact, message_id, provider_id),
            None => return Ok(true),
        }
    } else {
        if !still_running(&mut conn, campaign.id).await? {
            return Ok(false);
        }
        drop(conn);
        (contact, sender.new_message_id(), None)
    };
    // The delivery row and the touch activity commit together.
    let now: DateTimeWithTimeZone = crate::clock::now();
    let mut txn = pool.begin().await?;
    if !deliveries::settle_claim(&mut *txn, &item, Settlement::Sent, Some(&message_id), None)
        .await?
    {
        // A later run took the row up before this one settled it: that run records the outcome
        // and the touch, and this one records neither (CRM-T395).
        txn.rollback().await?;
        lost_claim(&item);
        return Ok(true);
    }
    if let Some(provider_id) = &provider_id {
        deliveries::note_provider_id(&mut *txn, item.id, provider_id).await?;
    }
    // `summary` is sealed: binding `EncryptedText` seals it (CRM-T41).
    sqlx::query!(
        "INSERT INTO activities (pid, subject_kind, subject_pid, kind, occurred_at, summary, \
         done) VALUES ($1, 'contact', $2, 'email', $3, $4, false)",
        Uuid::new_v4(),
        contact.pid,
        now,
        EncryptedText(format!("Campaign touch: {}", campaign.name)) as _,
    )
    .execute(&mut *txn)
    .await?;
    txn.commit().await?;
    outcome.sent = outcome.sent.tally(1);
    Ok(true)
}

/// Settle a claimed delivery as not sent. `false`, and a log line, when a later run holds the row.
async fn settle(
    conn: &mut PgConnection,
    item: &deliveries::Claimed,
    state: Settlement,
    why: Option<&str>,
) -> Result<bool> {
    let held = deliveries::settle_claim(conn, item, state, None, why).await?;
    if !held {
        lost_claim(item);
    }
    Ok(held)
}

/// A later run has taken this delivery up; this run leaves it alone.
fn lost_claim(item: &deliveries::Claimed) {
    tracing::warn!(
        delivery = item.id,
        attempt = item.attempt,
        "a later run holds this delivery; this run did not send or settle it"
    );
}

/// Render and hand one message to the sender at `address`. `None` when the delivery was settled
/// as not sent (no template, a send error); otherwise the message id and the provider's id for it.
/// No database connection is held while the provider is called, which can take as long as the
/// provider takes: the transaction commits first, and a failure is settled on a fresh one (CRM-T414).
#[expect(
    clippy::too_many_arguments,
    reason = "one send: the pool, its connection and the run's parts"
)]
async fn send_mail(
    pool: &sqlx::PgPool,
    mut txn: sqlx::Transaction<'_, sqlx::Postgres>,
    run: &Run<'_>,
    contact: &contacts::Model,
    address: String,
    settings: super::MessageSettings,
    item: &deliveries::Claimed,
    outcome: &mut RunOutcome,
) -> Result<Option<(String, Option<String>)>> {
    let Run {
        campaign, sender, ..
    } = *run;
    let unsubscribe_url = crate::unsubscribe::current().map(|u| u.url(contact.pid, campaign.pid));
    let Some(mut content) =
        // On the connection this send holds: a second one from the pool would wait on it.
        campaign_content(
            &mut txn,
            campaign,
            contact,
            unsubscribe_url.as_deref(),
        )
        .await?
    else {
        let why = "permanent: the email template is gone";
        if settle(&mut txn, item, Settlement::Permanent, Some(why)).await? {
            outcome.failed = outcome.failed.tally(1);
        }
        txn.commit().await?;
        return Ok(None);
    };
    content.finish(&settings.sender, &settings.rules);
    let message = mail::Message {
        to: address,
        to_name: contact.display_name.clone(),
        subject: content.subject,
        text: content.text,
        unsubscribe_url,
        message_id: sender.new_message_id(),
    };
    // The hand-off: only the live claim sends, and the row's clock starts again here, so a slow
    // address lookup does not leave the row looking abandoned (CRM-T395).
    if !deliveries::hold(&mut *txn, item, &message.message_id).await? {
        lost_claim(item);
        txn.commit().await?;
        return Ok(None);
    }
    txn.commit().await?;
    match sender.send(&message).await {
        Ok(provider_id) => Ok(Some((message.message_id, provider_id))),
        Err(error) => {
            let mut conn = pool.acquire().await?;
            let mut why = error.describe();
            // The provider may have the message (CRM-T426): a campaign that does not resend an
            // unknown outcome (CRM-T380) leaves it there; one that does tries it again.
            let given_up = matches!(error, mail::SendError::Unknown(_))
                && campaign.unknown_outcome == tokens::DEFAULT_UNKNOWN_OUTCOME;
            if given_up {
                why = format!("permanent: outcome {why}; the campaign does not resend");
            }
            let settlement = match error {
                mail::SendError::Transient(_) => Settlement::Transient,
                mail::SendError::Permanent(_) => Settlement::Permanent,
                mail::SendError::Unknown(_) if given_up => Settlement::UnknownFinal,
                mail::SendError::Unknown(_) => Settlement::Unknown,
            };
            if settle(&mut conn, item, settlement, Some(&why)).await? {
                outcome.failed = outcome.failed.tally(1);
                outcome.unknown_not_resent = outcome.unknown_not_resent.tally(u64::from(given_up));
            }
            Ok(None)
        }
    }
}

/// Why a campaign cannot be run now, if so.
pub(super) fn check_runnable(campaign: &campaigns::Model, sender: &mail::Sender) -> Result<()> {
    if campaign.status != "scheduled" && campaign.status != "running" {
        return Err(unprocessable(&format!(
            "campaign is {} — schedule it first",
            campaign.status
        )));
    }
    if campaign.segment_pid.is_none() {
        return Err(unprocessable("campaign has no segment"));
    }
    if sender.needs_address()
        && campaign.template_pid.is_none()
        && campaign
            .body
            .as_deref()
            .is_none_or(|body| body.trim().is_empty())
    {
        return Err(unprocessable("campaign has no body to send"));
    }
    Ok(())
}

/// Whether a send that waits for a person can be run again (CRM-T384): its campaign is still there
/// and can be run.
pub(crate) async fn check_release(conn: &mut PgConnection, args: &serde_json::Value) -> Result<()> {
    let args: CampaignSendArgs = serde_json::from_value(args.clone())
        .map_err(|_| unprocessable("the job names no campaign: clear it"))?;
    let campaign = rows::campaign(conn, args.campaign_pid)
        .await?
        .ok_or_else(|| unprocessable("the job's campaign no longer exists: clear the job"))?;
    check_runnable(&campaign, &mail::current())
}

pub(super) async fn audience_fixed(pool: &sqlx::PgPool, campaign_pid: Uuid) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        "SELECT audience_fixed FROM campaigns WHERE pid = $1 AND deleted_at IS NULL",
        campaign_pid
    )
    .fetch_one(pool)
    .await?)
}

/// Reject missing sender details before queuing. On a retry a new segment member
/// cannot impose a requirement on a campaign whose audience is already fixed.
async fn check_sender(pool: &sqlx::PgPool, campaign: &campaigns::Model) -> Result<()> {
    let profiles = crate::consent_profiles::load(&mut *pool.acquire().await?).await?;
    if !profiles.rows.iter().any(|row| {
        matches!(
            row.key.as_str(),
            "message.sender_identification" | "message.postal_address"
        )
    }) {
        return Ok(());
    }
    let (calendar, sender) = crate::controllers::organization::mail_settings(pool).await?;
    let day = crate::rules::periods::today_in(crate::clock::now(), &calendar.zone);
    let segment_pid = campaign
        .segment_pid
        .ok_or_else(|| unprocessable("campaign has no segment"))?;
    let segment = rows::segment(pool, segment_pid)
        .await?
        .ok_or(Error::NotFound)?;
    let due = if audience_fixed(pool, campaign.pid).await? {
        Some(
            deliveries::due(pool, campaign.pid, i64::from(i32::MAX))
                .await?
                .into_iter()
                .map(|row| row.contact_pid)
                .collect::<Vec<_>>(),
        )
    } else {
        None
    };
    let audience = super::segment::evaluate_selected(
        pool,
        &segment,
        &campaign.purpose,
        campaign.consent_jurisdiction.as_deref(),
        due.as_deref(),
    )
    .await?;
    let mut checked = std::collections::HashSet::new();
    for contact in &audience {
        let code = crate::rules::consent_regime::applicable_code(
            contact.consent_jurisdiction.as_deref(),
            campaign.consent_jurisdiction.as_deref(),
        );
        if checked.insert(code)
            && let Some(field) = sender.missing(&profiles.message_rules(code, day))
        {
            return Err(super::missing_sender(field));
        }
    }
    Ok(())
}

/// `POST /api/campaigns/{pid}/run` — send the campaign (CRM-R8, CRM-T39).
///
/// The default sender is **simulated**: the whole audience is handled inside
/// the request and the engagement counters are the deterministic demo values.
/// With a real sender (`CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE=smtp`) the call checks the campaign,
/// marks it `running`, and hands the sending to [`CampaignSendWorker`] (a
/// background job when `workers.mode` is `BackgroundQueue`, inline otherwise),
/// answering `202` while it is still running. A re-run sends only what is not
/// yet sent, so a contact is never mailed twice, and resumes a campaign that
/// stalled on transient failures.
#[debug_handler]
pub(super) async fn run_campaign(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let campaign = find_campaign(pool, pid).await?;
    let sender = mail::current();
    check_runnable(&campaign, &sender)?;
    check_sender(pool, &campaign).await?;
    if !sender.needs_address() {
        let (row, _) = run_batch(&ctx, campaign.pid, caller.actor()).await?;
        return format::json(mask_campaign(&caller, &row)?);
    }
    let args = CampaignSendArgs {
        campaign_pid: campaign.pid,
        actor: caller.actor().map(ToString::to_string),
    };
    // The request answers for itself (CRM-T412): a queued job runs in another process, whose
    // batches are audited there, so without this row the request that asked for the send leaves
    // none, and a job lost before it runs leaves no trace of who asked. On the queue the job and
    // the row are written in one transaction, so neither is kept without the other. In the other
    // worker modes the job runs in this process (inline in the test mode, whose batches have
    // audited by the time the row follows them).
    // In those modes the job runs before the transaction opens: run inline it needs a connection
    // of its own, and the test pool has only one.
    let (mut txn, job) = if ctx.config.workers == axa::worker::WorkerMode::BackgroundQueue {
        let mut txn = pool.begin().await?;
        let job = axa::queue::enqueue_on::<CampaignSendWorker, _, _>(&mut *txn, &args).await?;
        (txn, job)
    } else {
        let job = CampaignSendWorker::perform_later(&ctx, args).await?;
        (pool.begin().await?, job)
    };
    Audit::record_on(
        &mut txn,
        "campaign",
        campaign.pid,
        "campaign_run_requested",
        caller.actor(),
        Some(serde_json::json!({ "job": job })),
    )
    .await?;
    txn.commit().await?;
    let row = find_campaign(pool, campaign.pid).await?;
    // Queued (still `scheduled`) or running: the work is not finished.
    let status = if row.status == "completed" {
        axum::http::StatusCode::OK
    } else {
        axum::http::StatusCode::ACCEPTED
    };
    Ok(axum::response::IntoResponse::into_response((
        status,
        axum::Json(mask_campaign(&caller, &row)?),
    )))
}

/// The job that sends a campaign.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CampaignSendArgs {
    /// The campaign to send.
    pub campaign_pid: Uuid,
    /// Who asked, for the audit trail.
    pub actor: Option<String>,
}

/// Sends a campaign batch by batch while it is running and deliveries not yet tried remain
/// (CRM-T396). Deliveries that failed, had no address or were suppressed wait for a later `run`:
/// when only those are left the job stops, leaving the campaign `running` if a failure can still
/// be retried. A campaign cancelled meanwhile stops the job at the next hand-off (CRM-T394).
pub struct CampaignSendWorker {
    ctx: AppContext,
}

#[async_trait]
impl BackgroundWorker<CampaignSendArgs> for CampaignSendWorker {
    fn build(ctx: &AppContext) -> Self {
        Self { ctx: ctx.clone() }
    }

    async fn perform(&self, args: CampaignSendArgs) -> Result<()> {
        loop {
            let (_, more) = run_batch(&self.ctx, args.campaign_pid, args.actor.as_deref()).await?;
            if !more {
                return Ok(());
            }
        }
    }
}

/// Move a `scheduled` campaign to `running` for its run, audited in the same transaction. When
/// someone else moved it first the live row is returned, if it can still be run.
async fn start(
    pool: &sqlx::PgPool,
    campaign: &campaigns::Model,
    sender: &mail::Sender,
    actor: Option<&str>,
) -> Result<campaigns::Model> {
    let campaign_pid = campaign.pid;
    // Only from `scheduled`: a cancellation committed since the read above stands (CRM-T394).
    // Audited as the status endpoint audits a start, which is what the executive pack counts
    // (CRM-T417).
    let mut txn = pool.begin().await?;
    let started = sqlx::query_as!(
        campaigns::Model,
        "UPDATE campaigns SET status = 'running' WHERE id = $1 AND status = 'scheduled' \
        AND deleted_at IS NULL RETURNING created_at, updated_at, id, pid, kind, name, status, cost_minor, currency, \
        segment_pid, recipients, delivered, opened, clicked, unsubscribed, deleted_at AS \
        \"deleted_at: DateTimeWithTimeZone\", subject, body, purpose, template_pid, \
        consent_jurisdiction, unknown_outcome",
        campaign.id,
    )
    .fetch_optional(&mut *txn)
    .await?;
    if started.is_some() {
        Audit::record_on(
            &mut txn,
            "campaign",
            campaign_pid,
            "campaign_started",
            actor,
            Some(serde_json::json!({ "from": "scheduled", "via": "run" })),
        )
        .await?;
    }
    txn.commit().await?;
    if let Some(row) = started {
        return Ok(row);
    }
    // Someone else moved it: another worker started it, or an operator cancelled it.
    let live = find_campaign(pool, campaign_pid).await?;
    check_runnable(&live, sender)?;
    Ok(live)
}

/// One batch of a campaign: list the segment (consent is structural in the
/// evaluator, CRM-D6), at the first run record a delivery row per contact, list a batch of those
/// due, and for each in turn claim it, re-check consent, resolve the address and
/// send through the configured [`mail::Sender`]. Returns the campaign row and
/// whether another batch should follow now: the campaign is still running, this batch had
/// something due, and deliveries not yet tried remain.
pub(super) async fn run_batch(
    ctx: &AppContext,
    campaign_pid: Uuid,
    actor: Option<&str>,
) -> Result<(campaigns::Model, bool)> {
    let pool = db::pool(ctx);
    let campaign = find_campaign(pool, campaign_pid).await?;
    let sender = mail::current();
    check_runnable(&campaign, &sender)?;
    let segment_pid = campaign
        .segment_pid
        .ok_or_else(|| unprocessable("campaign has no segment"))?;
    let segment = rows::segment(pool, segment_pid)
        .await?
        .ok_or(Error::NotFound)?;
    if !audience_fixed(pool, campaign_pid).await? {
        let matches = evaluate_segment(
            pool,
            &segment,
            &campaign.purpose,
            campaign.consent_jurisdiction.as_deref(),
        )
        .await?;
        let pids: Vec<_> = matches.into_iter().map(|c| c.pid).collect();
        deliveries::fix_audience(pool, campaign.pid, &pids).await?;
    }

    let campaign_pid = campaign.pid;
    let campaign = if campaign.status == "scheduled" {
        start(pool, &campaign, &sender, actor).await?
    } else {
        campaign
    };

    let limit = if sender.needs_address() {
        batch_size()
    } else {
        i64::from(i32::MAX)
    };
    let unknown_not_resent = settle_unknown(pool, campaign_pid).await?;
    let due = deliveries::due(pool, campaign_pid, limit).await?;
    // Keep the live segment check, without reading unrelated contacts on every batch.
    let pids: Vec<_> = due.iter().map(|row| row.contact_pid).collect();
    let audience_pids = super::segment::evaluate_selected(
        pool,
        &segment,
        &campaign.purpose,
        campaign.consent_jurisdiction.as_deref(),
        Some(&pids),
    )
    .await?
    .into_iter()
    .map(|c| c.pid)
    .collect();
    let mut outcome = RunOutcome::default();
    let run = Run {
        campaign: &campaign,
        sender: &sender,
        audience: &audience_pids,
    };
    let any_due = !due.is_empty();
    let mut stopped = false;
    for row in due {
        // Claimed at its turn, so this run holds one row at a time (CRM-T395).
        let Some(item) = deliveries::claim(pool, campaign_pid, row).await? else {
            continue;
        };
        if !deliver_one(ctx, &run, item, &mut outcome).await? {
            // The campaign stopped running: nothing more is handed off, and the claim goes back
            // as it was (CRM-T394).
            deliveries::release(pool, &item).await?;
            stopped = true;
            break;
        }
    }

    let mut txn = pool.begin().await?;
    let live = rows::campaign_for_update(&mut *txn, campaign_pid)
        .await?
        .ok_or(Error::NotFound)?;
    let remaining = deliveries::retriable(&mut *txn, campaign_pid).await?;
    if sender.needs_address() {
        Audit::record_on(
            &mut txn,
            "campaign",
            campaign_pid,
            "campaign_run",
            actor,
            Some(serde_json::json!({
                "sent": outcome.sent, "failed": outcome.failed,
                "no_address": outcome.no_address, "suppressed": outcome.suppressed,
                "remaining": remaining,
                "unknown_not_resent": unknown_not_resent.tally(outcome.unknown_not_resent),
            })),
        )
        .await?;
    }
    let row = close_batch(&mut txn, live, remaining == 0, &sender, actor).await?;
    txn.commit().await?;
    let more = !stopped
        && any_due
        && row.status == "running"
        && deliveries::pending(pool, campaign_pid).await? > 0;
    Ok((row, more))
}

/// Settle, before a batch is listed, the deliveries whose outcome is unknown when the campaign does not
/// resend them (CRM-T380). Returns how many; a warning names them.
async fn settle_unknown(pool: &sqlx::PgPool, campaign_pid: Uuid) -> Result<u64> {
    let given_up = deliveries::give_up_unknown(pool, campaign_pid).await?;
    if given_up > 0 {
        tracing::warn!(
            campaign = %campaign_pid,
            deliveries = given_up,
            "deliveries with an unknown outcome recorded as failed, not sent again"
        );
    }
    Ok(given_up)
}

/// The closing update of one batch: the recipients so far and, when nothing is left to send and
/// the campaign is still `running`, the campaign completed, audited and announced. The row is
/// locked first, as the status endpoint locks it, so a cancellation is either seen here or waits
/// for this transaction and is then refused as a move from `completed` (CRM-T394).
async fn close_batch(
    txn: &mut PgConnection,
    campaign: campaigns::Model,
    done: bool,
    sender: &mail::Sender,
    actor: Option<&str>,
) -> Result<campaigns::Model> {
    // The caller locked the campaign before reading the remaining work. A late batch
    // cannot replace the counters or the completion audit of a finished campaign.
    if campaign.status == "completed" {
        return Ok(campaign);
    }
    let (campaign_pid, name) = (campaign.pid, &campaign.name);
    let counts = deliveries::summary(&mut *txn, campaign_pid).await?;
    let recipients = i32::try_from(counts.get("sent").copied().unwrap_or(0)).unwrap_or(i32::MAX);
    let done = done && campaign.status == "running";
    let simulated = done && sender.is_simulated();
    // A simulated run reports three fifths opened and a quarter clicked.
    let (opened, clicked) = recipients
        .checked_mul(3)
        .and_then(|n| n.checked_div(5))
        .zip(recipients.checked_div(4))
        .or_overflow("campaign_engagement")?;
    let row = sqlx::query_as!(
        campaigns::Model,
        "UPDATE campaigns SET recipients = $2, \
            status = CASE WHEN $3 THEN 'completed' ELSE status END, \
            delivered = CASE WHEN $4 THEN $2 ELSE delivered END, \
            opened = CASE WHEN $4 THEN $5 ELSE opened END, \
            clicked = CASE WHEN $4 THEN $6 ELSE clicked END \
            WHERE id = $1 RETURNING created_at, updated_at, id, pid, kind, name, status, cost_minor, currency, \
            segment_pid, recipients, delivered, opened, clicked, unsubscribed, deleted_at AS \
            \"deleted_at: DateTimeWithTimeZone\", subject, body, purpose, template_pid, \
            consent_jurisdiction, unknown_outcome",
        campaign.id,
        recipients,
        done,
        simulated,
        opened,
        clicked,
    )
    .fetch_one(&mut *txn)
    .await?;
    if done {
        Audit::record_on(
            &mut *txn,
            "campaign",
            campaign_pid,
            "campaign_completed",
            actor,
            Some(serde_json::json!({ "recipients": recipients })),
        )
        .await?;
        streaming::emit_in(
            &mut *txn,
            "campaign",
            "campaign_completed",
            &campaign_pid.to_string(),
            name,
            actor,
            None,
        )
        .await?;
    }
    Ok(row)
}

/// `GET /api/campaigns/{pid}/deliveries`: the send, counted by state.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct Deliveries {
    campaign_pid: Uuid,
    total: i64,
    /// Rows a further run could still send.
    remaining: i64,
    by_state: std::collections::BTreeMap<String, i64>,
}

/// `GET /api/campaigns/{pid}/funnel`: leads, won revenue and ROI. Revenue and ROI are `null` when masked.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct CampaignFunnel {
    /// The campaign; its cost is `null` when masked.
    #[schemars(with = "campaigns::Model")]
    campaign: serde_json::Value,
    leads: usize,
    won_deals: usize,
    /// Won revenue in the campaign's own currency.
    won_revenue_minor: Option<i64>,
    /// Won revenue in other currencies, never summed in.
    won_revenue_other_currencies: Option<std::collections::BTreeMap<String, i64>>,
    roi: Option<analytics::Ratio>,
    /// With `convert=true`: the day whose exchange rates were used (CRM-R52); `null` with
    /// `rate_basis`, where each deal has its own.
    rate_date: Option<crate::time::Date>,
    /// `close_day` when each deal was converted at the rate of the day it closed (CRM-R86).
    rate_basis: Option<String>,
    /// When deals were converted at the rate of the day they closed: the organization's IANA
    /// zone, whose days decided that day (CRM-R117); `null` otherwise.
    rate_day_zone: Option<String>,
    /// With `convert=true`: the rate used for each currency that was converted.
    rates: Vec<crate::controllers::fx_rates::RateUsed>,
    /// With `convert=true`: revenue that had no rate in force and stays out of the figures.
    unconverted: Vec<crate::controllers::fx_rates::Unconverted>,
}

/// What `GET /api/campaigns/{pid}/funnel` may be asked.
#[derive(Debug, Deserialize)]
pub(super) struct FunnelQuery {
    /// Convert revenue won in other currencies into the campaign's currency (CRM-R52).
    convert: Option<bool>,
    /// The day whose exchange rates are used (today when absent); only with `convert=true`.
    rate_date: Option<crate::time::Date>,
    /// `close_day`: convert each deal at the rate of the day it closed (CRM-R86); only with
    /// `convert=true`, and not with `rate_date`.
    rate_basis: Option<String>,
}

/// `GET /api/campaigns/{pid}/deliveries` — how a send is going: rows per state
/// and how many a further `run` could still send. Counts only; no addresses.
#[debug_handler]
pub(super) async fn campaign_deliveries(
    State(ctx): State<AppContext>,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let campaign = find_campaign(pool, pid).await?;
    let by_state = deliveries::summary(pool, campaign.pid).await?;
    let total = by_state
        .values()
        .try_fold(0_i64, |sum, n| sum.checked_add(*n))
        .or_overflow("deliveries_total")?;
    let remaining = deliveries::retriable(pool, campaign.pid).await?;
    format::json(Deliveries {
        campaign_pid: campaign.pid,
        total,
        remaining,
        by_state,
    })
}

/// `GET /api/contacts/{pid}/email-suppression` — whether the contact's mailbox
/// is suppressed after a hard bounce or complaint, or the person was erased after asking not to be
/// contacted (CRM-T379), and why. Audited read.
#[debug_handler]
pub(super) async fn email_suppression(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let contact = rows::contact(pool, pid).await?.ok_or(Error::NotFound)?;
    crate::auth::authorize_record(
        &caller,
        authentication_verifier::Action::Read,
        &crate::auth::contact_resource_attrs(&contact),
    )
    .map_err(crate::controllers::record_rejection)?;
    let found = deliveries::suppression(&mut *pool.acquire().await?, &contact).await?;
    Audit::record_read_on(
        pool,
        "contact",
        contact.pid,
        "email_suppression_read",
        caller.actor(),
        None,
    )
    .await?;
    format::json(serde_json::json!({
        "suppressed": found.is_some(),
        "reason": found.as_ref().map(|f| f.0.clone()),
        "since": found.map(|f| f.1),
    }))
}

/// `DELETE /api/contacts/{pid}/email-suppression` — lift a suppression, for
/// example after the person confirms a corrected address. It does not restore
/// marketing consent: a contact who complained stays withdrawn until they
/// grant it again. Audited; `404` when the contact is not suppressed.
#[debug_handler]
pub(super) async fn clear_email_suppression(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let contact = rows::contact(pool, pid).await?.ok_or(Error::NotFound)?;
    crate::auth::authorize_record(
        &caller,
        authentication_verifier::Action::Delete,
        &crate::auth::contact_resource_attrs(&contact),
    )
    .map_err(crate::controllers::record_rejection)?;
    let mut txn = pool.begin().await?;
    let removed = deliveries::unsuppress(&mut txn, &contact).await?;
    if !removed {
        return Err(Error::NotFound);
    }
    Audit::record_on(
        &mut txn,
        "contact",
        contact.pid,
        "email_suppression_cleared",
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::empty_json()
}

/// `GET /api/campaigns/{pid}/funnel` — the funnel + ROI (CRM-R8):
/// recipients → delivered → opened → clicked → leads → won revenue;
/// ROI reports `null` on a zero cost, with absolutes alongside.
#[debug_handler]
#[expect(
    clippy::too_many_lines,
    reason = "one handler: read, convert (two ways) and answer"
)]
pub(super) async fn campaign_funnel(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    axa::extract::Query(query): axa::extract::Query<FunnelQuery>,
) -> Result<Response> {
    let convert = query.convert.unwrap_or(false);
    let mut problems = Problems::new();
    if !convert && query.rate_date.is_some() {
        problems.push_field("rate_date", "needs convert=true");
    }
    if let Some(basis) = &query.rate_basis {
        if !convert {
            problems.push_field("rate_basis", "needs convert=true");
        } else if basis != "close_day" {
            problems.push_field("rate_basis", "only close_day");
        } else if query.rate_date.is_some() {
            problems.push_field(
                "rate_date",
                "not with rate_basis: each deal has its own day",
            );
        }
    }
    problems.finish()?;
    let masked =
        crate::auth::aggregate_masked(&caller).map_err(crate::controllers::record_rejection)?;
    let pool = db::pool(&ctx);
    let campaign = find_campaign(pool, pid).await?;
    // A lead the caller may not read is left out (CRM-T444).
    let leads = sqlx::query!(
        "SELECT owner_ref, status, source, COUNT(*) AS \"n!\" FROM leads \
         WHERE campaign_pid = $1 AND deleted_at IS NULL GROUP BY owner_ref, status, source",
        campaign.pid,
    )
    .fetch_all(pool)
    .await?
    .iter()
    .filter(|l| crate::auth::may_read_lead(&caller, l.owner_ref.as_deref(), &l.status, &l.source))
    .try_fold(0_i64, |sum, l| sum.checked_add(l.n))
    .or_overflow("campaign_leads")?;
    // A deal the caller may not read is left out (CRM-T321).
    let attributed_deals = crate::auth::readable_deal_rows(
        &caller,
        rows::won_deals_of_campaign(pool, campaign.pid).await?,
    );
    // Won revenue in the campaign's currency only (per-currency
    // honesty: other currencies are listed, never summed in).
    let mut same_currency_revenue: i64 = 0;
    let mut other_currency: std::collections::BTreeMap<String, i64> =
        std::collections::BTreeMap::new();
    for deal in &attributed_deals {
        if deal.currency.eq_ignore_ascii_case(&campaign.currency) {
            same_currency_revenue = same_currency_revenue
                .checked_add(deal.amount_minor)
                .or_overflow("same_currency_revenue")?;
        } else {
            let slot = other_currency.entry(deal.currency.clone()).or_insert(0);
            *slot = slot
                .checked_add(deal.amount_minor)
                .or_overflow("other_currency_revenue")?;
        }
    }
    // With `convert=true`, revenue in other currencies is converted into the campaign's currency
    // (once per currency) and counts toward ROI; what has no rate stays listed apart.
    let mut conversion = None;
    let mut dated = None;
    let mut rate_day_zone = None;
    if convert && query.rate_basis.is_some() && !other_currency.is_empty() {
        // Each deal at the rate of the day it closed, rounded once per deal (CRM-R86); what had
        // no rate on its day is all that stays listed apart. The day is the organization's
        // (CRM-T181).
        let calendar = crate::controllers::organization::periods(crate::db::pool(&ctx)).await?;
        rate_day_zone = Some(crate::rules::periods::zone_name(&calendar.zone).to_string());
        let foreign: Vec<(crate::time::Date, String, i64)> = attributed_deals
            .iter()
            .filter(|deal| !deal.currency.eq_ignore_ascii_case(&campaign.currency))
            .map(|deal| {
                (
                    crate::rules::periods::day_of(
                        deal.closed_at.unwrap_or(deal.updated_at),
                        &calendar,
                    ),
                    deal.currency.clone(),
                    deal.amount_minor,
                )
            })
            .collect();
        let (total, rates, unconverted) =
            crate::controllers::fx_rates::convert_dated(&ctx, &campaign.currency, &foreign).await?;
        same_currency_revenue = same_currency_revenue
            .checked_add(total)
            .or_overflow("same_currency_revenue")?;
        other_currency = unconverted
            .iter()
            .map(|u| (u.currency.clone(), u.amount_minor))
            .collect();
        dated = Some((rates, unconverted));
    } else if convert && !other_currency.is_empty() {
        let sums: Vec<(String, String, i64)> = other_currency
            .iter()
            .map(|(currency, amount)| ("revenue".to_string(), currency.clone(), *amount))
            .collect();
        let done = crate::controllers::fx_rates::convert_sums(
            &ctx,
            &campaign.currency,
            query.rate_date,
            "rate_date",
            &sums,
        )
        .await?;
        let converted = done.rows.first().map_or(0, |row| row.1);
        same_currency_revenue = same_currency_revenue
            .checked_add(converted)
            .or_overflow("same_currency_revenue")?;
        let left: std::collections::BTreeSet<&str> = done
            .unconverted
            .iter()
            .map(|u| u.currency.as_str())
            .collect();
        other_currency.retain(|currency, _| left.contains(currency.as_str()));
        conversion = Some(done);
    }
    let (rate_date, rates, unconverted) = match conversion {
        _ if query.rate_basis.is_some() => {
            // `dated` is made whenever a rate basis is asked for; its absence is a mistake here.
            let (rates, unconverted) =
                dated.ok_or_else(|| Error::string("the rate-basis conversion was not made"))?;
            (None, rates, unconverted)
        }
        Some(done) => (Some(done.rate_date), done.rates, done.unconverted),
        None if convert => (
            Some(match query.rate_date {
                Some(day) => day,
                // The exchange-rate "today" is the organization's (CRM-T171, CRM-T179).
                None => {
                    crate::controllers::organization::organization_today(crate::db::pool(&ctx))
                        .await?
                }
            }),
            Vec::new(),
            Vec::new(),
        ),
        None => (None, Vec::new(), Vec::new()),
    };
    let roi =
        analytics::roi(same_currency_revenue, campaign.cost_minor).or_overflow("campaign_roi")?;
    // Cost, revenue and ROI are commercial and masked; counts and structure stay.
    let mut campaign = serde_json::json!(campaign);
    if masked {
        campaign = crate::auth::mask_json(campaign, &["cost_minor"]);
    }
    format::json(CampaignFunnel {
        campaign,
        leads: usize::try_from(leads).ok().or_overflow("leads")?,
        won_deals: attributed_deals.len(),
        won_revenue_minor: (!masked).then_some(same_currency_revenue),
        won_revenue_other_currencies: (!masked).then_some(other_currency),
        roi: (!masked).then_some(roi),
        rate_date,
        rate_basis: query.rate_basis.clone(),
        rate_day_zone: rate_day_zone.filter(|_| !masked),
        rates: if masked { Vec::new() } else { rates },
        unconverted: if masked { Vec::new() } else { unconverted },
    })
}

#[cfg(test)]
mod tests {
    use axa::worker::BackgroundWorker as _;

    use super::CampaignSendWorker;

    /// A campaign send lost with its worker waits for a person: running it again can mail
    /// someone twice (CRM-T380).
    #[test]
    fn a_lost_campaign_send_is_not_repeated_by_itself() {
        assert!(!CampaignSendWorker::safe_to_repeat());
    }
}
