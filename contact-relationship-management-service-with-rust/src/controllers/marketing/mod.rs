//! Marketing automation (CRM-R6–R9): consent (send-path law),
//! segments with preview, campaigns with the simulated send, and
//! nurture sequences with the idempotent advance sweep.
//!
//! The send paths re-check consent **at send time** (CRM-D6); the
//! advance sweep is idempotent per (enrolment, step) (CRM-D8) — in
//! v1 it runs via `POST /api/nurture/advance` (and the seed/demo
//! flow); a periodic `bg_pg` worker is the roadmap seam.

use axa::prelude::*;
use serde::Deserialize;
use uuid::Uuid;

use super::{PidRef, StatusPayload, unprocessable};
use crate::auth::MaybeAuthUser;
use crate::clients;
use crate::mail;
use crate::metrics::Metrics;
use crate::models::_entities::{
    campaigns, consent_events, contacts, nurture_enrollments, nurture_sequences, nurture_steps,
    segments,
};
use crate::models::audit_logs::Model as Audit;
use crate::models::deliveries;
use crate::rules::{analytics, lifecycle, segment as segment_rules, tokens};
use crate::streaming;
use crate::validation::Problems;

pub(crate) mod campaign;
pub(crate) mod consent;
pub(crate) mod nurture;
mod public;
pub(crate) mod segment;

pub use campaign::*;
use consent::{
    apply_consent_in, consent_history, consent_purposes, preferences_link, record_consent,
    request_consent,
};
use nurture::{advance_nurture, create_sequence, enroll, list_sequences};
use public::{
    confirm_page_get, confirm_post, email_webhook, preferences_page_get, preferences_post,
    provider_webhook, unsubscribe_page_get, unsubscribe_post,
};
use segment::{create_segment, evaluate_segment, list_segments, preview_segment};

/// A send's creation audit includes its fallback code.
async fn send_jurisdiction(
    txn: &mut sqlx::PgConnection,
    caller: &MaybeAuthUser,
    code: Option<&str>,
) -> Result<Option<serde_json::Value>> {
    let Some(code) = code else { return Ok(None) };
    authorize_jurisdiction(txn, caller, Some(code), None).await?;
    Ok(Some(serde_json::json!({"consent_jurisdiction": code})))
}

/// Check before consulting the register, including when mapping a CSV column.
pub(super) fn require_jurisdiction_permission(
    caller: &MaybeAuthUser,
    contact: Option<&contacts::Model>,
) -> Result<()> {
    let resource = contact.map_or_default(crate::auth::contact_resource_attrs);
    crate::auth::authorize_record(
        caller,
        authentication_verifier::Action::Destructive,
        &resource,
    )
    .map_err(crate::controllers::record_rejection)?;
    Ok(())
}

/// Check permission even when clearing a contact's code. Keep a new code
/// registered until the record and its audit row commit.
pub(super) async fn authorize_jurisdiction(
    txn: &mut sqlx::PgConnection,
    caller: &MaybeAuthUser,
    code: Option<&str>,
    contact: Option<&contacts::Model>,
) -> Result<()> {
    require_jurisdiction_permission(caller, contact)?;
    let Some(code) = code else { return Ok(()) };
    if !crate::rules::consent_regime::valid_code(code)
        || sqlx::query_scalar!(
            "SELECT code FROM consent_jurisdictions WHERE code = $1 FOR KEY SHARE",
            code,
        )
        .fetch_optional(txn)
        .await?
        .is_none()
    {
        let mut problems = Problems::new();
        problems.push_field(
            "consent_jurisdiction",
            "consent_jurisdiction must be a registered jurisdiction code",
        );
        return problems.finish();
    }
    Ok(())
}

struct MessageSettings {
    sender: crate::rules::templates::SenderDetails,
    rules: crate::rules::consent_regime::MessageRules,
}

struct EmailDecision {
    sends: bool,
    basis: serde_json::Value,
    settings: MessageSettings,
    missing: Option<&'static str>,
}

fn missing_sender(field: &str) -> Error {
    unprocessable(&format!(
        "the applicable message profile requires {field} in organization settings"
    ))
}

/// Decide and record both kinds of marketing email against the same calendar and clock.
async fn email_decision(
    db: &mut sqlx::PgConnection,
    contact: &contacts::Model,
    purpose: &str,
    send_code: Option<&str>,
) -> Result<EmailDecision> {
    use crate::rules::{consent_regime::SEND_CHANNEL, periods};
    let profiles = crate::consent_profiles::load(db).await?;
    let (calendar, sender) = super::organization::mail_settings(&mut *db).await?;
    let now = crate::clock::now();
    let day = periods::today_in(now, &calendar.zone);
    let decision = crate::consent_profiles::decide(
        db,
        &profiles,
        contact,
        purpose,
        SEND_CHANNEL,
        send_code,
        now,
        day,
    )
    .await?;
    let mut basis = decision
        .record()
        .map_err(|_| Error::string("the consent basis could not be recorded"))?;
    let fields = basis
        .as_object_mut()
        .ok_or_else(|| Error::string("the consent basis must be an object"))?;
    fields.insert("purpose".into(), purpose.into());
    fields.insert("channel".into(), SEND_CHANNEL.into());
    fields.insert(
        "time_zone".into(),
        periods::zone_name(&calendar.zone).into(),
    );
    fields.insert("as_of".into(), day.to_string().into());
    let rules = profiles.message_rules(decision.code.as_deref(), day);
    let missing = sender.missing(&rules);
    if rules != crate::rules::consent_regime::MessageRules::default() {
        fields.insert("message_rules".into(), serde_json::json!(rules));
    }
    if let Some(field) = missing {
        fields.insert("missing_sender_setting".into(), field.into());
    }
    Ok(EmailDecision {
        sends: decision.sends(),
        basis,
        settings: MessageSettings { sender, rules },
        missing,
    })
}

/// The public unsubscribe routes (outside `/api`; see `auth::is_public_path`).
pub fn public_routes() -> Routes {
    Routes::new()
        .add("/unsubscribe/{token}", get(unsubscribe_page_get))
        .add("/unsubscribe/{token}", post(unsubscribe_post))
        .add("/confirm/{token}", get(confirm_page_get))
        .add("/confirm/{token}", post(confirm_post))
        .add("/preferences/{token}", get(preferences_page_get))
        .add("/preferences/{token}", post(preferences_post))
        .add("/webhooks/email", post(email_webhook))
        .add("/webhooks/email/{provider}", post(provider_webhook))
}

/// The marketing routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/contacts/{pid}/consent", post(record_consent))
        .add("/contacts/{pid}/consent", get(consent_history))
        .add("/contacts/{pid}/consents", get(consent_purposes))
        .add("/contacts/{pid}/consent/request", post(request_consent))
        .add("/contacts/{pid}/preferences-link", post(preferences_link))
        .add("/contacts/{pid}/email-suppression", get(email_suppression))
        .add(
            "/contacts/{pid}/email-suppression",
            delete(clear_email_suppression),
        )
        .add("/segments", post(create_segment))
        .add("/segments", get(list_segments))
        .add("/segments/{pid}/preview", get(preview_segment))
        .add("/campaigns", post(create_campaign))
        .add("/campaigns", get(list_campaigns))
        .add("/campaigns/{pid}/status", post(campaign_status))
        .add(
            "/campaigns/{pid}/unknown-outcome",
            put(campaign_unknown_outcome),
        )
        .add("/campaigns/{pid}/run", post(run_campaign))
        .add("/campaigns/{pid}/deliveries", get(campaign_deliveries))
        .add("/campaigns/{pid}/funnel", get(campaign_funnel))
        .add("/nurture-sequences", post(create_sequence))
        .add("/nurture-sequences", get(list_sequences))
        .add("/nurture-sequences/{pid}/enrollments", post(enroll))
        .add("/nurture/advance", post(advance_nurture))
}
