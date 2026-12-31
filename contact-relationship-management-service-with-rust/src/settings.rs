//! The service's settings (CRM-T78): every `CONTACT_RELATIONSHIP_MANAGEMENT_*` environment variable that
//! was read lazily, in one typed struct.
//!
//! [`Settings::from_lookup`] parses them from any `name -> value` function, so
//! tests build one without touching the process environment (which is `unsafe`
//! to change in edition 2024, and leaks between tests). The process holds one
//! snapshot: [`current`] returns it, built from the environment on first use,
//! and [`install`] or [`update`] replace it (start-up and tests).
//!
//! Not here, on purpose:
//! - the startup-only settings that already take a lookup function: mail
//!   (`mail::from_settings`), unsubscribe links, and the rate limit
//!   (`rate_limit::Guard::from_env`);
//! - `CONTACT_RELATIONSHIP_MANAGEMENT_KEYCLOAK_*`, which the `authentication-verifier` library reads itself;
//! - the per-service base URLs (`CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL` and its siblings),
//!   whose variable name depends on the kind of record asked about.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, RwLock};

use crate::clients::Mode;
use crate::rules::bounds::within;
use crate::streaming::EventTransport;

/// Shortest accepted inbound-webhook secret.
pub const MIN_WEBHOOK_SECRET: usize = 32;

/// Every lazily-read setting.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is its own environment variable"
)]
pub struct Settings {
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH`: blanket `/api/*` enforcement.
    pub require_auth: bool,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_PROTECT_OPERATIONAL`: the metrics and `OpenAPI` endpoints need a token.
    pub protect_operational: bool,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_ALLOW_INSECURE`: production may start with authentication off.
    pub allow_insecure: bool,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_FIELD_ENCRYPTION`: refuse to start without field keys.
    pub require_field_encryption: bool,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_UPSTREAM_MODE`: `http` looks names up; anything else is the stub.
    pub upstream_mode: Mode,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS`, raw: how long the event outbox and webhook deliveries are kept
    /// (CRM-R81). A value that is not whole days at or above the floor stops start-up.
    pub event_retention_days: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS`, raw: how long email deliveries and events are kept (CRM-R81).
    pub mail_retention_days: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_MIN_CELL_SIZE`: a report leaves out a group with fewer records than this (CRM-R78):
    /// 5 by default, 0 for none, at most 1000.
    pub min_cell_size: i64,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_PPM_SERVICE_URL`: the project portfolio service the bridge sends delivery ideas to.
    pub ppm_service_url: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_URL`: the worker service (WPM) the team import reads workers from.
    pub worker_service_url: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_PPM_SERVICE_TOKEN`: a bearer token sent to the project portfolio service, when that has
    /// authentication on (CRM-R87). Issued by the deployer's identity provider; never logged.
    pub ppm_service_token: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_TOKEN`: the same for the worker service (CRM-R87).
    pub worker_service_token: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_WPM_ORGANIZATION_REF`: the organization the employment check asks the worker service
    /// about (CRM-R94), an `organization:` URN; anything else is named in [`Settings::unusable`], and start-up
    /// refuses. It is the
    /// organization whose HR identity holds `CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_TOKEN` (CRM-D16).
    pub wpm_organization_ref: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_TRANSPORT`: `memory` (default) or `outbox`.
    pub event_transport: EventTransport,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS`, raw (parsed and clamped by the retention rules).
    pub retention_days: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_OVERRIDES`, per-table retention horizons (days >= 30; CRM-R109).
    pub retention_overrides: std::collections::BTreeMap<String, i64>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_BATCH`: contacts handled per send call, 1 to 5000 (default 200).
    pub mail_batch: i64,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET`, at least [`MIN_WEBHOOK_SECRET`] bytes; a shorter one is named in
    /// [`Settings::unusable`], and start-up refuses.
    pub webhook_secret: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_WPM_WEBHOOK_SECRET`: the secret the worker service signs its events with (CRM-R92),
    /// at least [`MIN_WEBHOOK_SECRET`] bytes, as above. Unset, `POST /api/bridges/wpm/events` is `404`.
    pub wpm_webhook_secret: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_MAILGUN_SIGNING_KEY`, when not blank.
    pub mailgun_signing_key: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_DEV_DOMAIN`: development catch-all domain for stub-mode addresses.
    pub mail_dev_domain: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS`: the published key set, as JSON.
    pub paseto_keys: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS_URL`: where to fetch the key set.
    pub paseto_keys_url: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS_REFRESH_SECS`: key re-fetch interval; `0` disables.
    pub paseto_keys_refresh_secs: Option<u64>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_TOKEN_ISSUER`.
    pub token_issuer: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_TOKEN_AUDIENCE`.
    pub token_audience: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_ABAC_POLICY`: the policy, inline as JSON.
    pub abac_policy: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_ABAC_POLICY_FILE`: the policy file (watched for changes).
    pub abac_policy_file: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_GROUP_PERSONA_MAP`: JSON mapping directory group names
    /// (matched against `claims.attrs["groups"]`) to ABAC persona attributes (CRM-T277, CRM-R100).
    pub group_persona_map: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS`: field-encryption keys.
    pub field_keys: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS_FILE`: a file holding them.
    pub field_keys_file: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_DO_NOT_CONTACT_KEY`: the key of the fingerprints an erasure
    /// keeps of people who had asked not to be contacted (CRM-T379), at least [`MIN_WEBHOOK_SECRET`]
    /// bytes, as above. Unset, an erasure keeps nothing.
    pub do_not_contact_key: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_CORS_ORIGIN`: the one browser origin allowed to call the service directly.
    pub cors_origin: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL`.
    pub redis_url: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_ALLOW_INSECURE`: production may reach Redis without TLS, on a network
    /// that encrypts its own traffic.
    pub redis_allow_insecure: bool,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_MCP_WRITES`: offer the MCP write tools (off: the MCP endpoint is read-only).
    pub mcp_writes: bool,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_MCP_ALLOWED_ORIGINS`: browser origins the MCP endpoint answers (comma-separated;
    /// none by default, so only clients that send no `Origin` header, such as agents, connect).
    pub mcp_allowed_origins: Vec<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORMS`: the web forms (CRM-R31), a JSON list. A list that does not parse, or
    /// holds a form that fails [`WebForm::valid`], is named in [`Settings::unusable`], and start-up refuses.
    pub web_forms: Vec<WebForm>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORM_CLIENT_LIMIT`: submissions per client per form in 10 minutes (default 5).
    pub web_form_client_limit: u32,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORM_LIMIT`: submissions per form per hour, all clients (default 300).
    pub web_form_limit: u32,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_KB`: serve the published knowledge-base articles to anyone, without a token,
    /// under `/kb/` (CRM-R57). Off by default: nothing is public until it is turned on.
    pub public_kb: bool,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_KB_CLIENT_LIMIT`: public knowledge-base requests per client per minute
    /// (default 120; `0` turns the limit off).
    pub public_kb_client_limit: u32,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_DIR`: where attached files are kept. Unset, attachments are off.
    pub attachment_dir: Option<String>,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_MAX_BYTES`: the largest file (default 10 MiB, at most 100 MiB).
    pub attachment_max_bytes: u64,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_SCAN_COMMAND`: a program (and arguments, split on spaces, no shell) run
    /// with the path of each upload as its last argument: exit 0 clean, 1 infected, anything else
    /// is a failure. Unset, no scan is run.
    pub attachment_scan_command: Option<String>,
    /// The numeric settings whose value was not a number or lay outside its range. Each holds its
    /// default here, and start-up refuses while any is named; the value is never kept.
    pub unusable: Vec<&'static str>,
}

/// One web form (CRM-R31).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct WebForm {
    /// The name in the URL: lower-case letters, digits and hyphens.
    pub slug: String,
    /// The origins that may post it, exactly (`https://example.org`, no path).
    pub origins: Vec<String>,
    /// The consent purpose the form asks for.
    #[serde(default = "default_purpose")]
    pub purpose: String,
    /// The nurture sequence to enrol into once the visitor confirms.
    #[serde(default)]
    pub sequence: Option<uuid::Uuid>,
    /// The deployer's registered code for contacts created through this form.
    pub consent_jurisdiction: Option<String>,
    /// Plain-text notice shown before submission stating where sensitive, clinical, or
    /// confidential concerns go instead of this general sign-up form (CRM-T321).
    #[serde(default)]
    pub sensitive_concerns_notice: Option<String>,
    /// Optional `https://` URL for the organisation's dedicated sensitive/confidential concerns
    /// channel (CRM-T321).
    #[serde(default)]
    pub sensitive_concerns_url: Option<String>,
}

fn default_purpose() -> String {
    crate::rules::tokens::DEFAULT_PURPOSE.to_string()
}

impl WebForm {
    /// Check the code's shape here. The register can change while the service runs.
    #[must_use]
    pub fn valid(&self) -> bool {
        !self.slug.is_empty()
            && self.slug.len() <= 40
            && self
                .slug
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && crate::rules::tokens::PURPOSES.contains(&self.purpose.as_str())
            && self
                .consent_jurisdiction
                .as_deref()
                .is_none_or(crate::rules::consent_regime::valid_code)
            && self.sensitive_concerns_notice.as_deref().is_none_or(|n| {
                let t = n.trim();
                !t.is_empty() && t.len() <= 500 && !t.chars().any(char::is_control)
            })
            && self.sensitive_concerns_url.as_deref().is_none_or(|raw| {
                raw.len() <= 500
                    && url::Url::parse(raw).is_ok_and(|u| {
                        u.scheme() == "https"
                            && u.host_str().is_some()
                            && u.username().is_empty()
                            && u.password().is_none()
                    })
            })
            && !self.origins.is_empty()
    }

    /// Whether `origin` (as a browser sends it) is one of this form's.
    #[must_use]
    pub fn allows(&self, origin: &str) -> bool {
        let origin = origin.trim().trim_end_matches('/');
        self.origins
            .iter()
            .any(|o| o.trim().trim_end_matches('/').eq_ignore_ascii_case(origin))
    }
}

impl Default for Settings {
    /// Everything unset: what a bare environment gives.
    fn default() -> Self {
        Self::from_lookup(&|_| None)
    }
}

/// Parse `CONTACT_RELATIONSHIP_MANAGEMENT_GROUP_PERSONA_MAP` JSON into a validated
/// `group -> (attr_key -> values)` map (CRM-T277, CRM-R100).
///
/// Rejects empty group names, empty attribute sets, reserved attribute prefixes (`env.`,
/// `resource.`, `groups`, `svc`), and blank or control-character values.
///
/// # Errors
///
/// Returns an error description if the JSON is malformed or contains a disallowed key or value.
pub fn parse_group_persona_map(
    raw: &str,
) -> Result<BTreeMap<String, BTreeMap<String, Vec<String>>>, String> {
    let parsed: BTreeMap<String, BTreeMap<String, Vec<String>>> =
        serde_json::from_str(raw).map_err(|e| format!("invalid JSON: {e}"))?;
    let mut out = BTreeMap::new();
    for (group, attrs) in parsed {
        let g = group.trim();
        if g.is_empty() || g.chars().any(char::is_control) {
            return Err("group name must be non-empty without control characters".into());
        }
        if attrs.is_empty() {
            return Err(format!("group {g:?} maps to no attributes"));
        }
        let mut clean_attrs = BTreeMap::new();
        for (key, values) in attrs {
            let k = key.trim();
            if k.is_empty()
                || k.chars().any(char::is_control)
                || k == "groups"
                || k == "svc"
                || k.starts_with("env.")
                || k.starts_with("resource.")
            {
                return Err(format!("disallowed attribute key {k:?} for group {g:?}"));
            }
            if values.is_empty() {
                return Err(format!("attribute {k:?} for group {g:?} has no values"));
            }
            let mut clean_values = Vec::with_capacity(values.len());
            for v in values {
                let tv = v.trim();
                if tv.is_empty() || tv.chars().any(char::is_control) {
                    return Err(format!("blank or control value in {k:?} for group {g:?}"));
                }
                clean_values.push(tv.to_string());
            }
            clean_attrs.insert(k.to_string(), clean_values);
        }
        out.insert(g.to_string(), clean_attrs);
    }
    Ok(out)
}

fn group_persona_map(
    get: &dyn Fn(&str) -> Option<String>,
    unusable: &mut Vec<&'static str>,
) -> BTreeMap<String, BTreeMap<String, Vec<String>>> {
    const NAME: &str = "CONTACT_RELATIONSHIP_MANAGEMENT_GROUP_PERSONA_MAP";
    let Some(raw) = get(NAME).filter(|v| !v.trim().is_empty()) else {
        return BTreeMap::new();
    };
    parse_group_persona_map(&raw).unwrap_or_else(|_| {
        unusable.push(NAME);
        BTreeMap::new()
    })
}

/// Lenient boolean: `1`, `true`, `yes` or `on` (any case, trimmed) is true;
/// anything else, including unset, is false.
#[must_use]
pub fn parse_bool(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// A switch: on for `1`, `true`, `yes` or `on`, off for `0`, `false`, `no`, `off` or unset and blank
/// (any case, trimmed). Anything else is recorded in `unusable`, so that start-up refuses: a
/// mistyped switch is not read as off.
fn flag(
    get: &dyn Fn(&str) -> Option<String>,
    name: &'static str,
    unusable: &mut Vec<&'static str>,
) -> bool {
    let value = get(name).map_or_default(|v| v.trim().to_ascii_lowercase());
    if !matches!(value.as_str(), "" | "0" | "false" | "no" | "off") && !parse_bool(&value) {
        unusable.push(name);
    }
    parse_bool(&value)
}

/// A numeric setting: `default` when it is not set at all, the value when it is a number in `range`, and
/// otherwise (a blank value included, RCA-IN-3) `default` with `name` recorded in `unusable` so that start-up refuses. A
/// setting that cannot be read is an error and is never moved to a bound or quietly defaulted.
fn number<T: std::str::FromStr + PartialOrd>(
    get: &dyn Fn(&str) -> Option<String>,
    name: &'static str,
    range: std::ops::RangeInclusive<T>,
    default: T,
    unusable: &mut Vec<&'static str>,
) -> T {
    let Some(raw) = get(name) else {
        return default;
    };
    if let Some(n) = raw.trim().parse::<T>().ok().and_then(|n| within(n, range)) {
        n
    } else {
        unusable.push(name);
        default
    }
}

/// The event transport: `memory` when it is not set at all, the one named when it is `memory` or
/// `outbox`, and otherwise `memory` with the setting recorded in `unusable`, so that start-up refuses
/// (RCA-IN-4).
fn event_transport(
    get: &dyn Fn(&str) -> Option<String>,
    unusable: &mut Vec<&'static str>,
) -> EventTransport {
    const NAME: &str = "CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_TRANSPORT";
    let Some(raw) = get(NAME) else {
        return EventTransport::Memory;
    };
    EventTransport::parse(&raw).unwrap_or_else(|| {
        unusable.push(NAME);
        EventTransport::Memory
    })
}

/// A numeric setting with no default: `None` when it is not set at all, the number when it is one,
/// and otherwise `None` with `name` recorded in `unusable` so that start-up refuses (RCA-IN-4).
fn optional_number<T: std::str::FromStr>(
    get: &dyn Fn(&str) -> Option<String>,
    name: &'static str,
    unusable: &mut Vec<&'static str>,
) -> Option<T> {
    let raw = get(name)?;
    let parsed = raw.trim().parse::<T>().ok();
    if parsed.is_none() {
        unusable.push(name);
    }
    parsed
}

/// The organization the employment check asks about (CRM-R94): `None` when it is not set or blank,
/// the reference when it is an `organization:` URN, and otherwise `None` with the setting recorded
/// in `unusable`, so that start-up refuses (RCA-IN-4) rather than run as though it were unset.
fn organization_ref(
    get: &dyn Fn(&str) -> Option<String>,
    unusable: &mut Vec<&'static str>,
) -> Option<String> {
    const NAME: &str = "CONTACT_RELATIONSHIP_MANAGEMENT_WPM_ORGANIZATION_REF";
    let raw = get(NAME).filter(|v| !v.trim().is_empty())?;
    let raw = raw.trim().to_string();
    let organization = <entity_ref::EntityRef as std::str::FromStr>::from_str(&raw)
        .is_ok_and(|r| r.entity_type == entity_ref::EntityType::Organization);
    if organization {
        Some(raw)
    } else {
        unusable.push(NAME);
        None
    }
}

/// A shared secret: `None` when it is not set or blank, the secret when it is at least
/// [`MIN_WEBHOOK_SECRET`] bytes, and otherwise `None` with `name` recorded in `unusable`, so that
/// start-up refuses (RCA-IN-4) rather than leave the endpoint it guards answering `404`.
fn secret(
    get: &dyn Fn(&str) -> Option<String>,
    name: &'static str,
    unusable: &mut Vec<&'static str>,
) -> Option<String> {
    let raw = get(name).filter(|v| !v.trim().is_empty())?;
    if raw.len() < MIN_WEBHOOK_SECRET {
        unusable.push(name);
        return None;
    }
    Some(raw)
}

/// What a setting named in [`Settings::unusable`] must be. Every one not listed is a number.
fn must_be(name: &str) -> String {
    match name.trim_start_matches("CONTACT_RELATIONSHIP_MANAGEMENT_") {
        "WEBHOOK_SECRET" | "WPM_WEBHOOK_SECRET" | "DO_NOT_CONTACT_KEY" => {
            format!("must be at least {MIN_WEBHOOK_SECRET} bytes")
        }
        "EVENT_TRANSPORT" => "must be `memory` or `outbox`".to_string(),
        "WPM_ORGANIZATION_REF" => "must be an `organization:` reference".to_string(),
        "WEB_FORMS" => "must be a JSON list of valid web forms".to_string(),
        "REQUIRE_AUTH"
        | "PROTECT_OPERATIONAL"
        | "ALLOW_INSECURE"
        | "REQUIRE_FIELD_ENCRYPTION"
        | "REDIS_ALLOW_INSECURE"
        | "MCP_WRITES"
        | "PUBLIC_KB" => "must be 1, true, yes or on, or 0, false, no or off".to_string(),
        "WRITE_AUDIT" => "must be `strict`, or not set".to_string(),
        _ => "must be a number within its range".to_string(),
    }
}

/// The web forms (CRM-R31): none when the setting is not set or blank, the forms when it is a JSON
/// list of forms that each pass [`WebForm::valid`], and otherwise none with the setting recorded in
/// `unusable`, so that start-up refuses (RCA-IN-4) rather than run without a form, or without some
/// of them, that the operator configured.
fn web_forms(
    get: &dyn Fn(&str) -> Option<String>,
    unusable: &mut Vec<&'static str>,
) -> Vec<WebForm> {
    const NAME: &str = "CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORMS";
    let Some(raw) = get(NAME).filter(|v| !v.trim().is_empty()) else {
        return Vec::new();
    };
    match serde_json::from_str::<Vec<WebForm>>(&raw) {
        Ok(forms) if forms.iter().all(WebForm::valid) => forms,
        _ => {
            unusable.push(NAME);
            Vec::new()
        }
    }
}

/// A retention setting, kept as written: not set at all is `None`; a value that is not a whole number
/// of days at or above `floor` is recorded in `unusable` (RCA-IN-4) and not raised to the floor.
fn horizon_setting(
    get: &dyn Fn(&str) -> Option<String>,
    name: &'static str,
    floor: i64,
    unusable: &mut Vec<&'static str>,
) -> Option<String> {
    let raw = get(name)?;
    if !crate::rules::privacy::valid_horizon(&raw, floor) {
        unusable.push(name);
    }
    Some(raw)
}

impl Settings {
    /// Parse the settings from `get`, a `name -> value` function. Unset and
    /// blank are the same; a number that does not parse or lies outside its range
    /// is named in [`Settings::unusable`], and start-up refuses.
    #[must_use]
    #[expect(clippy::too_many_lines, reason = "one field for each setting")]
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Self {
        let text = |name: &str| get(name).filter(|v| !v.trim().is_empty());
        let mut unusable: Vec<&'static str> = Vec::new();
        // Read by the write-audit layer itself; checked here so that start-up refuses a typo.
        let write_audit = "CONTACT_RELATIONSHIP_MANAGEMENT_WRITE_AUDIT";
        if get(write_audit).is_some_and(|v| !v.is_empty() && v != "strict") {
            unusable.push(write_audit);
        }
        Self {
            require_auth: flag(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH",
                &mut unusable,
            ),
            protect_operational: flag(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_PROTECT_OPERATIONAL",
                &mut unusable,
            ),
            allow_insecure: flag(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_ALLOW_INSECURE",
                &mut unusable,
            ),
            require_field_encryption: flag(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_FIELD_ENCRYPTION",
                &mut unusable,
            ),
            upstream_mode: if get("CONTACT_RELATIONSHIP_MANAGEMENT_UPSTREAM_MODE")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("http"))
            {
                Mode::Http
            } else {
                Mode::Stub
            },
            event_retention_days: horizon_setting(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS",
                crate::rules::privacy::EVENT_FLOOR_DAYS,
                &mut unusable,
            ),
            mail_retention_days: horizon_setting(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS",
                crate::rules::privacy::MAIL_FLOOR_DAYS,
                &mut unusable,
            ),
            min_cell_size: number(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_MIN_CELL_SIZE",
                0..=1000,
                5,
                &mut unusable,
            ),
            ppm_service_url: text("CONTACT_RELATIONSHIP_MANAGEMENT_PPM_SERVICE_URL"),
            worker_service_url: text("CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_URL"),
            ppm_service_token: text("CONTACT_RELATIONSHIP_MANAGEMENT_PPM_SERVICE_TOKEN"),
            worker_service_token: text("CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_TOKEN"),
            wpm_organization_ref: organization_ref(get, &mut unusable),
            event_transport: event_transport(get, &mut unusable),
            retention_days: horizon_setting(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS",
                crate::rules::privacy::RETENTION_FLOOR_DAYS,
                &mut unusable,
            ),
            retention_overrides: {
                let raw = text("CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_OVERRIDES");
                if let Ok(map) = crate::rules::privacy::parse_table_overrides(raw.as_deref()) {
                    map
                } else {
                    unusable.push("CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_OVERRIDES");
                    std::collections::BTreeMap::new()
                }
            },
            mail_batch: number(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_BATCH",
                1..=5000,
                200,
                &mut unusable,
            ),
            webhook_secret: secret(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET",
                &mut unusable,
            ),
            wpm_webhook_secret: secret(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_WPM_WEBHOOK_SECRET",
                &mut unusable,
            ),
            mailgun_signing_key: text("CONTACT_RELATIONSHIP_MANAGEMENT_MAILGUN_SIGNING_KEY"),
            mail_dev_domain: text("CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_DEV_DOMAIN")
                .map(|v| v.trim().to_string()),
            paseto_keys: text("CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS"),
            paseto_keys_url: text("CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS_URL")
                .map(|v| v.trim().to_string()),
            paseto_keys_refresh_secs: optional_number(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS_REFRESH_SECS",
                &mut unusable,
            ),
            token_issuer: text("CONTACT_RELATIONSHIP_MANAGEMENT_TOKEN_ISSUER"),
            token_audience: text("CONTACT_RELATIONSHIP_MANAGEMENT_TOKEN_AUDIENCE"),
            abac_policy: text("CONTACT_RELATIONSHIP_MANAGEMENT_ABAC_POLICY"),
            abac_policy_file: text("CONTACT_RELATIONSHIP_MANAGEMENT_ABAC_POLICY_FILE")
                .map(|v| v.trim().to_string()),
            group_persona_map: group_persona_map(get, &mut unusable),
            field_keys: text("CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS"),
            field_keys_file: get("CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS_FILE"),
            do_not_contact_key: secret(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_DO_NOT_CONTACT_KEY",
                &mut unusable,
            ),
            cors_origin: text("CONTACT_RELATIONSHIP_MANAGEMENT_CORS_ORIGIN"),
            redis_url: text("CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL"),
            redis_allow_insecure: flag(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_ALLOW_INSECURE",
                &mut unusable,
            ),
            mcp_writes: flag(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_MCP_WRITES",
                &mut unusable,
            ),
            mcp_allowed_origins: text("CONTACT_RELATIONSHIP_MANAGEMENT_MCP_ALLOWED_ORIGINS")
                .map_or_default(|v| {
                    v.split(',')
                        .map(|o| o.trim().trim_end_matches('/').to_ascii_lowercase())
                        .filter(|o| !o.is_empty())
                        .collect()
                }),
            web_forms: web_forms(get, &mut unusable),
            web_form_client_limit: number(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORM_CLIENT_LIMIT",
                0..=u32::MAX,
                5,
                &mut unusable,
            ),
            web_form_limit: number(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORM_LIMIT",
                0..=u32::MAX,
                300,
                &mut unusable,
            ),
            public_kb: flag(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_KB",
                &mut unusable,
            ),
            public_kb_client_limit: number(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_KB_CLIENT_LIMIT",
                0..=u32::MAX,
                120,
                &mut unusable,
            ),
            attachment_dir: text("CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_DIR")
                .map(|v| v.trim().to_string()),
            attachment_max_bytes: number(
                get,
                "CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_MAX_BYTES",
                1..=100 * 1024 * 1024,
                10 * 1024 * 1024,
                &mut unusable,
            ),
            attachment_scan_command: text(
                "CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_SCAN_COMMAND",
            )
            .map(|v| v.trim().to_string()),
            unusable,
        }
    }

    /// `Err` naming each setting that could not be used, with what it must be, so that start-up stops
    /// (RCA-IN-4). The message names the settings and never their values.
    ///
    /// # Errors
    ///
    /// When [`Settings::unusable`] is not empty.
    pub fn refuse_unusable(&self) -> Result<(), String> {
        if self.unusable.is_empty() {
            Ok(())
        } else {
            let refused: Vec<String> = self
                .unusable
                .iter()
                .map(|name| format!("{name} {}", must_be(name)))
                .collect();
            Err(refused.join("; "))
        }
    }

    /// The settings in the process environment.
    #[must_use]
    pub fn from_env() -> Self {
        // A value that is not valid text is read lossily, so a numeric setting fails to parse and is
        // refused, and is not taken as unset (RCA-IN-2).
        Self::from_lookup(&|name| {
            std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
        })
    }
}

/// A snapshot that can be replaced. The process has one ([`current`]); tests
/// of the holder itself use their own.
struct Holder {
    slot: RwLock<Option<Arc<Settings>>>,
}

impl Holder {
    const fn new() -> Self {
        Self {
            slot: RwLock::new(None),
        }
    }

    /// The snapshot, built from the environment the first time anything asks.
    fn current(&self) -> Arc<Settings> {
        if let Some(settings) = self
            .slot
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            return Arc::clone(settings);
        }
        let mut held = self.slot.write().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(held.get_or_insert_with(|| Arc::new(Settings::from_env())))
    }

    fn install(&self, settings: Settings) {
        *self.slot.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(settings));
    }

    fn update(&self, edit: impl FnOnce(&mut Settings)) {
        let mut next = Settings::clone(&self.current());
        edit(&mut next);
        self.install(next);
    }
}

static PROCESS: Holder = Holder::new();

/// The process's settings: built from the environment the first time anything
/// asks, unless [`install`] got there first.
#[must_use]
pub fn current() -> Arc<Settings> {
    PROCESS.current()
}

/// Replace the process's settings (start-up, and tests).
pub fn install(settings: Settings) {
    PROCESS.install(settings);
}

/// Change the process's settings in place: `edit` gets a copy of the current
/// ones, and the result is installed. Tests use it to set one thing.
pub fn update(edit: impl FnOnce(&mut Settings)) {
    PROCESS.update(edit);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn a_bare_environment_gives_the_safe_defaults() {
        let s = Settings::default();
        assert!(!s.require_auth && !s.protect_operational && !s.allow_insecure);
        assert!(!s.require_field_encryption);
        assert_eq!(s.upstream_mode, Mode::Stub);
        assert_eq!(s.event_transport, EventTransport::Memory);
        assert_eq!(s.mail_batch, 200);
        assert_eq!(s.webhook_secret, None);
        assert_eq!(s.wpm_webhook_secret, None);
        assert_eq!(s.wpm_organization_ref, None);
        assert_eq!(s.paseto_keys, None);
    }

    #[test]
    fn flags_are_lenient_and_everything_else_is_off() {
        for on in ["1", "true", "YES", " on "] {
            assert!(
                Settings::from_lookup(&lookup(&[(
                    "CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH",
                    on
                )]))
                .require_auth,
                "{on:?}"
            );
        }
        for off in ["", "0", "no", "enabled", "2"] {
            assert!(
                !Settings::from_lookup(&lookup(&[(
                    "CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH",
                    off
                )]))
                .require_auth,
                "{off:?}"
            );
        }
    }

    #[test]
    fn a_security_switch_refuses_a_value_it_does_not_know() {
        for name in [
            "REQUIRE_AUTH",
            "PROTECT_OPERATIONAL",
            "ALLOW_INSECURE",
            "REQUIRE_FIELD_ENCRYPTION",
            "REDIS_ALLOW_INSECURE",
            "MCP_WRITES",
            "PUBLIC_KB",
        ] {
            let name = format!("CONTACT_RELATIONSHIP_MANAGEMENT_{name}");
            let read = |value: &str| Settings::from_lookup(&lookup(&[(&name, value)]));
            for known in ["", "1", "true", "YES", " on ", "0", "False", "no", "off"] {
                assert_eq!(read(known).refuse_unusable(), Ok(()), "{name}={known:?}");
            }
            for unknown in ["enabled", "truthy", "2", "y"] {
                assert_eq!(
                    read(unknown).refuse_unusable(),
                    Err(format!(
                        "{name} must be 1, true, yes or on, or 0, false, no or off"
                    )),
                    "{name}={unknown:?}"
                );
            }
        }
        let name = "CONTACT_RELATIONSHIP_MANAGEMENT_WRITE_AUDIT";
        let read = |value: &str| Settings::from_lookup(&lookup(&[(name, value)]));
        for known in ["", "strict"] {
            assert_eq!(read(known).refuse_unusable(), Ok(()), "{known:?}");
        }
        for unknown in ["Strict", "1", "on"] {
            assert_eq!(
                read(unknown).refuse_unusable(),
                Err(format!("{name} must be `strict`, or not set")),
                "{unknown:?}"
            );
        }
    }

    #[test]
    fn web_forms_are_read_from_json_and_a_bad_list_is_refused() {
        let json = r#"[
            {"slug": "news", "origins": ["https://a.example/"], "purpose": "newsletter", "consent_jurisdiction": "XB-01"},
            {"slug": "plain", "origins": ["https://a.example"]}
        ]"#;
        let s = Settings::from_lookup(&lookup(&[(
            "CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORMS",
            json,
        )]));
        let slugs: Vec<&str> = s.web_forms.iter().map(|f| f.slug.as_str()).collect();
        assert_eq!(slugs, ["news", "plain"]);
        assert_eq!(
            s.web_forms[0].consent_jurisdiction.as_deref(),
            Some("XB-01")
        );
        assert_eq!(s.web_forms[1].consent_jurisdiction, None);
        assert_eq!(s.web_forms[1].purpose, "marketing");
        assert!(s.web_forms[0].allows("HTTPS://A.example"));
        assert!(!s.web_forms[0].allows("https://a.example.evil.test"));
        assert_eq!((s.web_form_client_limit, s.web_form_limit), (5, 300));
        // The public knowledge base is off until asked for, with a limit of 120 a minute.
        assert!(!s.public_kb);
        assert_eq!(s.public_kb_client_limit, 120);
        let on = Settings::from_lookup(&lookup(&[
            ("CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_KB", "yes"),
            (
                "CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_KB_CLIENT_LIMIT",
                "7",
            ),
        ]));
        assert!(on.public_kb);
        assert_eq!(on.public_kb_client_limit, 7);
        assert!(s.unusable.is_empty());
        // Not JSON, or one form that is not valid among good ones: no forms, and the setting is
        // named so that start-up refuses (RCA-IN-4). Before, the bad ones were quietly left out.
        for bad in [
            "news=https://a",
            r#"[{"slug": "news", "origins": ["https://a.example"]}, {"slug": "Bad Slug", "origins": ["https://a.example"]}]"#,
            r#"[{"slug": "no-origin", "origins": []}]"#,
            r#"[{"slug": "odd-purpose", "origins": ["https://a.example"], "purpose": "spam"}]"#,
            r#"[{"slug":"bad-code","origins":["https://a.example"],"consent_jurisdiction":"xa"}]"#,
            r#"[{"slug":"blank-code","origins":["https://a.example"],"consent_jurisdiction":""}]"#,
        ] {
            let broken = Settings::from_lookup(&lookup(&[(
                "CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORMS",
                bad,
            )]));
            assert!(broken.web_forms.is_empty(), "{bad}");
            assert_eq!(
                broken.unusable,
                ["CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORMS"],
                "{bad}"
            );
        }
    }

    #[test]
    fn a_blank_value_is_the_same_as_unset() {
        let s = Settings::from_lookup(&lookup(&[
            ("CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS", "  "),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_ABAC_POLICY", ""),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL", " "),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_MAILGUN_SIGNING_KEY", "\t"),
        ]));
        assert_eq!(s.paseto_keys, None);
        assert_eq!(s.abac_policy, None);
        assert_eq!(s.redis_url, None);
        assert_eq!(s.mailgun_signing_key, None);
    }

    /// a number outside its range, or not a number, is named for start-up to refuse; it
    /// is neither moved to a bound nor quietly defaulted.
    #[test]
    fn a_numeric_setting_out_of_range_or_junk_is_named_unusable() {
        let batch = "CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_BATCH";
        let cell = "CONTACT_RELATIONSHIP_MANAGEMENT_MIN_CELL_SIZE";
        let bytes = "CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_MAX_BYTES";
        let get = |key: &str, v: &str| Settings::from_lookup(&lookup(&[(key, v)]));
        // In range, at both ends: used, and nothing is named.
        for (key, v) in [
            (batch, "50"),
            (batch, "1"),
            (batch, "5000"),
            (cell, "0"),
            (cell, "1000"),
            (bytes, "1"),
            (bytes, "104857600"),
        ] {
            assert!(get(key, v).unusable.is_empty(), "{key}={v}");
        }
        assert_eq!(get(batch, "5000").mail_batch, 5000);
        assert_eq!(get(cell, "1000").min_cell_size, 1000);
        assert_eq!(get(bytes, "104857600").attachment_max_bytes, 104_857_600);
        // Not set at all is the default and not an error; a blank value is supplied and invalid.
        assert!(Settings::default().unusable.is_empty());
        assert_eq!(get(batch, "").unusable, vec![batch]);
        for (key, bad) in [
            ("CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORM_LIMIT", "many"),
            (
                "CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORM_CLIENT_LIMIT",
                "-1",
            ),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_KB_CLIENT_LIMIT", ""),
            (
                "CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS_REFRESH_SECS",
                "soon",
            ),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS", "29"),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS", "6"),
            (
                "CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS",
                "junk",
            ),
        ] {
            assert_eq!(get(key, bad).unusable, vec![key], "{key}={bad}");
        }
        for (key, good) in [
            ("CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORM_LIMIT", "0"),
            (
                "CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS_REFRESH_SECS",
                "0",
            ),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS", "30"),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS", "7"),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS", "400"),
        ] {
            assert!(get(key, good).unusable.is_empty(), "{key}={good}");
        }
        assert_eq!(get(batch, "  ").unusable, vec![batch]);
        // Out of range, or not a number: named.
        for (key, v) in [
            (batch, "0"),
            (batch, "-5"),
            (batch, "5001"),
            (batch, "lots"),
            (cell, "-1"),
            (cell, "1001"),
            (bytes, "0"),
            (bytes, "104857601"),
        ] {
            assert_eq!(get(key, v).unusable, vec![key], "{key}={v}");
        }
    }

    #[test]
    fn the_event_transport_is_memory_unset_and_a_junk_one_is_refused() {
        let name = "CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_TRANSPORT";
        let get = |v: &str| Settings::from_lookup(&lookup(&[(name, v)]));
        assert_eq!(Settings::default().event_transport, EventTransport::Memory);
        assert!(Settings::default().unusable.is_empty());
        assert_eq!(get(" Outbox ").event_transport, EventTransport::Outbox);
        assert!(get("memory").unusable.is_empty());
        for bad in ["", "junk", "kafka"] {
            assert_eq!(get(bad).unusable, vec![name], "{bad:?}");
        }
    }

    #[test]
    fn start_up_names_the_settings_it_refuses_and_never_their_values() {
        assert_eq!(Settings::default().refuse_unusable(), Ok(()));
        let bad = Settings::from_lookup(&lookup(&[
            ("CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_BATCH", "99999999"),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORM_LIMIT", "many"),
        ]));
        let refused = bad.refuse_unusable().unwrap_err();
        assert!(
            refused.contains("MAIL_BATCH") && refused.contains("WEB_FORM_LIMIT"),
            "{refused}"
        );
        assert!(
            !refused.contains("99999999") && !refused.contains("many"),
            "{refused}"
        );
    }

    #[test]
    fn a_refused_setting_that_is_not_a_number_is_not_called_one() {
        for (name, value, must) in [
            ("EVENT_TRANSPORT", "kafka", "must be `memory` or `outbox`"),
            (
                "WPM_ORGANIZATION_REF",
                "Acme",
                "must be an `organization:` reference",
            ),
            ("WEB_FORMS", "{}", "must be a JSON list of valid web forms"),
            ("MAIL_BATCH", "many", "must be a number within its range"),
        ] {
            let name = format!("CONTACT_RELATIONSHIP_MANAGEMENT_{name}");
            let refused = Settings::from_lookup(&lookup(&[(&name, value)]));
            assert_eq!(refused.refuse_unusable(), Err(format!("{name} {must}")));
        }
    }

    #[test]
    fn a_short_webhook_secret_is_refused() {
        let short = "x".repeat(MIN_WEBHOOK_SECRET - 1);
        let long = "x".repeat(MIN_WEBHOOK_SECRET);
        assert_eq!(
            Settings::from_lookup(&lookup(&[(
                "CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET",
                &short
            )]))
            .webhook_secret,
            None
        );
        assert_eq!(
            Settings::from_lookup(&lookup(&[(
                "CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET",
                &long
            )]))
            .webhook_secret,
            Some(long.clone())
        );
        // The worker service's secret is its own setting, with the same floor (CRM-R92).
        let wpm = |v: &str| {
            Settings::from_lookup(&lookup(&[(
                "CONTACT_RELATIONSHIP_MANAGEMENT_WPM_WEBHOOK_SECRET",
                v,
            )]))
            .wpm_webhook_secret
        };
        assert_eq!(wpm(&short), None);
        assert_eq!(wpm(&long), Some(long.clone()));
        // So is the key of the fingerprints an erasure keeps (CRM-T379).
        let fingerprints = |v: &str| {
            Settings::from_lookup(&lookup(&[(
                "CONTACT_RELATIONSHIP_MANAGEMENT_DO_NOT_CONTACT_KEY",
                v,
            )]))
        };
        assert_eq!(fingerprints(&short).unusable.len(), 1);
        assert_eq!(fingerprints(&long).do_not_contact_key, Some(long.clone()));
        // A short secret is named so that start-up refuses (RCA-IN-4); a blank one is unset.
        for name in [
            "CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET",
            "CONTACT_RELATIONSHIP_MANAGEMENT_WPM_WEBHOOK_SECRET",
            "CONTACT_RELATIONSHIP_MANAGEMENT_DO_NOT_CONTACT_KEY",
        ] {
            let refused = Settings::from_lookup(&lookup(&[(name, &short)]));
            assert_eq!(refused.unusable, [name]);
            assert_eq!(
                refused.refuse_unusable(),
                Err(format!("{name} must be at least 32 bytes"))
            );
            assert!(
                Settings::from_lookup(&lookup(&[(name, "  ")]))
                    .unusable
                    .is_empty()
            );
            assert!(
                Settings::from_lookup(&lookup(&[(name, &long)]))
                    .unusable
                    .is_empty()
            );
        }
        assert_eq!(
            Settings::from_lookup(&lookup(&[(
                "CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET",
                &long
            )]))
            .wpm_webhook_secret,
            None,
            "the provider secret does not open the worker service's route"
        );
    }

    #[test]
    fn modes_transports_and_numbers_parse() {
        let s = Settings::from_lookup(&lookup(&[
            ("CONTACT_RELATIONSHIP_MANAGEMENT_UPSTREAM_MODE", " HTTP "),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_TRANSPORT", "Outbox"),
            (
                "CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS_REFRESH_SECS",
                " 0 ",
            ),
            (
                "CONTACT_RELATIONSHIP_MANAGEMENT_ABAC_POLICY_FILE",
                " /etc/crm/policy.json ",
            ),
        ]));
        assert_eq!(s.upstream_mode, Mode::Http);
        assert_eq!(s.event_transport, EventTransport::Outbox);
        assert_eq!(s.paseto_keys_refresh_secs, Some(0));
        assert_eq!(s.abac_policy_file.as_deref(), Some("/etc/crm/policy.json"));
        let junk = Settings::from_lookup(&lookup(&[(
            "CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS_REFRESH_SECS",
            "soon",
        )]));
        assert_eq!(junk.paseto_keys_refresh_secs, None);
    }

    #[test]
    fn update_changes_one_setting_and_keeps_the_rest() {
        let holder = Holder::new();
        holder.install(Settings::from_lookup(&lookup(&[(
            "CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_BATCH",
            "7",
        )])));
        holder.update(|s| s.require_auth = true);
        let now = holder.current();
        assert!(now.require_auth);
        assert_eq!(now.mail_batch, 7);
    }

    #[test]
    fn a_snapshot_taken_before_an_update_does_not_change() {
        let holder = Holder::new();
        holder.install(Settings::default());
        let before = holder.current();
        holder.update(|s| s.require_auth = true);
        assert!(!before.require_auth);
        assert!(holder.current().require_auth);
    }

    #[test]
    fn the_employment_checks_organization_must_be_an_organization_reference() {
        let org = |v: &str| {
            Settings::from_lookup(&lookup(&[(
                "CONTACT_RELATIONSHIP_MANAGEMENT_WPM_ORGANIZATION_REF",
                v,
            )]))
            .wpm_organization_ref
        };
        let good = "organization:0c4f1e2a-0000-4000-8000-0000000000aa";
        assert_eq!(org(good), Some(good.to_string()));
        assert_eq!(org(&format!("  {good} ")), Some(good.to_string()));
        assert_eq!(org("person:0c4f1e2a-0000-4000-8000-0000000000aa"), None);
        assert_eq!(org("Acme Ltd"), None);
        assert_eq!(org("  "), None);
        // Not an organization reference: named so that start-up refuses (RCA-IN-4); blank is unset.
        let unusable = |v: &str| {
            Settings::from_lookup(&lookup(&[(
                "CONTACT_RELATIONSHIP_MANAGEMENT_WPM_ORGANIZATION_REF",
                v,
            )]))
            .unusable
        };
        assert_eq!(
            unusable("Acme Ltd"),
            ["CONTACT_RELATIONSHIP_MANAGEMENT_WPM_ORGANIZATION_REF"]
        );
        assert_eq!(
            unusable("person:0c4f1e2a-0000-4000-8000-0000000000aa"),
            ["CONTACT_RELATIONSHIP_MANAGEMENT_WPM_ORGANIZATION_REF"]
        );
        assert!(unusable("  ").is_empty());
        assert!(unusable(good).is_empty());
    }

    #[test]
    fn web_form_sensitive_concerns_notice_and_url_are_validated() {
        let base = WebForm {
            slug: "contact".into(),
            origins: vec!["https://www.example.org".into()],
            purpose: "marketing".into(),
            sequence: None,
            consent_jurisdiction: None,
            sensitive_concerns_notice: None,
            sensitive_concerns_url: None,
        };
        assert!(base.valid());

        let with_valid = WebForm {
            sensitive_concerns_notice: Some(
                "Send confidential concerns to our safeguarding desk.".into(),
            ),
            sensitive_concerns_url: Some("https://support.example.org/confidential".into()),
            ..base.clone()
        };
        assert!(with_valid.valid());

        for bad_notice in ["   ", "line1\nline2", &"x".repeat(501)] {
            let f = WebForm {
                sensitive_concerns_notice: Some(bad_notice.into()),
                ..base.clone()
            };
            assert!(!f.valid(), "notice {bad_notice:?} should be rejected");
        }
        for bad_url in [
            "http://insecure.example.org/help",
            "https://user:pass@example.org/help",
            "not-a-url",
        ] {
            let f = WebForm {
                sensitive_concerns_url: Some(bad_url.into()),
                ..base.clone()
            };
            assert!(!f.valid(), "url {bad_url:?} should be rejected");
        }
    }

    #[test]
    fn group_persona_map_parses_valid_entries_and_rejects_reserved_or_malformed() {
        let valid = r#"{
            "entra-crm-managers": { "manager": ["true"] },
            "entra-crm-support": { "support": ["true"], "team": ["alpha"] }
        }"#;
        let s = Settings::from_lookup(&lookup(&[(
            "CONTACT_RELATIONSHIP_MANAGEMENT_GROUP_PERSONA_MAP",
            valid,
        )]));
        assert!(s.unusable.is_empty(), "{:?}", s.unusable);
        assert_eq!(
            s.group_persona_map["entra-crm-managers"]["manager"],
            vec!["true"]
        );
        assert_eq!(
            s.group_persona_map["entra-crm-support"]["team"],
            vec!["alpha"]
        );

        for bad in [
            "not-json",
            r#"{"": {"manager": ["true"]}}"#,
            r#"{"empty-attrs": {}}"#,
            r#"{"forged-bg": {"env.break_glass": ["true"]}}"#,
            r#"{"forged-owner": {"resource.owner": ["u1"]}}"#,
            r#"{"forged-svc": {"svc": ["true"]}}"#,
            r#"{"forged-groups": {"groups": ["admins"]}}"#,
            r#"{"blank-val": {"manager": ["  "]}}"#,
            r#"{"empty-vals": {"manager": []}}"#,
            "{\"bad\\ngroup\": {\"manager\": [\"true\"]}}",
            "{\"g\": {\"bad\\tkey\": [\"true\"]}}",
            "{\"g\": {\"manager\": [\"bad\\rval\"]}}",
        ] {
            let broken = Settings::from_lookup(&lookup(&[(
                "CONTACT_RELATIONSHIP_MANAGEMENT_GROUP_PERSONA_MAP",
                bad,
            )]));
            assert!(broken.group_persona_map.is_empty(), "{bad}");
            assert_eq!(
                broken.unusable,
                ["CONTACT_RELATIONSHIP_MANAGEMENT_GROUP_PERSONA_MAP"],
                "{bad}"
            );
        }
    }
}
