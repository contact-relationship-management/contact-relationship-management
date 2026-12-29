//! Consent: the send-path law (CRM-R6). Recording it, its history, and the shared checks.

use super::{
    AppContext, Audit, Deserialize, Error, MaybeAuthUser, Problems, Response, Result, State, Uuid,
    consent_events, contacts, debug_handler, format, streaming, tokens, unprocessable,
};
use crate::arith::OrOverflow;
use axa::extract::Query;
use sqlx::{PgConnection, PgPool};

use crate::controllers::PidPath;
use crate::db;
use crate::json::Json;
use crate::models::rows;

/// The live contact `pid`, or `404`.
async fn find_contact(pool: &PgPool, pid: Uuid) -> Result<contacts::Model> {
    rows::contact(pool, pid).await?.ok_or(Error::NotFound)
}

/// `POST /api/contacts/{pid}/consent` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConsentPayload {
    action: String,
    source: String,
    /// Consent purpose key (`marketing` when absent).
    purpose: Option<String>,
    /// Channel (`email` when absent): `email`, `sms`, `phone`, or `post`.
    channel: Option<String>,
}

/// `POST /api/contacts/{pid}/consent/request` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConsentRequestPayload {
    /// What is being asked for.
    purpose: String,
    /// Where the request came from, kept with the event.
    source: String,
}

/// `POST /api/contacts/{pid}/consent` — record a consent change for a purpose
/// (default `marketing`): appends the `ConsentEvent`, sets the state, and a
/// withdrawal exits every active enrolment in a sequence of that purpose (CRM-R6,
/// CRM-R29, CRM-D6). Audited (compliance evidence).
#[debug_handler]
pub(super) async fn record_consent(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<ConsentPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_token("action", tokens::CONSENT_ACTIONS, &payload.action);
    problems.require_text("source", &payload.source);
    problems.token_opt(
        "channel",
        crate::rules::consent_regime::CHANNELS,
        payload.channel.as_deref(),
    );
    problems.finish()?;
    let purpose_key = payload
        .purpose
        .as_deref()
        .unwrap_or(tokens::DEFAULT_PURPOSE);
    let channel = payload
        .channel
        .as_deref()
        .unwrap_or(crate::rules::consent_regime::SEND_CHANNEL);
    let mut txn = db::pool(&ctx).begin().await?;
    let Some(purpose_def) = crate::consent_profiles::purpose(&mut *txn, purpose_key).await? else {
        return Err(crate::controllers::invalid_field(
            "purpose",
            "purpose must be a defined consent purpose",
        ));
    };
    if !purpose_def.active && payload.action != "withdrawn" {
        return Err(crate::controllers::invalid_field(
            "purpose",
            "retired consent purposes can only be withdrawn",
        ));
    }
    // Locked, and followed through a merge committed meanwhile, as the public pages do it: a
    // withdrawal reaches the contact that is left (CRM-T426). Anything but a withdrawal is for the
    // contact named, so one merged away is `404`.
    let contact = rows::live_or_merged_contact_for_update(&mut txn, pid)
        .await?
        .filter(|contact| contact.pid == pid || payload.action == "withdrawn")
        .ok_or(Error::NotFound)?;
    crate::auth::authorize_record(
        &caller,
        authentication_verifier::Action::Write,
        &crate::auth::contact_resource_attrs(&contact),
    )
    .map_err(crate::controllers::record_rejection)?;
    apply_consent_in_channel(
        &mut txn,
        contact,
        purpose_key,
        channel,
        &payload.action,
        &payload.source,
        caller.actor(),
    )
    .await?;
    txn.commit().await?;
    format::empty_json()
}

/// Record one consent change on `email` in the caller's transaction.
pub(crate) async fn apply_consent_in(
    txn: &mut PgConnection,
    contact: contacts::Model,
    purpose: &str,
    action: &str,
    source: &str,
    actor: Option<&str>,
) -> Result<()> {
    apply_consent_in_channel(
        txn,
        contact,
        purpose,
        crate::rules::consent_regime::SEND_CHANNEL,
        action,
        source,
        actor,
    )
    .await
}

/// Record one consent change on `channel` in the caller's transaction: append the `ConsentEvent`,
/// set the purpose's state, end what a withdrawal ends, audit, and emit.
pub(crate) async fn apply_consent_in_channel(
    txn: &mut PgConnection,
    contact: contacts::Model,
    purpose: &str,
    channel: &str,
    action: &str,
    source: &str,
    actor: Option<&str>,
) -> Result<()> {
    let now: crate::models::DateTimeWithTimeZone = crate::clock::now();
    sqlx::query!(
        "INSERT INTO consent_events (pid, contact_pid, action, source, purpose, channel, occurred_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
        Uuid::new_v4(),
        contact.pid,
        action,
        source,
        purpose,
        channel,
        now,
    )
    .execute(&mut *txn)
    .await?;
    let contact_pid = contact.pid;
    let is_email = channel == crate::rules::consent_regime::SEND_CHANNEL;
    if is_email && purpose == tokens::DEFAULT_PURPOSE {
        sqlx::query!(
            "UPDATE contacts SET marketing_consent = $2, consent_changed_at = $3 \
             WHERE id = $1 AND deleted_at IS NULL",
            contact.id,
            action,
            now,
        )
        .execute(&mut *txn)
        .await?;
    } else {
        crate::consents::set_on(&mut *txn, contact_pid, purpose, channel, action, now).await?;
    }
    if is_email && action == "withdrawn" {
        // Exit every active enrolment in a sequence sent under this purpose, and spend the
        // confirmation links asked for before now.
        crate::consents::exit_enrolments(&mut *txn, contact_pid, purpose).await?;
    }
    let kind = format!("consent_{action}");
    Audit::record_on(
        txn,
        "contact",
        contact_pid,
        &kind,
        actor,
        Some(serde_json::json!({ "source": source, "purpose": purpose, "channel": channel })),
    )
    .await?;
    streaming::emit_in(
        txn,
        "contact",
        &kind,
        &contact_pid.to_string(),
        "",
        actor,
        None,
    )
    .await?;
    Ok(())
}

/// `GET /api/contacts/{pid}/consents` query.
#[derive(Debug, Deserialize)]
pub(super) struct ChannelQuery {
    channel: Option<String>,
}

/// `GET /api/contacts/{pid}/consents`: where the contact stands on each purpose.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentPurposes")]
pub(crate) struct ConsentPurposes {
    purposes: Vec<crate::consents::PurposeState>,
}

/// `GET /api/contacts/{pid}/consents`.
#[debug_handler]
pub(super) async fn consent_purposes(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Query(query): Query<ChannelQuery>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.token_opt(
        "channel",
        crate::rules::consent_regime::CHANNELS,
        query.channel.as_deref(),
    );
    problems.finish()?;
    let channel = query
        .channel
        .as_deref()
        .unwrap_or(crate::rules::consent_regime::SEND_CHANNEL);
    let pool = db::pool(&ctx);
    let contact = find_contact(pool, pid).await?;
    crate::auth::authorize_record(
        &caller,
        authentication_verifier::Action::Read,
        &crate::auth::contact_resource_attrs(&contact),
    )
    .map_err(crate::controllers::record_rejection)?;
    let mut conn = pool.acquire().await?;
    format::json(ConsentPurposes {
        purposes: crate::consents::all_on(&mut conn, &contact, channel).await?,
    })
}

/// `POST /api/contacts/{pid}/consent/request` response.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentRequested")]
pub(crate) struct ConsentRequested {
    purpose: String,
    /// `pending`, or `withdrawn` when the person had withdrawn, which stays in force: nothing is sent
    /// until the person confirms.
    state: &'static str,
    /// The page to put in the confirmation message. It changes nothing until its button
    /// is pressed.
    confirm_url: String,
    expires_at: crate::time::Timestamp,
}

/// How long a confirmation link works.
const CONFIRM_DAYS: i64 = 7;
/// How long a preference link works.
const PREFERENCES_DAYS: i64 = 90;

fn unsubscriber() -> Result<std::sync::Arc<crate::unsubscribe::Unsubscriber>> {
    crate::unsubscribe::current().ok_or_else(|| {
        unprocessable("CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET and CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_URL are needed to make signed links")
    })
}

/// `POST /api/contacts/{pid}/consent/request` — start a double opt-in: the purpose
/// becomes `pending` (which never allows a send) and a confirmation link is made. A withdrawn
/// purpose stays `withdrawn` until the person confirms (CRM-T426).
/// Sending the message that carries it is the caller's job (CRM-R29).
#[debug_handler]
pub(super) async fn request_consent(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<ConsentRequestPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_text("purpose", &payload.purpose);
    problems.require_text("source", &payload.source);
    problems.finish()?;
    let signer = unsubscriber()?;
    let expires_at = crate::clock::now()
        .checked_add_days(CONFIRM_DAYS)
        .or_overflow("expires_at")?;
    // The contact is locked, so a merge or a withdrawal is before all of this or after it, and the
    // link is made with the change (CRM-T426).
    let mut txn = db::pool(&ctx).begin().await?;
    let Some(purpose_def) = crate::consent_profiles::purpose(&mut *txn, &payload.purpose).await?
    else {
        return Err(crate::controllers::invalid_field(
            "purpose",
            "purpose must be a defined consent purpose",
        ));
    };
    if !purpose_def.active {
        return Err(crate::controllers::invalid_field(
            "purpose",
            "cannot request consent for a retired purpose",
        ));
    }
    let index = u8::try_from(purpose_def.position)
        .map_err(|_| unprocessable("purpose position out of range"))?;
    let contact = rows::contact_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    crate::auth::authorize_record(
        &caller,
        authentication_verifier::Action::Write,
        &crate::auth::contact_resource_attrs(&contact),
    )
    .map_err(crate::controllers::record_rejection)?;
    let state = crate::consents::state_of(&mut *txn, &contact, &payload.purpose).await?;
    if state == "granted" {
        return Err(unprocessable("that purpose is already granted"));
    }
    let state = if state == "withdrawn" {
        // Only asked: the withdrawal stays in force until the person confirms, so no consent event.
        Audit::record_on(
            &mut txn,
            "contact",
            pid,
            "consent_confirmation_requested",
            caller.actor(),
            Some(serde_json::json!({ "source": payload.source, "purpose": payload.purpose })),
        )
        .await?;
        "withdrawn"
    } else {
        apply_consent_in(
            &mut txn,
            contact,
            &payload.purpose,
            "pending",
            &payload.source,
            caller.actor(),
        )
        .await?;
        "pending"
    };
    let token = crate::link_tokens::issue(
        &mut *txn,
        crate::link_tokens::CONFIRM,
        pid,
        index,
        expires_at,
    )
    .await?;
    txn.commit().await?;
    format::json(ConsentRequested {
        purpose: payload.purpose,
        state,
        confirm_url: signer.link("confirm", &token),
        expires_at,
    })
}

/// `POST /api/contacts/{pid}/preferences-link` response.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "PreferencesLink")]
pub(crate) struct PreferencesLink {
    url: String,
    expires_at: crate::time::Timestamp,
}

/// `POST /api/contacts/{pid}/preferences-link` — a signed link to the page where
/// the person grants or withdraws each purpose.
#[debug_handler]
pub(super) async fn preferences_link(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let signer = unsubscriber()?;
    let pool = db::pool(&ctx);
    let contact = find_contact(pool, pid).await?;
    crate::auth::authorize_record(
        &caller,
        authentication_verifier::Action::Write,
        &crate::auth::contact_resource_attrs(&contact),
    )
    .map_err(crate::controllers::record_rejection)?;
    let expires_at = crate::clock::now()
        .checked_add_days(PREFERENCES_DAYS)
        .or_overflow("expires_at")?;
    // The link and its audit row commit together, and the audit write marks the request's
    // idempotency key (CRM-T343): a retry whose response was lost does not issue a second link.
    let mut txn = pool.begin().await?;
    let token = crate::link_tokens::issue(
        &mut *txn,
        crate::link_tokens::PREFERENCES,
        contact.pid,
        0,
        expires_at,
    )
    .await?;
    Audit::record_on(
        &mut txn,
        "contact",
        contact.pid,
        "preferences_link_issued",
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(PreferencesLink {
        url: signer.link("preferences", &token),
        expires_at,
    })
}

/// `GET /api/contacts/{pid}/consent` — the append-only history
/// (audited read: compliance evidence, CRM-D7).
#[debug_handler]
pub(super) async fn consent_history(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let contact = find_contact(pool, pid).await?;
    crate::auth::authorize_record(
        &caller,
        authentication_verifier::Action::Read,
        &crate::auth::contact_resource_attrs(&contact),
    )
    .map_err(crate::controllers::record_rejection)?;
    let rows = sqlx::query_as!(
        consent_events::Model,
        "SELECT created_at, updated_at, id, pid, contact_pid, action, source, occurred_at, \
         purpose, channel FROM consent_events WHERE contact_pid = $1 ORDER BY id",
        contact.pid,
    )
    .fetch_all(pool)
    .await?;
    Audit::record_read_on(
        pool,
        "contact",
        contact.pid,
        "consent_history_read",
        caller.actor(),
        None,
    )
    .await?;
    format::json(rows)
}
