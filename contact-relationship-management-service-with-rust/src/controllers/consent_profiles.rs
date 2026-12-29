//! Administrator API for consent jurisdictions, append-only profile parameter rows, and
//! acknowledgements (CRM-T166, CRM-D21): `/api/consent-profiles`.
//!
//! Every route under `/api/consent-profiles` is in [`crate::auth::policy::ADMIN_ONLY_PREFIXES`],
//! so only an administrator or service caller (`Action::Destructive`) may read or write them.
//! Profile rows and acknowledgements are append-only (enforced by PostgreSQL triggers as well as
//! the API) and every write is audited in its mutation transaction.

use std::collections::BTreeMap;

use axa::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::views::owner_of;
use crate::arith::OrOverflow;
use crate::auth::MaybeAuthUser;
use crate::clock;
use crate::consent_profiles as store;
use crate::db;
use crate::json::Json;
use crate::models::audit_logs::Model as Audit;
use crate::rules::consent_regime::{
    self as regime, ChainError, Combine, Layer, Link, Shape, Status,
};
use crate::rules::tokens::DEFAULT_PURPOSE;
use crate::validation::Problems;

/// One parameter in the fixed registry, serialized for administrators and the UI.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentRegistryParameter")]
pub(crate) struct RegistryParameter {
    /// The parameter key.
    key: &'static str,
    /// `token`, `days`, or `labels`.
    shape: &'static str,
    /// Allowed tokens (strictest first) when `shape` is `token`.
    tokens: Option<Vec<&'static str>>,
    /// Maximum allowed whole days when `shape` is `days`.
    max_days: Option<i64>,
    /// How layers combine: `most_specific`, `strictest`, or `strictest_max`.
    combine: &'static str,
    /// What the parameter governs.
    meaning: &'static str,
}

impl From<&'static regime::Parameter> for RegistryParameter {
    fn from(entry: &'static regime::Parameter) -> Self {
        let (shape, tokens, max_days) = match entry.shape {
            Shape::Token(list) => ("token", Some(list.to_vec()), None),
            Shape::Days => ("days", None, Some(regime::MAX_DAYS)),
            Shape::Labels => ("labels", None, None),
        };
        let combine = match entry.combine {
            Combine::MostSpecific => "most_specific",
            Combine::Strictest => "strictest",
            Combine::StrictestMax => "strictest_max",
        };
        Self {
            key: entry.key,
            shape,
            tokens,
            max_days,
            combine,
            meaning: entry.meaning,
        }
    }
}

/// One registered jurisdiction code.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentJurisdiction")]
pub(crate) struct ConsentJurisdiction {
    /// The jurisdiction code (for example `XA` or `XB-01`).
    code: String,
    /// `supranational`, `national`, or `subnational`.
    layer: String,
    /// The next wider registered code, if any.
    parent: Option<String>,
    /// Optional human label.
    name: Option<String>,
    /// When the code was last set.
    updated_at: crate::time::Timestamp,
    /// Who last set it.
    set_by: Option<String>,
}

/// One append-only consent profile parameter row.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentProfileRow")]
pub(crate) struct ConsentProfileRow {
    /// Monotonic recording order (`seq`).
    id: i64,
    /// The registered jurisdiction code.
    code: String,
    /// The registry parameter key.
    key: String,
    /// The validated parameter value.
    value: serde_json::Value,
    /// First day in force.
    effective_from: crate::time::Date,
    /// Last day in force, if any.
    effective_to: Option<crate::time::Date>,
    /// Citation or description of what the row rests on.
    source: String,
    /// When the source was checked whole; required when `status` is `read`.
    checked_on: Option<crate::time::Date>,
    /// `read`, `unverified`, or `example`.
    status: String,
    /// When the row was recorded.
    recorded_at: crate::time::Timestamp,
    /// Who recorded it.
    recorded_by: Option<String>,
}

/// One append-only acknowledgement of a code's `example` or `unverified` rows.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentProfileAcknowledgement")]
pub(crate) struct ConsentProfileAcknowledgement {
    /// Monotonic acknowledgement id.
    id: i64,
    /// The registered jurisdiction code.
    code: String,
    /// The last profile row id this acknowledgement covers.
    through_id: i64,
    /// When it was acknowledged.
    acknowledged_at: crate::time::Timestamp,
    /// Who acknowledged it.
    acknowledged_by: Option<String>,
}

/// `GET /api/consent-profiles` response.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentProfilesView")]
pub(crate) struct ConsentProfilesView {
    /// The fixed parameter registry.
    registry: Vec<RegistryParameter>,
    /// Registered jurisdiction codes, ordered by code.
    jurisdictions: Vec<ConsentJurisdiction>,
    /// Append-only profile parameter rows, oldest first.
    rows: Vec<ConsentProfileRow>,
    /// Append-only acknowledgements, oldest first.
    acknowledgements: Vec<ConsentProfileAcknowledgement>,
}

/// `PUT /api/consent-profiles/jurisdictions` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentJurisdictionPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct ConsentJurisdictionPayload {
    /// Jurisdiction code (`2-3` uppercase ASCII letters/digits, optionally `-` and `1-3` more).
    code: String,
    /// `supranational`, `national`, or `subnational`.
    layer: String,
    /// Optional registered parent jurisdiction code.
    parent: Option<String>,
    /// Optional human label (up to 200 characters).
    name: Option<String>,
}

/// `POST /api/consent-profiles/rows` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentProfileRowPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct ConsentProfileRowPayload {
    /// Registered jurisdiction code.
    code: String,
    /// Parameter key from the registry.
    key: String,
    /// Value matching the parameter's shape.
    value: serde_json::Value,
    /// First day in force.
    effective_from: crate::time::Date,
    /// Optional last day in force (on or after `effective_from`).
    effective_to: Option<crate::time::Date>,
    /// Citation or description of what the row rests on.
    source: String,
    /// Date checked whole; required when `status` is `read`.
    checked_on: Option<crate::time::Date>,
    /// `read`, `unverified`, or `example`.
    status: String,
}

/// `POST /api/consent-profiles/acknowledgements` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentProfileAcknowledgementPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct ConsentProfileAcknowledgementPayload {
    /// Registered jurisdiction code.
    code: String,
    /// Existing row id for `code` through which `example` and `unverified` rows are acknowledged.
    through_id: i64,
}

/// `GET /api/consent-profiles` — read the parameter registry, registered jurisdictions,
/// append-only profile rows, and acknowledgements.
#[debug_handler]
async fn list(State(ctx): State<AppContext>) -> Result<Response> {
    let pool = db::pool(&ctx);
    let jurisdictions = sqlx::query_as!(
        ConsentJurisdiction,
        "SELECT code, layer, parent, name, updated_at, set_by \
         FROM consent_jurisdictions ORDER BY code"
    )
    .fetch_all(pool)
    .await?;
    let rows = sqlx::query_as!(
        ConsentProfileRow,
        "SELECT id, code, key, value, effective_from, effective_to, source, checked_on, \
                status, recorded_at, recorded_by \
         FROM consent_profile_rows ORDER BY id"
    )
    .fetch_all(pool)
    .await?;
    let acknowledgements = sqlx::query_as!(
        ConsentProfileAcknowledgement,
        "SELECT id, code, through_id, acknowledged_at, acknowledged_by \
         FROM consent_profile_acknowledgements ORDER BY id"
    )
    .fetch_all(pool)
    .await?;
    let registry = regime::REGISTRY
        .iter()
        .map(RegistryParameter::from)
        .collect();
    format::json(ConsentProfilesView {
        registry,
        jurisdictions,
        rows,
        acknowledgements,
    })
}

fn validate_jurisdiction_payload(payload: &ConsentJurisdictionPayload) -> Result<Layer> {
    let mut problems = Problems::new();
    let code_valid = regime::valid_code(&payload.code);
    if !code_valid {
        problems.push_field(
            "code",
            "code must be 2 to 3 uppercase letters or digits, optionally - and 1 to 3 more",
        );
    }
    let layer = Layer::parse(&payload.layer);
    match layer {
        None => problems.push_field(
            "layer",
            "layer must be one of supranational, national, subnational",
        ),
        Some(parsed) if code_valid && !regime::layer_fits(&payload.code, parsed) => {
            problems.push_field(
                "layer",
                "subdivision codes (with -) must use layer subnational, and other codes cannot",
            );
        }
        Some(_) => {}
    }
    if let Some(parent) = payload.parent.as_deref() {
        if !regime::valid_code(parent) {
            problems.push_field("parent", "parent must be a valid jurisdiction code");
        } else if parent == payload.code {
            problems.push_field("parent", "parent cannot be the code itself");
        }
    }
    if let Some(name) = payload.name.as_deref() {
        if name.trim().is_empty() {
            problems.push_field("name", "name cannot be blank");
        }
        if name.chars().count() > 200 {
            problems.push_field("name", "name exceeds 200 characters");
        }
        if name.chars().any(char::is_control) {
            problems.push_field("name", "name contains a control character");
        }
    }
    problems.finish()?;
    layer.ok_or_else(|| super::unprocessable("invalid jurisdiction layer"))
}

/// `PUT /api/consent-profiles/jurisdictions` — register or update a jurisdiction code.
#[debug_handler]
async fn upsert_jurisdiction(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<ConsentJurisdictionPayload>,
) -> Result<Response> {
    let layer = validate_jurisdiction_payload(&payload)?;
    let who = owner_of(&caller)?;
    let now = clock::now();
    let mut txn = db::pool(&ctx).begin().await?;
    let existing = sqlx::query!(
        "SELECT code, layer, parent FROM consent_jurisdictions ORDER BY code FOR UPDATE"
    )
    .fetch_all(&mut *txn)
    .await?;
    if let Some(parent) = payload.parent.as_deref()
        && !existing.iter().any(|row| row.code == parent)
    {
        return Err(super::invalid_field(
            "parent",
            "parent must be a registered jurisdiction code",
        ));
    }
    let mut links: Vec<Link> = existing
        .into_iter()
        .filter(|row| row.code != payload.code)
        .map(|row| Link {
            code: row.code,
            layer: Layer::parse(&row.layer).unwrap_or(Layer::National),
            parent: row.parent,
        })
        .collect();
    links.push(Link {
        code: payload.code.clone(),
        layer,
        parent: payload.parent.clone(),
    });
    for link in &links {
        if let Err(err) = regime::chain(&link.code, &links) {
            let (field, message) = match err {
                ChainError::BadCode(_) => ("parent", "parent must be a valid jurisdiction code"),
                ChainError::Cycle(_) => ("parent", "parent would introduce a cycle"),
                ChainError::LayerOrder(_) => {
                    ("layer", "parent layer cannot be narrower than its child")
                }
                ChainError::TooLong => (
                    "parent",
                    "jurisdiction chain exceeds the maximum depth of 8",
                ),
            };
            return Err(super::invalid_field(field, message));
        }
    }
    let row = sqlx::query_as!(
        ConsentJurisdiction,
        "INSERT INTO consent_jurisdictions (code, layer, parent, name, updated_at, set_by) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (code) DO UPDATE SET \
           layer = EXCLUDED.layer, \
           parent = EXCLUDED.parent, \
           name = EXCLUDED.name, \
           updated_at = EXCLUDED.updated_at, \
           set_by = EXCLUDED.set_by \
         RETURNING code, layer, parent, name, updated_at, set_by",
        payload.code,
        layer.as_str(),
        payload.parent,
        payload.name,
        now,
        who,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "consent_jurisdiction",
        Uuid::nil(),
        "set",
        caller.actor(),
        Some(serde_json::json!({
            "code": row.code,
            "layer": row.layer,
            "parent": row.parent,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(row)
}

/// `POST /api/consent-profiles/rows` — append a dated, sourced profile parameter row.
#[debug_handler]
async fn record_row(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<ConsentProfileRowPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    if !regime::valid_code(&payload.code) {
        problems.push_field("code", "code must be a registered jurisdiction code");
    }
    let canonical = match regime::parameter(&payload.key) {
        None => {
            problems.push_field(
                "key",
                format!("{} is not in the parameter registry", payload.key),
            );
            None
        }
        Some(entry) => match regime::validate_entry(entry, &payload.value) {
            Ok(value) => Some(value),
            Err(why) => {
                problems.push_field("value", why);
                None
            }
        },
    };
    if let Some(to) = payload.effective_to
        && to < payload.effective_from
    {
        problems.push_field(
            "effective_to",
            "effective_to must be on or after effective_from",
        );
    }
    problems.require_text("source", &payload.source);
    let status = Status::parse(&payload.status);
    match status {
        None => problems.push_field("status", "status must be one of read, unverified, example"),
        Some(Status::Read) if payload.checked_on.is_none() => {
            problems.push_field("checked_on", "checked_on is required when status is read");
        }
        Some(_) => {}
    }
    problems.finish()?;
    let (Some(canonical), Some(status)) = (canonical, status) else {
        return Err(super::unprocessable("invalid consent profile row"));
    };
    let stored_value = serde_json::to_value(&canonical)
        .map_err(|_| Error::string("the parameter value could not be serialized"))?;
    let who = owner_of(&caller)?;
    let now = clock::now();
    let mut txn = db::pool(&ctx).begin().await?;
    if !crate::consent_profiles::registered_jurisdiction(&mut *txn, &payload.code).await? {
        return Err(super::invalid_field(
            "code",
            "code must be a registered jurisdiction code",
        ));
    }
    let row = sqlx::query_as!(
        ConsentProfileRow,
        "INSERT INTO consent_profile_rows \
         (code, key, value, effective_from, effective_to, source, checked_on, status, recorded_at, recorded_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
         RETURNING id, code, key, value, effective_from, effective_to, source, checked_on, \
                   status, recorded_at, recorded_by",
        payload.code,
        payload.key,
        stored_value,
        payload.effective_from,
        payload.effective_to,
        payload.source.trim(),
        payload.checked_on,
        status.as_str(),
        now,
        who,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "consent_profile_row",
        Uuid::nil(),
        "recorded",
        caller.actor(),
        Some(serde_json::json!({
            "id": row.id,
            "code": row.code,
            "key": row.key,
            "status": row.status,
            "effective_from": row.effective_from,
            "effective_to": row.effective_to,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(row)
}

/// `POST /api/consent-profiles/acknowledgements` — append an administrator acknowledgement
/// covering a code's `example` and `unverified` rows through `through_id`.
#[debug_handler]
async fn acknowledge(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<ConsentProfileAcknowledgementPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    if !regime::valid_code(&payload.code) {
        problems.push_field("code", "code must be a registered jurisdiction code");
    }
    if payload.through_id < 1 {
        problems.push_field("through_id", "through_id must be a positive row id");
    }
    problems.finish()?;
    let who = owner_of(&caller)?;
    let now = clock::now();
    let mut txn = db::pool(&ctx).begin().await?;
    if !crate::consent_profiles::registered_jurisdiction(&mut *txn, &payload.code).await? {
        return Err(super::invalid_field(
            "code",
            "code must be a registered jurisdiction code",
        ));
    }
    let exists = sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM consent_profile_rows WHERE code = $1 AND id = $2) AS \"found!\"",
        payload.code,
        payload.through_id,
    )
    .fetch_one(&mut *txn)
    .await?;
    if !exists {
        return Err(super::invalid_field(
            "through_id",
            "through_id must name an existing profile row for this code",
        ));
    }
    let row = sqlx::query_as!(
        ConsentProfileAcknowledgement,
        "INSERT INTO consent_profile_acknowledgements (code, through_id, acknowledged_at, acknowledged_by) \
         VALUES ($1, $2, $3, $4) \
         RETURNING id, code, through_id, acknowledged_at, acknowledged_by",
        payload.code,
        payload.through_id,
        now,
        who,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "consent_profile_acknowledgement",
        Uuid::nil(),
        "acknowledged",
        caller.actor(),
        Some(serde_json::json!({
            "id": row.id,
            "code": row.code,
            "through_id": row.through_id,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(row)
}

/// `PUT /api/consent-purposes` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentPurposePayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct ConsentPurposePayload {
    /// Lowercase purpose key (1 to 64 ASCII letters, digits, `_` or `-`, starting with a letter).
    key: String,
    /// Localized purpose names by BCP 47 language tag; must include `"en"`.
    names: BTreeMap<String, String>,
    /// Localized purpose descriptions by BCP 47 language tag.
    descriptions: BTreeMap<String, String>,
    /// Whether new campaigns, sequences, and preference-page opt-ins may use this purpose.
    /// `marketing` cannot be retired.
    active: bool,
    /// Whether a soft opt-in regime may apply to this purpose (CRM-D21 decision 5).
    soft_opt_in_eligible: bool,
}

fn valid_purpose_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes.first().is_some_and(u8::is_ascii_lowercase)
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
}

fn valid_locale_tag(tag: &str) -> bool {
    (2..=35).contains(&tag.len())
        && tag.split('-').all(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
        })
}

fn validate_localized_map(
    field: &str,
    map: &BTreeMap<String, String>,
    require_en: bool,
    max_len: usize,
    problems: &mut Problems,
) -> BTreeMap<String, String> {
    if map.len() > 64 {
        problems.push_field(field, format!("{field} may list at most 64 locales"));
    }
    if require_en && !map.contains_key("en") {
        problems.push_field(field, format!("{field} must include an English (en) entry"));
    }
    let mut cleaned = BTreeMap::new();
    for (tag, raw) in map {
        let trimmed = raw.trim();
        if !valid_locale_tag(tag)
            || trimmed.is_empty()
            || trimmed.chars().count() > max_len
            || trimmed.chars().any(char::is_control)
        {
            problems.push_field(
                field,
                format!(
                    "{field} must map valid language tags to single-line text of 1 to {max_len} characters"
                ),
            );
            break;
        }
        cleaned.insert(tag.clone(), trimmed.to_string());
    }
    cleaned
}

/// `GET /api/consent-purposes` — list all consent purposes in position order.
#[debug_handler]
async fn list_purposes(State(ctx): State<AppContext>) -> Result<Response> {
    format::json(store::purposes(db::pool(&ctx)).await?)
}

async fn ensure_default_purposes(txn: &mut sqlx::PgConnection) -> Result<()> {
    let any = sqlx::query_scalar!("SELECT EXISTS (SELECT 1 FROM consent_purposes) AS \"found!\"")
        .fetch_one(&mut *txn)
        .await?;
    if any {
        return Ok(());
    }
    for def in store::default_purposes() {
        let names = serde_json::to_value(&def.names)
            .map_err(|_| Error::string("default purpose names could not be serialized"))?;
        let descriptions = serde_json::to_value(&def.descriptions)
            .map_err(|_| Error::string("default purpose descriptions could not be serialized"))?;
        sqlx::query!(
            "INSERT INTO consent_purposes \
             (key, position, names, descriptions, active, soft_opt_in_eligible) \
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (key) DO NOTHING",
            def.key,
            def.position,
            names,
            descriptions,
            def.active,
            def.soft_opt_in_eligible,
        )
        .execute(&mut *txn)
        .await?;
    }
    Ok(())
}

/// `PUT /api/consent-purposes` — create, update, or retire a consent purpose (admin/service only).
#[debug_handler]
async fn upsert_purpose(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<ConsentPurposePayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    if !valid_purpose_key(&payload.key) {
        problems.push_field(
            "key",
            "key must be 1 to 64 lowercase ASCII letters, digits, _ or -, starting with a letter",
        );
    }
    if payload.key == DEFAULT_PURPOSE && !payload.active {
        problems.push_field(
            "active",
            "marketing is the default purpose and cannot be retired",
        );
    }
    let names = validate_localized_map("names", &payload.names, true, 120, &mut problems);
    let descriptions = validate_localized_map(
        "descriptions",
        &payload.descriptions,
        false,
        500,
        &mut problems,
    );
    problems.finish()?;
    let names_json = serde_json::to_value(&names)
        .map_err(|_| Error::string("purpose names could not be serialized"))?;
    let descriptions_json = serde_json::to_value(&descriptions)
        .map_err(|_| Error::string("purpose descriptions could not be serialized"))?;
    let who = owner_of(&caller)?;
    let now = clock::now();
    let mut txn = db::pool(&ctx).begin().await?;
    ensure_default_purposes(&mut txn).await?;
    let existing_rows =
        sqlx::query!("SELECT key, position FROM consent_purposes ORDER BY position FOR UPDATE")
            .fetch_all(&mut *txn)
            .await?;
    let position = if let Some(found) = existing_rows.iter().find(|r| r.key == payload.key) {
        found.position
    } else {
        let next = existing_rows
            .iter()
            .map(|r| r.position)
            .max()
            .map_or(Ok(0_i32), |m| m.checked_add(1).or_overflow("position"))?;
        if next > i32::from(u8::MAX) {
            return Err(super::unprocessable(
                "at most 256 consent purposes can be defined",
            ));
        }
        next
    };
    sqlx::query!(
        "INSERT INTO consent_purposes \
         (key, position, names, descriptions, active, soft_opt_in_eligible, updated_at, set_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
         ON CONFLICT (key) DO UPDATE SET \
           names = EXCLUDED.names, \
           descriptions = EXCLUDED.descriptions, \
           active = EXCLUDED.active, \
           soft_opt_in_eligible = EXCLUDED.soft_opt_in_eligible, \
           updated_at = EXCLUDED.updated_at, \
           set_by = EXCLUDED.set_by",
        payload.key,
        position,
        names_json,
        descriptions_json,
        payload.active,
        payload.soft_opt_in_eligible,
        now,
        who,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "consent_purpose",
        Uuid::nil(),
        "set",
        caller.actor(),
        Some(serde_json::json!({
            "key": payload.key,
            "position": position,
            "active": payload.active,
            "soft_opt_in_eligible": payload.soft_opt_in_eligible,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(store::Purpose {
        key: payload.key,
        position,
        names,
        descriptions,
        active: payload.active,
        soft_opt_in_eligible: payload.soft_opt_in_eligible,
    })
}

/// The routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/consent-profiles", get(list))
        .add("/consent-profiles/jurisdictions", put(upsert_jurisdiction))
        .add("/consent-profiles/rows", post(record_row))
        .add("/consent-profiles/acknowledgements", post(acknowledge))
        .add("/consent-purposes", get(list_purposes))
        .add("/consent-purposes", put(upsert_purpose))
}
