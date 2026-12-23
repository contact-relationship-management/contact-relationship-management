//! Mailgun and `SendGrid` adapters (CRM-T39): HTTP send and webhook payloads.
//!
//! Built from the vendors' documentation; nothing has run against a live
//! account. Read [`crate::provider`] for the shared caveats.
//!
//! Mailgun signs its webhooks (HMAC-SHA256 over `timestamp + token` with the
//! account's webhook signing key), and that signature is verified here.
//! `SendGrid`'s signed Event Webhook uses ECDSA; that check is **not built**, so
//! a `SendGrid` callback is authenticated by the shared secret instead.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::rules::absent::OrEmpty;
use serde_json::{Value, json};

use crate::mail::{Message, SendError};
use crate::provider::{Outcome, classify, person_text, tag_of, unsubscribe_pairs};

/// The custom variable / argument that carries our id.
const VAR: &str = "crm_message_id";

/// How far ahead of our clock a Mailgun timestamp may be, in seconds.
pub const MAILGUN_TOLERANCE_SECS: i64 = 300;

/// How old a Mailgun timestamp may be, in seconds: nine hours. Mailgun retries a callback we did
/// not answer `200` after 5, 10 and 15 minutes, then 1, 2 and 4 hours, "during 8 hours", and does
/// not say whether a retry is signed again. A shorter age would refuse a complaint first heard
/// after an outage (CRM-T431).
pub const MAILGUN_MAX_AGE_SECS: i64 = 9 * 60 * 60;

/// The form fields for `POST /v3/{domain}/messages`.
#[must_use]
pub fn mailgun_form(from: &lettre::message::Mailbox, message: &Message) -> Vec<(String, String)> {
    let mut form = vec![
        (
            "from".to_string(),
            person_text(from.name.as_deref().unwrap_or(""), from.email.as_ref()),
        ),
        ("to".to_string(), person_text(&message.to_name, &message.to)),
        ("subject".to_string(), message.subject.clone()),
        ("text".to_string(), message.text.clone()),
        ("o:tracking".to_string(), "no".to_string()),
        (format!("v:{VAR}"), tag_of(&message.message_id)),
    ];
    for (name, value) in unsubscribe_pairs(message) {
        form.push((format!("h:{name}"), value));
    }
    form
}

/// Read Mailgun's answer (`200` with the queued message `id`).
///
/// # Errors
///
/// Permanent for `400`; transient for the rest, including `404` (an unknown
/// sending domain is a setting, not the contact's fault).
pub fn interpret_mailgun(status: u16, body: &str) -> Result<Option<String>, SendError> {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    if (200..300).contains(&status) {
        return Ok(parsed.and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string)));
    }
    let detail = parsed
        .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string))
        .or_empty();
    if status == 404 {
        return Err(SendError::Transient(format!("HTTP 404: {detail}")));
    }
    Err(classify(status, &detail))
}

/// Maximum number of recent Mailgun `(timestamp, token)` keys held in memory for replay
/// deduplication within [`MAILGUN_MAX_AGE_SECS`]. About 100 bytes each.
const MAILGUN_REPLAY_CAP: usize = 100_000;

/// Whether a callback signed at `sent_at` is recent enough to read at `now`.
fn mailgun_in_window(now: i64, sent_at: i64) -> bool {
    now.checked_sub(sent_at)
        .is_some_and(|age| (-MAILGUN_TOLERANCE_SECS..=MAILGUN_MAX_AGE_SECS).contains(&age))
}

fn mailgun_replay_cache() -> &'static Mutex<HashMap<String, i64>> {
    static CACHE: OnceLock<Mutex<HashMap<String, i64>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Verify Mailgun's HMAC-SHA256 signature and timestamp window, returning the replay key
/// (`"{timestamp}:{token}"`) and timestamp on success.
fn parse_mailgun_signature(key: &str, body: &[u8], now: i64) -> Option<(String, i64)> {
    let value = serde_json::from_slice::<Value>(body).ok()?;
    let field = |name: &str| {
        value
            .pointer(&format!("/signature/{name}"))
            .and_then(Value::as_str)
    };
    let (timestamp, token, signature) = (field("timestamp")?, field("token")?, field("signature")?);
    let sent_at = timestamp.parse::<i64>().ok()?;
    if !mailgun_in_window(now, sent_at) || token.is_empty() {
        return None;
    }
    let given = crate::rules::webhooks::unhex(signature)?;
    if !crate::rules::digest::hmac_sha256_verify(
        key.as_bytes(),
        &[timestamp.as_bytes(), token.as_bytes()],
        &given,
    ) {
        return None;
    }
    Some((format!("{timestamp}:{token}"), sent_at))
}

/// Whether a Mailgun webhook is signed with `key` and recent.
#[must_use]
pub fn mailgun_verified(key: &str, body: &[u8], now: i64) -> bool {
    parse_mailgun_signature(key, body, now).is_some()
}

/// A verified Mailgun callback whose `(timestamp, token)` nobody else may use. Dropping it gives
/// the pair back, so a callback whose handling failed, panicked or was cancelled can be sent again;
/// [`MailgunClaim::spend`] keeps it used for good (CRM-T431).
#[derive(Debug)]
#[must_use = "dropping the claim lets the same callback be used again"]
pub struct MailgunClaim {
    replay_key: Option<String>,
}

impl MailgunClaim {
    /// The callback's events are stored: refuse it from now on.
    pub fn spend(mut self) {
        self.replay_key = None;
    }
}

impl Drop for MailgunClaim {
    fn drop(&mut self) {
        if let Some(replay_key) = self.replay_key.take() {
            mailgun_replay_cache()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&replay_key);
        }
    }
}

/// Verify a Mailgun webhook signature and claim its `(timestamp, token)` pair; `None` when the
/// signature is wrong, too old, or the pair is claimed or spent already (AG-19). The pair is claimed
/// before the events are read, because the signature does not cover them. Only validly signed tokens
/// are recorded, so unauthenticated probes cannot pollute or evict the cache.
pub fn mailgun_claim(key: &str, body: &[u8], now: i64) -> Option<MailgunClaim> {
    let (replay_key, sent_at) = parse_mailgun_signature(key, body, now)?;
    let mut cache = mailgun_replay_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    cache.retain(|_, ts| mailgun_in_window(now, *ts));
    if cache.contains_key(&replay_key) {
        return None;
    }
    if cache.len() >= MAILGUN_REPLAY_CAP
        && let Some(oldest) = cache
            .iter()
            .min_by_key(|(_, ts)| **ts)
            .map(|(k, _)| k.clone())
    {
        cache.remove(&oldest);
    }
    cache.insert(replay_key.clone(), sent_at);
    Some(MailgunClaim {
        replay_key: Some(replay_key),
    })
}

/// The signing key for Mailgun webhooks, if configured.
#[must_use]
pub fn mailgun_signing_key() -> Option<String> {
    crate::settings::current().mailgun_signing_key.clone()
}

/// Mailgun events: `delivered`; `failed` split on `severity` (`permanent` is
/// a hard bounce, anything else soft); `complained`; `opened` and `clicked` are engagement
/// (CRM-R58). Unsubscribes are ignored.
#[must_use]
pub fn mailgun_outcomes(body: &[u8]) -> Option<Vec<Outcome>> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let data = value.get("event-data")?;
    let event = match data.get("event").and_then(Value::as_str)? {
        "delivered" => "delivered",
        "failed" => {
            if data.get("severity").and_then(Value::as_str) == Some("permanent") {
                "bounce_hard"
            } else {
                "bounce_soft"
            }
        }
        "complained" => "complaint",
        "opened" => "opened",
        "clicked" => "clicked",
        _ => return Some(Vec::new()),
    };
    let tag = data
        .pointer(&format!("/user-variables/{VAR}"))
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty());
    Some(
        tag.map(|t| Outcome {
            message_id: format!("<{t}>"),
            event,
        })
        .into_iter()
        .collect(),
    )
}

/// The `POST /v3/mail/send` body.
#[must_use]
pub fn sendgrid_body(from: &lettre::message::Mailbox, message: &Message) -> Value {
    let mut to = json!({ "email": message.to });
    if !message.to_name.is_empty() {
        crate::json::put(&mut to, &["name"], json!(message.to_name));
    }
    let mut sender = json!({ "email": from.email.to_string() });
    if let Some(name) = from.name.as_deref().filter(|n| !n.is_empty()) {
        crate::json::put(&mut sender, &["name"], json!(name));
    }
    let mut body = json!({
        "personalizations": [{ "to": [to], "custom_args": { VAR: tag_of(&message.message_id) } }],
        "from": sender,
        "subject": message.subject,
        "content": [{ "type": "text/plain", "value": message.text }],
        // Link rewriting would break the signed unsubscribe link.
        "tracking_settings": {
            "click_tracking": { "enable": false },
            "open_tracking": { "enable": false },
        },
    });
    let headers: serde_json::Map<String, Value> = unsubscribe_pairs(message)
        .into_iter()
        .map(|(name, value)| (name, Value::String(value)))
        .collect();
    if !headers.is_empty() {
        crate::json::put(&mut body, &["headers"], Value::Object(headers));
    }
    body
}

/// Read `SendGrid`'s answer (`202`, empty body).
///
/// # Errors
///
/// Permanent for `400` (and other message errors); transient for a bad key,
/// a limit or an outage.
pub fn interpret_sendgrid(status: u16, body: &str) -> Result<Option<String>, SendError> {
    if (200..300).contains(&status) {
        return Ok(None);
    }
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.pointer("/errors/0/message")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .or_empty();
    Err(classify(status, &detail))
}

/// `SendGrid` Event Webhook events (an array). `delivered`; `bounce` (type
/// `bounce` is hard, `blocked` is soft); `dropped` (`SendGrid` refused to send:
/// an invalid, previously bounced, complained or unsubscribed address) is hard;
/// `spamreport` is a complaint; `open` and `click` are engagement (CRM-R58). The rest are
/// ignored.
#[must_use]
pub fn sendgrid_outcomes(body: &[u8]) -> Option<Vec<Outcome>> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let items = match &value {
        Value::Array(items) => items.clone(),
        other => vec![other.clone()],
    };
    let mut out = Vec::new();
    for item in &items {
        let event = match item.get("event").and_then(Value::as_str)? {
            "delivered" => "delivered",
            "bounce" => {
                if item.get("type").and_then(Value::as_str) == Some("blocked") {
                    "bounce_soft"
                } else {
                    "bounce_hard"
                }
            }
            "dropped" => "bounce_hard",
            "spamreport" => "complaint",
            "open" => "opened",
            "click" => "clicked",
            _ => continue,
        };
        if let Some(tag) = item
            .get(VAR)
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
        {
            out.push(Outcome {
                message_id: format!("<{tag}>"),
                event,
            });
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;

    fn from() -> lettre::message::Mailbox {
        "CRM <crm@example.test>".parse().unwrap()
    }

    fn message() -> Message {
        Message {
            to: "a@b.test".into(),
            to_name: "Ada".into(),
            subject: "Hi".into(),
            text: "body".into(),
            message_id: "<abc@example.test>".into(),
            unsubscribe_url: Some("https://crm.test/unsubscribe/t".into()),
        }
    }

    fn field<'a>(form: &'a [(String, String)], name: &str) -> &'a str {
        &form.iter().find(|(n, _)| n == name).unwrap().1
    }

    #[test]
    fn the_mailgun_form_carries_our_id_and_the_unsubscribe_headers() {
        let form = mailgun_form(&from(), &message());
        assert_eq!(field(&form, "v:crm_message_id"), "abc@example.test");
        assert_eq!(field(&form, "to"), "Ada <a@b.test>");
        assert_eq!(field(&form, "o:tracking"), "no");
        assert_eq!(
            field(&form, "h:List-Unsubscribe-Post"),
            "List-Unsubscribe=One-Click"
        );
    }

    #[test]
    fn mailgun_answers_are_classified() {
        assert_eq!(
            interpret_mailgun(200, r#"{"id":"<x@mg>","message":"Queued."}"#).unwrap(),
            Some("<x@mg>".to_string())
        );
        assert!(matches!(
            interpret_mailgun(400, r#"{"message":"bad"}"#),
            Err(SendError::Permanent(_))
        ));
        for status in [401, 402, 404, 429, 500] {
            assert!(
                matches!(
                    interpret_mailgun(status, "{}"),
                    Err(SendError::Transient(_))
                ),
                "{status}"
            );
        }
    }

    fn signed(key: &str, timestamp: &str, token: &str, event: &Value) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).unwrap();
        mac.update(timestamp.as_bytes());
        mac.update(token.as_bytes());
        let signature = mac
            .finalize()
            .into_bytes()
            .iter()
            .fold(String::new(), |mut out, b| {
                use std::fmt::Write as _;
                let _ = write!(out, "{b:02x}");
                out
            });
        json!({ "signature": { "timestamp": timestamp, "token": token, "signature": signature },
                "event-data": event })
        .to_string()
    }

    #[test]
    fn a_mailgun_signature_is_checked_with_a_window() {
        let key = "signing-key";
        let body = signed(key, "1000", "tok", &json!({"event": "delivered"}));
        assert!(mailgun_verified(key, body.as_bytes(), 1000));
        assert!(mailgun_verified(
            key,
            body.as_bytes(),
            1000 + MAILGUN_MAX_AGE_SECS
        ));
        assert!(!mailgun_verified(
            key,
            body.as_bytes(),
            1000 + MAILGUN_MAX_AGE_SECS + 1
        ));
        // From ahead of our clock, only a small difference is allowed.
        assert!(mailgun_verified(
            key,
            body.as_bytes(),
            1000 - MAILGUN_TOLERANCE_SECS
        ));
        assert!(!mailgun_verified(
            key,
            body.as_bytes(),
            1000 - MAILGUN_TOLERANCE_SECS - 1
        ));
        assert!(!mailgun_verified(key, body.as_bytes(), i64::MIN));
        assert!(!mailgun_verified("other", body.as_bytes(), 1000));
        let tampered = body.replace("tok", "tok2");
        assert!(!mailgun_verified(key, tampered.as_bytes(), 1000));
        assert!(!mailgun_verified(key, b"{}", 1000));
        assert!(!mailgun_verified(key, b"nope", 1000));
    }

    #[test]
    fn mailgun_events_map_to_outcomes() {
        let event = |name: &str, severity: &str| {
            json!({ "event-data": { "event": name, "severity": severity,
                    "user-variables": { "crm_message_id": "abc@example.test" } } })
            .to_string()
        };
        let one = |name: &str, severity: &str| {
            mailgun_outcomes(event(name, severity).as_bytes()).unwrap()
        };
        assert_eq!(
            one("delivered", "")[0],
            Outcome {
                message_id: "<abc@example.test>".into(),
                event: "delivered"
            }
        );
        assert_eq!(one("failed", "permanent")[0].event, "bounce_hard");
        assert_eq!(one("failed", "temporary")[0].event, "bounce_soft");
        assert_eq!(one("complained", "")[0].event, "complaint");
        assert_eq!(one("opened", "")[0].event, "opened");
        assert_eq!(one("clicked", "")[0].event, "clicked");
        assert!(one("unsubscribed", "").is_empty());
        let unmatched = json!({ "event-data": { "event": "delivered" } }).to_string();
        assert!(mailgun_outcomes(unmatched.as_bytes()).unwrap().is_empty());
    }

    #[test]
    fn the_sendgrid_body_carries_our_id_and_turns_tracking_off() {
        let body = sendgrid_body(&from(), &message());
        assert_eq!(
            body["personalizations"][0]["custom_args"]["crm_message_id"],
            "abc@example.test"
        );
        assert_eq!(body["from"]["name"], "CRM");
        assert_eq!(body["tracking_settings"]["click_tracking"]["enable"], false);
        assert_eq!(
            body["headers"]["List-Unsubscribe"],
            "<https://crm.test/unsubscribe/t>"
        );
        assert_eq!(body["content"][0]["type"], "text/plain");
    }

    #[test]
    fn sendgrid_answers_and_events_are_read() {
        assert_eq!(interpret_sendgrid(202, "").unwrap(), None);
        let bad = interpret_sendgrid(400, r#"{"errors":[{"message":"bad from"}]}"#);
        assert!(matches!(bad, Err(SendError::Permanent(t)) if t.contains("bad from")));
        assert!(matches!(
            interpret_sendgrid(401, "{}"),
            Err(SendError::Transient(_))
        ));
        assert!(matches!(
            interpret_sendgrid(429, "{}"),
            Err(SendError::Transient(_))
        ));
        let batch = json!([
            { "event": "delivered", "crm_message_id": "abc@example.test" },
            { "event": "bounce", "type": "bounce", "crm_message_id": "abc@example.test" },
            { "event": "bounce", "type": "blocked", "crm_message_id": "abc@example.test" },
            { "event": "dropped", "crm_message_id": "abc@example.test" },
            { "event": "spamreport", "crm_message_id": "abc@example.test" },
            { "event": "open", "crm_message_id": "abc@example.test" },
            { "event": "click", "crm_message_id": "abc@example.test" },
            { "event": "processed", "crm_message_id": "abc@example.test" },
            { "event": "delivered" }
        ]);
        let got = sendgrid_outcomes(batch.to_string().as_bytes()).unwrap();
        let events: Vec<_> = got.iter().map(|o| o.event).collect();
        assert_eq!(
            events,
            [
                "delivered",
                "bounce_hard",
                "bounce_soft",
                "bounce_hard",
                "complaint",
                "opened",
                "clicked"
            ]
        );
        assert!(sendgrid_outcomes(b"nope").is_none());
    }

    #[test]
    fn mailgun_replay_tokens_are_rejected_within_window() {
        let key = "signing-key-replay-test";
        let now = 1_700_000_000_i64;
        let sign = |ts: i64, tok: &str| {
            let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).unwrap();
            mac.update(ts.to_string().as_bytes());
            mac.update(tok.as_bytes());
            let hex: String =
                mac.finalize()
                    .into_bytes()
                    .iter()
                    .fold(String::new(), |mut out, b| {
                        use std::fmt::Write as _;
                        let _ = write!(out, "{b:02x}");
                        out
                    });
            json!({ "signature": { "timestamp": ts.to_string(), "token": tok, "signature": hex } })
                .to_string()
        };
        let valid = sign(now, "unique-replay-tok-1");
        let forged = json!({
            "signature": { "timestamp": now.to_string(), "token": "unique-replay-tok-1", "signature": "00" }
        })
        .to_string();
        // Forged probe must not poison the valid token.
        assert!(mailgun_claim(key, forged.as_bytes(), now).is_none());
        let claim = mailgun_claim(key, valid.as_bytes(), now).unwrap();
        // While the first is being handled, a second is refused.
        assert!(mailgun_claim(key, valid.as_bytes(), now + 10).is_none());
        // Its handling failed: the same callback may be sent again.
        drop(claim);
        mailgun_claim(key, valid.as_bytes(), now + 20)
            .unwrap()
            .spend();
        // Once spent it is a replay, for as long as its age would be accepted.
        for later in [30, MAILGUN_TOLERANCE_SECS + 1, MAILGUN_MAX_AGE_SECS] {
            assert!(mailgun_claim(key, valid.as_bytes(), now + later).is_none());
        }
        // A distinct token at the same timestamp still passes.
        let other = sign(now, "unique-replay-tok-2");
        assert!(mailgun_claim(key, other.as_bytes(), now + 10).is_some());
    }
}
