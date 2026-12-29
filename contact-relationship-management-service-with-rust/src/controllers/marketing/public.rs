//! The public routes outside `/api`: unsubscribe pages and the email webhooks.

use super::{
    AppContext, Audit, IntoResponse, Path, Response, Result, State, Uuid, apply_consent_in,
    debug_handler, deliveries, format, tokens,
};
use crate::arith::Tally;

use axa::extract::Query;
use sqlx::{PgConnection, PgPool};

use crate::db;
use crate::models::rows;

use crate::rules::public_text::{self, Text};

/// `?lang=` on a public page: the language the reader chose from the page's language links.
#[derive(Debug, Default, serde::Deserialize)]
pub(super) struct PageLanguage {
    lang: Option<String>,
}

/// The language of a public page (CRM-T175): the address's `?lang=`, else the reader's
/// `Accept-Language`, else English ([`public_text::negotiate`]).
///
/// # Errors
///
/// A `422` when the header is malformed (see [`public_text::negotiate`]).
pub(super) fn page_text(
    chosen: &PageLanguage,
    headers: &axum::http::HeaderMap,
) -> Result<&'static Text> {
    let accept = super::super::accept_language(headers)?;
    public_text::negotiate(chosen.lang.as_deref(), accept)
        .map_err(|why| crate::controllers::unprocessable(&why))
}

/// Whether `token` contains only the URL-safe characters a real signed or random link token can
/// hold. Rejecting anything else before rendering ensures an untrusted path segment can never
/// break out of an HTML attribute (`href` / `action`) even on `404` invalid-link pages.
fn is_safe_token(token: &str) -> bool {
    !token.is_empty()
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Build an internal link path for `token` only when it is safe to embed; `None` omits the
/// untrusted path from rendered HTML completely.
fn safe_token_path(prefix: &str, token: &str) -> Option<String> {
    is_safe_token(token).then(|| format!("/{prefix}/{token}"))
}

/// Escape characters that could break out of a double-quoted HTML attribute.
fn escape_attr(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// The page's links to the same page in each other language.
fn language_links(text: &Text, path: Option<&str>) -> String {
    use std::fmt::Write as _;
    let Some(path) = path else {
        return String::new();
    };
    let escaped = escape_attr(path);
    let mut links = String::new();
    for other in public_text::TEXTS.iter().filter(|t| t.lang != text.lang) {
        let _ = write!(
            links,
            " <a href=\"{escaped}?lang={lang}\" hreflang=\"{lang}\" lang=\"{lang}\">{name}</a>",
            lang = other.lang,
            name = other.endonym
        );
    }
    format!(
        "<footer><nav aria-label=\"{label}\">{label}:{links}</nav></footer>",
        label = text.other_languages
    )
}

/// A public page with the headers every one of them needs: nothing cached, no referrer, no
/// script, no styles, and any form may post only to this origin. It is in `text`'s language and
/// direction, with links to the page at `path` in the others when `path` is safe to link.
pub(super) fn public_page(
    status: axum::http::StatusCode,
    text: &Text,
    path: Option<&str>,
    title: &str,
    body: &str,
) -> Response {
    use axum::http::{HeaderValue, header};
    use axum::response::IntoResponse;
    let html = format!(
        "<!doctype html><html lang=\"{lang}\" dir=\"{dir}\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <meta name=\"robots\" content=\"noindex\"><title>{title}</title></head>\
         <body><main>{body}</main>{links}</body></html>",
        lang = text.lang,
        dir = text.dir,
        links = language_links(text, path)
    );
    let mut response = (status, html).into_response();
    // Kept as HTML even when it is an error: a person reads it, not a client (CRM-T175).
    response.extensions_mut().insert(crate::problem::PublicPage);
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // The answer depends on the reader's language.
    headers.insert(header::VARY, HeaderValue::from_static("Accept-Language"));
    if let Ok(lang) = HeaderValue::from_str(text.lang) {
        headers.insert(header::CONTENT_LANGUAGE, lang);
    }
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; style-src 'none'; form-action 'self'"),
    );
    response
}

/// The unsubscribe pages: a heading and, when `form`, the button that posts to the page itself.
pub(super) fn unsubscribe_page(
    status: axum::http::StatusCode,
    text: &Text,
    token: &str,
    heading: &str,
    form: bool,
) -> Response {
    let path = safe_token_path("unsubscribe", token);
    let form = match (form, path.as_deref()) {
        (true, Some(path)) => {
            let escaped = escape_attr(path);
            format!(
                "<form method=\"post\" action=\"{escaped}?lang={lang}\"><button type=\"submit\">\
                 {button}</button></form>",
                lang = text.lang,
                button = text.unsubscribe_button
            )
        }
        _ => String::new(),
    };
    public_page(
        status,
        text,
        path.as_deref(),
        text.unsubscribe_title,
        &format!("<h1>{heading}</h1>{form}"),
    )
}

/// Check a link's token. The same answer for a forged, malformed or
/// unconfigured link, so nothing is learned from the difference.
pub(super) fn link_contact(token: &str) -> Option<(Uuid, Uuid)> {
    crate::unsubscribe::current()?.verify(token)
}

/// `GET /unsubscribe/{token}` — the page a recipient reaches from the link.
/// It changes nothing, because mail scanners follow links; the button posts.
#[debug_handler]
pub(super) async fn unsubscribe_page_get(
    Path(token): Path<String>,
    Query(chosen): Query<PageLanguage>,
    headers: axum::http::HeaderMap,
) -> Response {
    let text = match page_text(&chosen, &headers) {
        Ok(text) => text,
        Err(refused) => return refused.into_response(),
    };
    match link_contact(&token) {
        Some(_) => unsubscribe_page(
            axum::http::StatusCode::OK,
            text,
            &token,
            text.unsubscribe_ask,
            true,
        ),
        None => unsubscribe_page(
            axum::http::StatusCode::NOT_FOUND,
            text,
            &token,
            text.link_not_valid,
            false,
        ),
    }
}

/// `POST /unsubscribe/{token}` — withdraw marketing consent. This is also the
/// RFC 8058 one-click endpoint (`List-Unsubscribe-Post`), so the body is not
/// read. Idempotent: a repeat records nothing more. Public by design: the
/// signed token is the credential.
#[debug_handler]
pub(super) async fn unsubscribe_post(
    State(ctx): State<AppContext>,
    Path(token): Path<String>,
    Query(chosen): Query<PageLanguage>,
    headers: axum::http::HeaderMap,
) -> Response {
    let text = match page_text(&chosen, &headers) {
        Ok(text) => text,
        Err(refused) => return refused.into_response(),
    };
    let Some((contact_pid, message_pid)) = link_contact(&token) else {
        return unsubscribe_page(
            axum::http::StatusCode::NOT_FOUND,
            text,
            &token,
            text.link_not_valid,
            false,
        );
    };
    let outcome: Result<()> = async {
        let mut txn = db::pool(&ctx).begin().await?;
        let mut withdrew = false;
        // The link withdraws the purpose of the message it came from, and no other. A merged
        // recipient resolves through to the surviving contact; an erased or already-withdrawn
        // contact needs nothing more, and either way the person gets the same confirmation.
        if let Some(contact) =
            rows::live_or_merged_contact_for_update(&mut txn, contact_pid).await?
        {
            let purpose = crate::consents::purpose_of_message(&mut *txn, message_pid).await?;
            let state = crate::consents::state_of(&mut *txn, &contact, &purpose).await?;
            if state != "withdrawn" {
                apply_consent_in(
                    &mut txn,
                    contact,
                    &purpose,
                    "withdrawn",
                    "unsubscribe-link",
                    None,
                )
                .await?;
                withdrew = true;
            }
        }
        txn.commit().await?;
        if !withdrew {
            // Already withdrawn, erased or gone: the same confirmation, and nothing to audit.
            crate::middleware::write_audit::nothing_changed();
        }
        Ok(())
    }
    .await;
    match outcome {
        Ok(()) => unsubscribe_page(
            axum::http::StatusCode::OK,
            text,
            &token,
            text.unsubscribed,
            false,
        ),
        Err(error) => {
            tracing::error!(%error, "unsubscribe failed");
            unsubscribe_page(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                text,
                &token,
                text.went_wrong,
                false,
            )
        }
    }
}

/// `POST /webhooks/email` body: one provider outcome.
#[derive(Debug, serde::Deserialize)]
pub(super) struct EmailEvent {
    /// The `Message-ID` we assigned (with angle brackets).
    message_id: String,
    /// `delivered`, `bounce_hard`, `bounce_soft`, `complaint`, `opened` or `clicked`.
    event: String,
}

/// The events a provider may report.
const EVENTS: [&str; 6] = [
    "delivered",
    "bounce_hard",
    "bounce_soft",
    "complaint",
    "opened",
    "clicked",
];

/// `POST /webhooks/email` — an outcome from the mail provider. Authenticated by
/// an HMAC signature, not a bearer token (see [`crate::webhook`]). A hard
/// bounce suppresses the contact's mailbox; a complaint also withdraws
/// marketing consent; `delivered` is counted on the campaign. Each
/// (message, event) is applied once, so a replay changes nothing. Not found
/// when no secret is configured.
#[debug_handler]
pub(super) async fn email_webhook(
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
    let Ok(event) = serde_json::from_slice::<EmailEvent>(&body) else {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    };
    if !EVENTS.contains(&event.event.as_str()) {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    }
    let mut txn = db::pool(&ctx).begin().await?;
    let result = apply_event(&mut txn, &event.message_id, &event.event).await?;
    txn.commit().await?;
    format::json(serde_json::json!({ "result": result }))
}

/// Whether an open or click on this message may be recorded: the contact's consent for the
/// campaign's purpose is still `granted`, and their mailbox is not suppressed. A message that is not
/// ours is let through so the caller reports it as unknown.
async fn engagement_allowed(txn: &mut PgConnection, message_id: &str) -> Result<bool> {
    let Some((contact_pid, campaign_pid)) = deliveries::find_message(&mut *txn, message_id).await?
    else {
        return Ok(true);
    };
    let Some(contact) = rows::live_or_merged_contact(&mut *txn, contact_pid).await? else {
        return Ok(false);
    };
    // The purpose the mail was sent for (campaign or nurture sequence), whether or not the owner
    // has since been deleted: its mail went out all the same (CRM-T386).
    let purpose = crate::consents::purpose_of_message(&mut *txn, campaign_pid).await?;
    Ok(
        crate::consents::state_of(&mut *txn, &contact, &purpose).await? == "granted"
            && deliveries::suppression(&mut *txn, &contact)
                .await?
                .is_none(),
    )
}

/// Apply one provider outcome inside `txn`; returns what happened.
pub(super) async fn apply_event(
    txn: &mut PgConnection,
    message_id: &str,
    event_name: &str,
) -> Result<&'static str> {
    // Engagement is recorded only while the contact still consents to what the campaign was sent
    // for: a person who has withdrawn is not profiled by what they open or click (CRM-R58).
    if matches!(event_name, "opened" | "clicked") && !engagement_allowed(txn, message_id).await? {
        return Ok("ignored");
    }
    let effect = deliveries::record_event(&mut *txn, message_id, event_name).await?;
    Ok(match effect {
        deliveries::EventEffect::UnknownMessage => "unknown_message",
        deliveries::EventEffect::Duplicate => "duplicate",
        deliveries::EventEffect::Recorded {
            contact_pid,
            campaign_pid,
        } => {
            match event_name {
                "delivered" => {
                    deliveries::count_delivered(&mut *txn, campaign_pid).await?;
                }
                "opened" | "clicked" => {
                    deliveries::count_engagement(&mut *txn, campaign_pid, event_name).await?;
                }
                "bounce_hard" | "complaint" => {
                    let survivor =
                        rows::live_or_merged_contact_for_update(&mut *txn, contact_pid).await?;
                    let target_pid = survivor.as_ref().map_or(contact_pid, |c| c.pid);
                    deliveries::suppress(&mut *txn, target_pid, event_name).await?;
                    Audit::record_on(
                        txn,
                        "contact",
                        target_pid,
                        "email_suppressed",
                        None,
                        Some(serde_json::json!({ "reason": event_name })),
                    )
                    .await?;
                    if event_name == "complaint"
                        && let Some(contact) = survivor
                    {
                        // A spam complaint is a no to everything.
                        for def in crate::consent_profiles::purposes(&mut *txn).await? {
                            let state =
                                crate::consents::state_of(&mut *txn, &contact, &def.key).await?;
                            if state != "withdrawn" {
                                apply_consent_in(
                                    &mut *txn,
                                    contact.clone(),
                                    &def.key,
                                    "withdrawn",
                                    "complaint",
                                    None,
                                )
                                .await?;
                            }
                        }
                    }
                }
                _ => {}
            }
            "recorded"
        }
    })
}

/// What the check of a provider callback found.
pub(super) enum Callback {
    Refused,
    /// Authentic. Mailgun's can be used once: spend the claim when the events are stored.
    Authentic(Option<crate::provider_api::MailgunClaim>),
}

/// Whether a provider callback is authentic. Mailgun signs its timestamp and token with its
/// own scheme; every other provider carries `CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET` as a bearer
/// token, a basic-auth password or `X-CRM-Webhook-Token`. `None` when the
/// credential for this provider is not configured (the route then does not
/// exist).
pub(super) fn callback_authentic(
    kind: crate::provider::Kind,
    headers: &axum::http::HeaderMap,
    body: &[u8],
) -> Option<Callback> {
    if kind == crate::provider::Kind::Mailgun {
        let key = crate::provider_api::mailgun_signing_key()?;
        let claim =
            crate::provider_api::mailgun_claim(&key, body, jiff::Timestamp::now().as_second());
        return Some(claim.map_or(Callback::Refused, |c| Callback::Authentic(Some(c))));
    }
    let secret = crate::webhook::secret()?;
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let given = crate::webhook::presented(header("authorization"), header("x-crm-webhook-token"));
    Some(if crate::webhook::token_ok(&secret, &given) {
        Callback::Authentic(None)
    } else {
        Callback::Refused
    })
}

/// `POST /webhooks/email/{provider}` — a callback in a vendor's own format
/// (see [`crate::provider`]): Brevo, Mailjet, SES (through SNS), Azure (through
/// Event Grid), Mailgun or `SendGrid`. Replays are possible where the vendor
/// sends no timestamp, but harmless (each message and event applies once).
/// Answers `200` for events it ignores, so the vendor does not retry them. When the events could
/// not be stored, a Mailgun callback stays usable, so its retry is applied (CRM-T431).
#[debug_handler]
pub(super) async fn provider_webhook(
    State(ctx): State<AppContext>,
    axa::extract::Path(provider): axa::extract::Path<String>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<Response> {
    use crate::provider::Inbound;
    use axum::http::StatusCode;
    let Some(kind) = crate::provider::Kind::from_name(&provider) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let Some(callback) = callback_authentic(kind, &headers, &body) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let parsed = crate::provider::inbound(kind, &body);
    // Event Grid's handshake only echoes a code it was given, and may arrive
    // without our credential, so it is answered before the check.
    if let Some(Inbound::Respond(answer)) = &parsed
        && kind == crate::provider::Kind::Azure
    {
        return format::json(answer.clone());
    }
    let Callback::Authentic(claim) = callback else {
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    };
    let outcomes = match parsed {
        None => return Ok(StatusCode::BAD_REQUEST.into_response()),
        Some(Inbound::Respond(_)) => Vec::new(),
        Some(Inbound::Subscribe(url)) => {
            let client = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(std::time::Duration::from_secs(10))
                .build();
            let confirmed = crate::provider_cloud::subscribe_url_ok(&url)
                && crate::residency::permits(&url)
                && match client {
                    Ok(client) => client
                        .get(&url)
                        .send()
                        .await
                        .is_ok_and(|r| r.status().is_success()),
                    Err(_) => false,
                };
            return format::json(serde_json::json!({ "confirmed": confirmed }));
        }
        Some(Inbound::Outcomes(outcomes)) => outcomes,
    };
    let mut txn = db::pool(&ctx).begin().await?;
    let mut recorded = 0_u32;
    for outcome in &outcomes {
        if apply_event(&mut txn, &outcome.message_id, outcome.event).await? == "recorded" {
            recorded = recorded.tally(1);
        }
    }
    txn.commit().await?;
    if let Some(claim) = claim {
        claim.spend();
    }
    format::json(serde_json::json!({ "received": outcomes.len(), "recorded": recorded }))
}

/// What the confirm and preference pages say for a link that does not work.
fn invalid_link(text: &Text, path: Option<&str>) -> Response {
    public_page(
        axum::http::StatusCode::NOT_FOUND,
        text,
        path,
        text.link_title,
        &format!("<h1>{}</h1>", text.link_expired),
    )
}

/// The display label for a consent purpose on a public HTML page: the purpose's own
/// localized name when set for this language, else the built-in translation for the original
/// four purposes, else the purpose's English name, HTML-escaped.
fn purpose_label(text: &Text, def: &crate::consent_profiles::Purpose) -> String {
    let raw = crate::rules::consent_regime::label_for(&def.names, text.lang)
        .or_else(|| {
            tokens::PURPOSES
                .contains(&def.key.as_str())
                .then(|| text.purpose(&def.key))
        })
        .or_else(|| def.names.get("en").map(String::as_str))
        .unwrap_or_else(|| text.purpose(&def.key));
    crate::rules::templates::escape_html(raw)
}

/// The purpose a confirmation token names, with the contact, **without spending it** (CRM-R79).
async fn confirm_target(
    pool: &PgPool,
    token: &str,
) -> Option<(Uuid, crate::consent_profiles::Purpose)> {
    let mut conn = pool.acquire().await.ok()?;
    let target = crate::link_tokens::peek(&mut *conn, crate::link_tokens::CONFIRM, token)
        .await
        .ok()??;
    let contact = rows::live_or_merged_contact(&mut *conn, target.contact)
        .await
        .ok()??;
    let def = crate::consent_profiles::purpose_at(&mut *conn, i32::from(target.detail))
        .await
        .ok()??;
    Some((contact.pid, def))
}

/// `GET /confirm/{token}` — the page a confirmation message links to. It changes nothing,
/// because mail scanners follow links; the button posts (CRM-R29).
#[debug_handler]
pub(super) async fn confirm_page_get(
    State(ctx): State<AppContext>,
    Path(token): Path<String>,
    Query(chosen): Query<PageLanguage>,
    headers: axum::http::HeaderMap,
) -> Response {
    let text = match page_text(&chosen, &headers) {
        Ok(text) => text,
        Err(refused) => return refused.into_response(),
    };
    let path = safe_token_path("confirm", &token);
    let Some((_, def)) = confirm_target(db::pool(&ctx), &token).await else {
        return invalid_link(text, path.as_deref());
    };
    let Some(path) = path else {
        return invalid_link(text, None);
    };
    let escaped = escape_attr(&path);
    let label = purpose_label(text, &def);
    public_page(
        axum::http::StatusCode::OK,
        text,
        Some(&path),
        text.confirm_title,
        &format!(
            "<h1>{heading}</h1><form method=\"post\" action=\"{escaped}?lang={lang}\">\
             <button type=\"submit\">{button}</button></form>",
            heading = text.confirm_heading.replace("{purpose}", &label),
            lang = text.lang,
            button = text.confirm_button
        ),
    )
}

/// `POST /confirm/{token}` — move `pending`, or a `withdrawn` the person was asked about since, to
/// `granted`. If the person withdrew after the link was made, the withdrawal spent the link and it
/// grants nothing. Idempotent once granted.
#[debug_handler]
pub(super) async fn confirm_post(
    State(ctx): State<AppContext>,
    Path(token): Path<String>,
    Query(chosen): Query<PageLanguage>,
    headers: axum::http::HeaderMap,
) -> Response {
    use axum::http::StatusCode;
    let text = match page_text(&chosen, &headers) {
        Ok(text) => text,
        Err(refused) => return refused.into_response(),
    };
    let path = safe_token_path("confirm", &token);
    // The token is spent in the same transaction as the confirmation, so a failure leaves it
    // usable and a second request, even a simultaneous one, finds it spent (CRM-R79). The contact
    // is locked first, as a withdrawal locks it before it spends the outstanding links, so the two
    // never wait on each other and the link is judged after the withdrawal (CRM-T426).
    let mut confirmed_label = String::new();
    let outcome: Result<Option<bool>> = async {
        let mut txn = db::pool(&ctx).begin().await?;
        let Some(target) =
            crate::link_tokens::peek(&mut *txn, crate::link_tokens::CONFIRM, &token).await?
        else {
            return Ok(None);
        };
        let Some(contact) =
            rows::live_or_merged_contact_for_update(&mut txn, target.contact).await?
        else {
            return Ok(None);
        };
        let Some(spent) =
            crate::link_tokens::consume(&mut *txn, crate::link_tokens::CONFIRM, &token).await?
        else {
            return Ok(None);
        };
        let Some(def) =
            crate::consent_profiles::purpose_at(&mut *txn, i32::from(spent.detail)).await?
        else {
            return Ok(None);
        };
        confirmed_label = purpose_label(text, &def);
        let purpose = def.key.as_str();
        let contact_pid = contact.pid;
        let state = crate::consents::state_of(&mut *txn, &contact, purpose).await?;
        let result = match state.as_str() {
            "granted" => {
                // Confirmed already (a second mail's link): the same thanks, and no consent
                // changes. The link is spent, which its own table records.
                crate::middleware::write_audit::nothing_changed();
                Some(true)
            }
            // Asked of a contact since merged into one that has withdrawn: no confirmation of theirs.
            "withdrawn" if spent.contact != contact_pid => None,
            "pending" | "withdrawn" => {
                apply_consent_in(&mut txn, contact, purpose, "granted", "double_opt_in", None)
                    .await?;
                // A web form may have asked for a nurture sequence to start on confirmation (CRM-R31).
                crate::controllers::forms::on_confirmed(&mut txn, contact_pid, purpose).await?;
                Some(true)
            }
            _ => None,
        };
        txn.commit().await?;
        Ok(result)
    }
    .await;
    match outcome {
        Ok(Some(_)) => public_page(
            StatusCode::OK,
            text,
            path.as_deref(),
            text.confirmed_title,
            &format!(
                "<h1>{}</h1>",
                text.confirmed.replace("{purpose}", &confirmed_label)
            ),
        ),
        Ok(None) => invalid_link(text, path.as_deref()),
        Err(error) => {
            tracing::error!(%error, "confirmation failed");
            public_page(
                StatusCode::INTERNAL_SERVER_ERROR,
                text,
                path.as_deref(),
                text.confirm_title,
                &format!("<h1>{}</h1>", text.went_wrong),
            )
        }
    }
}

/// The contact a preference link names, **without spending it** (CRM-R79).
async fn preferences_contact(pool: &PgPool, token: &str) -> Option<Uuid> {
    let mut conn = pool.acquire().await.ok()?;
    crate::link_tokens::peek(&mut *conn, crate::link_tokens::PREFERENCES, token)
        .await
        .ok()?
        .map(|target| target.contact)
}

/// The preference page: each purpose with the choice that is not the current one.
async fn preferences_html(
    pool: &PgPool,
    text: &Text,
    contact_pid: Uuid,
    token: &str,
) -> Result<Response> {
    use std::fmt::Write as _;
    let Some(path) = safe_token_path("preferences", token) else {
        return Ok(invalid_link(text, None));
    };
    let escaped = escape_attr(&path);
    let mut conn = pool.acquire().await?;
    let contact = rows::live_or_merged_contact(&mut *conn, contact_pid)
        .await?
        .ok_or(axa::Error::NotFound)?;
    let defs = crate::consent_profiles::purposes(&mut *conn).await?;
    let mut rows = String::new();
    for entry in crate::consents::all(&mut conn, &contact).await? {
        let Some(def) = defs.iter().find(|d| d.key == entry.purpose) else {
            continue;
        };
        // A retired purpose cannot be opted into on the preference page; if currently granted,
        // the person may still stop it.
        if !def.active && entry.state != "granted" {
            continue;
        }
        let (action, label) = if entry.state == "granted" {
            ("withdrawn", text.stop)
        } else {
            ("granted", text.start)
        };
        let status = match entry.state.as_str() {
            "granted" => text.receiving,
            "pending" => text.pending,
            _ => text.not_receiving,
        };
        let _ = write!(
            rows,
            "<li><strong>{}</strong> {status} \
             <form method=\"post\" action=\"{escaped}?lang={lang}\">\
             <input type=\"hidden\" name=\"purpose\" value=\"{}\">\
             <input type=\"hidden\" name=\"action\" value=\"{action}\">\
             <button type=\"submit\">{label}</button></form></li>",
            purpose_label(text, def),
            entry.purpose,
            lang = text.lang
        );
    }
    Ok(public_page(
        axum::http::StatusCode::OK,
        text,
        Some(&path),
        text.preferences_title,
        &format!("<h1>{}</h1><ul>{rows}</ul>", text.preferences_heading),
    ))
}

/// `GET /preferences/{token}` — what the person receives, with a button per purpose.
#[debug_handler]
pub(super) async fn preferences_page_get(
    State(ctx): State<AppContext>,
    Path(token): Path<String>,
    Query(chosen): Query<PageLanguage>,
    headers: axum::http::HeaderMap,
) -> Response {
    let text = match page_text(&chosen, &headers) {
        Ok(text) => text,
        Err(refused) => return refused.into_response(),
    };
    let path = safe_token_path("preferences", &token);
    let pool = db::pool(&ctx);
    let Some(contact) = preferences_contact(pool, &token).await else {
        return invalid_link(text, path.as_deref());
    };
    preferences_html(pool, text, contact, &token)
        .await
        .unwrap_or_else(|_| invalid_link(text, path.as_deref()))
}

/// `POST /preferences/{token}` form.
#[derive(Debug, serde::Deserialize)]
pub(super) struct PreferenceChoice {
    purpose: String,
    action: String,
}

/// `POST /preferences/{token}` — grant or withdraw one purpose. An ordinary consent event
/// with the source `preference_page`.
#[debug_handler]
pub(super) async fn preferences_post(
    State(ctx): State<AppContext>,
    Path(token): Path<String>,
    Query(chosen): Query<PageLanguage>,
    headers: axum::http::HeaderMap,
    axum::extract::Form(choice): axum::extract::Form<PreferenceChoice>,
) -> Response {
    let text = match page_text(&chosen, &headers) {
        Ok(text) => text,
        Err(refused) => return refused.into_response(),
    };
    let path = safe_token_path("preferences", &token);
    let not_available = || {
        public_page(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            text,
            path.as_deref(),
            text.preferences_title,
            &format!("<h1>{}</h1>", text.not_available),
        )
    };
    if !tokens::CONSENT_ACTIONS.contains(&choice.action.as_str()) {
        return not_available();
    }
    let pool = db::pool(&ctx);
    let Ok(Some(purpose_def)) = crate::consent_profiles::purpose(pool, &choice.purpose).await
    else {
        return not_available();
    };
    if !purpose_def.active && choice.action != "withdrawn" {
        return not_available();
    }
    let purpose = purpose_def.key.as_str();
    // A choice is made with a link that works once: it is spent here, with the change, and the
    // page that answers carries a fresh one, for the next choice, that expires when the first
    // would have (CRM-R79).
    let outcome: Result<Response> = async {
        let mut txn = pool.begin().await?;
        let Some(spent) =
            crate::link_tokens::consume(&mut *txn, crate::link_tokens::PREFERENCES, &token).await?
        else {
            return Ok(invalid_link(text, path.as_deref()));
        };
        let contact = rows::live_or_merged_contact_for_update(&mut txn, spent.contact)
            .await?
            .ok_or(axa::Error::NotFound)?;
        let survivor_pid = contact.pid;
        if crate::consents::state_of(&mut *txn, &contact, purpose).await? == choice.action {
            // Already so: no consent changes. The link is spent and the next one issued, which
            // the link's own table records.
            crate::middleware::write_audit::nothing_changed();
        } else {
            apply_consent_in(
                &mut txn,
                contact,
                purpose,
                &choice.action,
                "preference_page",
                None,
            )
            .await?;
        }
        let next = crate::link_tokens::issue(
            &mut *txn,
            crate::link_tokens::PREFERENCES,
            survivor_pid,
            0,
            spent.expires_at,
        )
        .await?;
        txn.commit().await?;
        preferences_html(pool, text, survivor_pid, &next).await
    }
    .await;
    outcome.unwrap_or_else(|error| {
        tracing::error!(%error, "preference change failed");
        invalid_link(text, path.as_deref())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn malicious_token_is_not_reflected_into_public_html() {
        let text = &public_text::TEXTS[0];
        let payload =
            "\" autofocus onfocus=\"alert(1)\"><script src=\"https://evil.example/x.js\"></script>";
        let response = unsubscribe_page(
            axum::http::StatusCode::NOT_FOUND,
            text,
            payload,
            text.link_not_valid,
            true,
        );
        let bytes = axum::body::to_bytes(response.into_body(), 100_000)
            .await
            .unwrap();
        let html = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.contains("onfocus"), "{html}");
        assert!(!html.contains("evil.example"), "{html}");
        assert!(!html.contains("<form"), "unsafe token never builds a form");
    }

    #[test]
    fn safe_token_path_accepts_base64url_and_rejects_markup() {
        assert_eq!(
            safe_token_path("unsubscribe", "abcDEF_012-9"),
            Some("/unsubscribe/abcDEF_012-9".to_string())
        );
        assert_eq!(safe_token_path("unsubscribe", ""), None);
        assert_eq!(safe_token_path("unsubscribe", "a\"b"), None);
        assert_eq!(safe_token_path("unsubscribe", "a<script>"), None);
        assert_eq!(safe_token_path("confirm", "../admin"), None);
        assert_eq!(
            escape_attr("a&b\"c'd<e>f"),
            "a&amp;b&quot;c&#x27;d&lt;e&gt;f"
        );
    }

    #[tokio::test]
    async fn valid_token_builds_form_and_language_links_with_security_headers() {
        let text = &public_text::TEXTS[0];
        let response = unsubscribe_page(
            axum::http::StatusCode::OK,
            text,
            "valid_token-123",
            text.unsubscribe_title,
            true,
        );
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(axum::http::header::CACHE_CONTROL)
                .unwrap(),
            "no-store"
        );
        assert_eq!(
            response
                .headers()
                .get(axum::http::header::REFERRER_POLICY)
                .unwrap(),
            "no-referrer"
        );
        let bytes = axum::body::to_bytes(response.into_body(), 100_000)
            .await
            .unwrap();
        let html = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(html.contains("action=\"/unsubscribe/valid_token-123?lang="));
        assert!(html.contains("href=\"/unsubscribe/valid_token-123?lang="));
    }
}
