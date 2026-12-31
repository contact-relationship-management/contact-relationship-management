//! The relationship layer (CRM-R1, CRM-R2): contacts + accounts as
//! URN wrappers, the merged timeline, the manual repoint endpoint,
//! and activities. Every mutation runs on one transaction (CRM-D9).

use crate::controllers::PidPath;
use crate::db;
use crate::json::Json;
use crate::models::DateTimeWithTimeZone;
use crate::models::encrypted::EncryptedText;
use crate::models::rows;
use crate::rules::user_ref;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use axa::extract::Query;
use axa::prelude::*;
use contact_relationship_management_matcher::{Contact as MatchContact, Matcher, Ranked, Verdict};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use super::paging::Page;
use super::{PidRef, record_rejection, unprocessable};
use crate::auth::{self, MaybeAuthUser};
use crate::models::_entities::{accounts, activities, contacts, tickets};
use crate::models::audit_logs::Model as Audit;
use crate::rules::tokens;
use crate::streaming;
use crate::validation::Problems;
use crate::workflows;

/// `POST /api/contacts` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContactPayload {
    person_ref: String,
    display_name: String,
    /// Optional; used by the `given_name` merge token (CRM-R38).
    #[serde(default)]
    given_name: Option<String>,
    /// Optional; used by the `family_name` merge token (CRM-R37).
    #[serde(default)]
    family_name: Option<String>,
    #[serde(default)]
    account_pid: Option<Uuid>,
    #[serde(default)]
    owner_ref: Option<String>,
    #[serde(default)]
    job_title: Option<String>,
    #[serde(default = "default_channel")]
    preferred_channel: String,
    /// Registered consent jurisdiction, assigned by an administrator or service.
    consent_jurisdiction: Option<String>,
}

/// A member of a `PUT` body: left out (unchanged), `null` (cleared) or set.
#[derive(Debug, Default)]
pub(super) enum Patch<T> {
    /// Not in the body.
    #[default]
    Keep,
    /// `null`.
    Clear,
    /// A value.
    Set(T),
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Patch<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Ok(Option::<T>::deserialize(d)?.map_or(Self::Clear, Self::Set))
    }
}

impl<T> Patch<T> {
    /// Whether the body names this member at all.
    pub(super) fn is_sent(&self) -> bool {
        !matches!(self, Self::Keep)
    }

    /// The value to store: the one set, or nothing for a cleared member.
    pub(super) fn into_value(self) -> Option<T> {
        match self {
            Self::Set(v) => Some(v),
            _ => None,
        }
    }

    /// The text being set, for validation.
    pub(super) fn set(&self) -> Option<&T> {
        match self {
            Self::Set(v) => Some(v),
            _ => None,
        }
    }
}

impl Patch<String> {
    /// A user reference being set, as the CRM stores it: `worker:<id>` becomes `person:<id>`
    /// (CRM-D18).
    pub(super) fn normalise_user(&mut self) {
        if let Self::Set(v) = self {
            *v = user_ref::normalise(v);
        }
    }
}

/// `PUT /api/contacts/{pid}` body (CRM-R38): only the members present change; `null` clears an
/// optional one. The `person_ref` has `repoint`, and consent has its own endpoint.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContactChange {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    given_name: Patch<String>,
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    family_name: Patch<String>,
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    job_title: Patch<String>,
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    owner_ref: Patch<String>,
    #[serde(default)]
    #[schemars(with = "Option<Uuid>")]
    account_pid: Patch<Uuid>,
    #[serde(default)]
    preferred_channel: Option<String>,
    /// Omit to preserve, null to use the send's fallback. Assignment and removal require administrator or service permission.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    consent_jurisdiction: Patch<String>,
}

/// `PUT /api/accounts/{pid}` body (CRM-R39): only the members present change; `null` clears an
/// optional one. The `organization_ref` never changes.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AccountChange {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    tier: Option<String>,
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    owner_ref: Patch<String>,
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    industry: Patch<String>,
}

/// `POST /api/accounts` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AccountPayload {
    organization_ref: String,
    display_name: String,
    #[serde(default = "default_tier")]
    tier: String,
    #[serde(default)]
    owner_ref: Option<String>,
    #[serde(default)]
    industry: Option<String>,
}

/// `POST /api/contacts/{pid}/repoint` body — the manual post-merge
/// repoint (CRM-D1).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RepointPayload {
    person_ref: String,
    reason: String,
}

/// `POST /api/activities` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActivityPayload {
    subject_kind: String,
    subject_pid: Uuid,
    kind: String,
    summary: String,
    #[serde(default)]
    occurred_at: Option<crate::time::Timestamp>,
    #[serde(default)]
    actor_ref: Option<String>,
    #[serde(default)]
    due_on: Option<crate::time::Date>,
    /// Optional recorded sentiment (`positive` / `neutral` / `negative`).
    #[serde(default)]
    sentiment: Option<String>,
    /// Who a task is for (a `person:` URN, CRM-D18); tasks only (CRM-R32).
    #[serde(default)]
    assignee_ref: Option<String>,
    /// When to remind the assignee; tasks only.
    #[serde(default)]
    remind_at: Option<crate::time::Timestamp>,
}

fn default_channel() -> String {
    "email".to_string()
}
fn default_tier() -> String {
    "prospect".to_string()
}

/// The live contact `pid`, or `404`.
async fn find_contact(pool: &PgPool, pid: Uuid) -> Result<contacts::Model> {
    rows::contact(pool, pid).await?.ok_or(Error::NotFound)
}

/// The live account `pid`, or `404`.
async fn find_account<'e>(db: impl sqlx::PgExecutor<'e>, pid: Uuid) -> Result<accounts::Model> {
    rows::account(db, pid).await?.ok_or(Error::NotFound)
}

/// Refuse `caller` `action` on `account` when the policy denies it, by its owner or tier (CRM-T403).
pub(super) fn authorize_account(
    caller: &MaybeAuthUser,
    action: authentication_verifier::Action,
    account: &accounts::Model,
) -> Result<()> {
    auth::authorize_record(caller, action, &auth::account_resource_attrs(account))
        .map_err(record_rejection)?;
    Ok(())
}

/// A changed account as the answer to the write shows it: see [`auth::mask_written`].
pub(super) fn written_account(
    caller: &MaybeAuthUser,
    row: &accounts::Model,
) -> Result<serde_json::Value> {
    Ok(auth::mask_written(
        caller,
        &auth::account_resource_attrs(row),
        serde_json::to_value(row).map_err(Error::wrap)?,
        &auth::Hidden {
            nulled: &[],
            masked: &[],
            names: &["display_name"],
        },
    ))
}

/// `POST /api/contacts` — create the wrapper (consent starts `never`).
#[debug_handler]
async fn create_contact(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(mut payload): Json<ContactPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_ref(
        "person_ref",
        entity_ref::EntityType::Person,
        &payload.person_ref,
    );
    problems.require_text("display_name", &payload.display_name);
    payload.owner_ref = user_ref::normalise_opt(payload.owner_ref.take());
    problems.user_opt("owner_ref", payload.owner_ref.as_deref());
    problems.require_token(
        "preferred_channel",
        tokens::CHANNELS,
        &payload.preferred_channel,
    );
    problems.cap_opt("job_title", payload.job_title.as_deref());
    problems.cap_opt("given_name", payload.given_name.as_deref());
    problems.cap_opt("family_name", payload.family_name.as_deref());
    problems.finish()?;
    let pool = db::pool(&ctx);
    let mut txn = pool.begin().await?;
    // Takes turns with a web form or an import looking for this person (CRM-T505).
    rows::lock_person_refs(&mut txn, &[&payload.person_ref]).await?;
    if let Some(code) = payload.consent_jurisdiction.as_deref() {
        super::marketing::authorize_jurisdiction(&mut txn, &caller, Some(code), None).await?;
    }
    // The account must be live, and stays so until the contact is saved: an import's undo under
    // way waits for this contact, then sees it and keeps the account (CRM-T410).
    if let Some(account) = payload.account_pid
        && !rows::hold_live_account(&mut txn, account).await?
    {
        return Err(Error::NotFound);
    }
    // `preferred_channel` is sealed: binding `EncryptedText` seals it (CRM-T41).
    let row = sqlx::query_as!(
        contacts::Model,
        "INSERT INTO contacts (pid, person_ref, account_pid, owner_ref, display_name, status, \
            job_title, given_name, family_name, preferred_channel, marketing_consent, consent_jurisdiction) \
            VALUES ($1, $2, $3, $4, $5, 'active', $6, $7, $8, $9, 'never', $10) \
            RETURNING created_at, updated_at, id, pid, person_ref, account_pid, owner_ref, display_name, \
            status, job_title, preferred_channel, marketing_consent, consent_changed_at AS \
            \"consent_changed_at: DateTimeWithTimeZone\", deleted_at AS \"deleted_at: \
            DateTimeWithTimeZone\", stakeholder_role, influence, interest, merged_into_pid, family_name, \
            given_name, consent_jurisdiction",
        Uuid::new_v4(),
        payload.person_ref,
        payload.account_pid,
        payload.owner_ref,
        payload.display_name,
        payload.job_title,
        payload.given_name,
        payload.family_name,
        EncryptedText(payload.preferred_channel.clone()) as _,
        payload.consent_jurisdiction,
    )
    .fetch_one(&mut *txn)
    .await?;
    let snapshot = if row.consent_jurisdiction.is_some() {
        serde_json::json!({ "owner": row.owner_ref, "fields": ["consent_jurisdiction"] })
    } else {
        serde_json::json!({ "owner": row.owner_ref })
    };
    Audit::record_on(
        &mut txn,
        "contact",
        row.pid,
        "created",
        caller.actor(),
        Some(snapshot),
    )
    .await?;
    streaming::emit_in(
        &mut txn,
        "contact",
        "created",
        &row.pid.to_string(),
        &row.display_name,
        caller.actor(),
        None,
    )
    .await?;
    workflows::fire(
        &mut txn,
        &workflows::Event::contact("contact_created", row.pid),
        0,
        caller.actor(),
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: row.pid.to_string(),
    })
}

/// Write `change` into `next`; the names of the fields it set, in order.
fn apply_change(next: &mut contacts::Model, change: ContactChange) -> Vec<&'static str> {
    let mut changed = Vec::new();
    if let Some(name) = change.display_name {
        next.display_name = name;
        changed.push("display_name");
    }
    if change.given_name.is_sent() {
        next.given_name = change.given_name.into_value();
        changed.push("given_name");
    }
    if change.family_name.is_sent() {
        next.family_name = change.family_name.into_value();
        changed.push("family_name");
    }
    if change.job_title.is_sent() {
        next.job_title = change.job_title.into_value();
        changed.push("job_title");
    }
    if change.owner_ref.is_sent() {
        next.owner_ref = change.owner_ref.into_value();
        changed.push("owner_ref");
    }
    if change.account_pid.is_sent() {
        next.account_pid = change.account_pid.into_value();
        changed.push("account_pid");
    }
    if let Some(v) = change.preferred_channel {
        next.preferred_channel = v.into();
        changed.push("preferred_channel");
    }
    if change.consent_jurisdiction.is_sent() {
        next.consent_jurisdiction = change.consent_jurisdiction.into_value();
        changed.push("consent_jurisdiction");
    }
    changed
}

fn validate_contact_change(change: &mut ContactChange) -> Result<()> {
    let mut problems = Problems::new();
    if let Some(name) = &change.display_name {
        problems.require_text("display_name", name);
        problems.not_masked("display_name", name);
    }
    for (field, value) in [
        ("given_name", &change.given_name),
        ("family_name", &change.family_name),
        ("job_title", &change.job_title),
    ] {
        problems.cap_opt(field, value.set().map(String::as_str));
        if let Some(text) = value.set() {
            problems.not_masked(field, text);
        }
    }
    change.owner_ref.normalise_user();
    problems.user_opt("owner_ref", change.owner_ref.set().map(String::as_str));
    if let Some(channel) = &change.preferred_channel {
        problems.require_token("preferred_channel", tokens::CHANNELS, channel);
    }
    problems.finish()
}

/// `PUT /api/contacts/{pid}` — change a contact's own fields (CRM-R38). The audit row names the
/// fields that changed, never their values, so an erasure leaves no personal data behind.
#[debug_handler]
async fn update_contact(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(mut change): Json<ContactChange>,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let mut txn = pool.begin().await?;
    let contact = rows::contact_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    auth::authorize_record(
        &caller,
        authentication_verifier::Action::Write,
        &auth::contact_resource_attrs(&contact),
    )
    .map_err(record_rejection)?;
    if change.consent_jurisdiction.is_sent() {
        super::marketing::authorize_jurisdiction(
            &mut txn,
            &caller,
            change.consent_jurisdiction.set().map(String::as_str),
            Some(&contact),
        )
        .await?;
    }
    validate_contact_change(&mut change)?;
    if let Some(&account) = change.account_pid.set()
        && !rows::hold_live_account(&mut txn, account).await?
    {
        return Err(Error::NotFound);
    }
    // The row is locked, so each column is written from it or from the change.
    let mut next = contact;
    let changed = apply_change(&mut next, change);
    if changed.is_empty() {
        return Err(unprocessable("nothing to change"));
    }
    // `preferred_channel` is sealed: binding `EncryptedText` seals it (CRM-T41).
    let row = sqlx::query_as!(
        contacts::Model,
        "UPDATE contacts SET display_name = $2, given_name = $3, family_name = $4, \
            job_title = $5, owner_ref = $6, account_pid = $7, preferred_channel = $8, consent_jurisdiction = $9 \
            WHERE id = $1 RETURNING created_at, updated_at, id, pid, person_ref, account_pid, owner_ref, display_name, \
            status, job_title, preferred_channel, marketing_consent, consent_changed_at AS \
            \"consent_changed_at: DateTimeWithTimeZone\", deleted_at AS \"deleted_at: \
            DateTimeWithTimeZone\", stakeholder_role, influence, interest, merged_into_pid, family_name, \
            given_name, consent_jurisdiction",
        next.id,
        next.display_name,
        next.given_name,
        next.family_name,
        next.job_title,
        next.owner_ref,
        next.account_pid,
        EncryptedText(next.preferred_channel.0.clone()) as _,
        next.consent_jurisdiction,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "contact",
        row.pid,
        "updated",
        caller.actor(),
        Some(serde_json::json!({ "fields": changed })),
    )
    .await?;
    streaming::emit_in(
        &mut txn,
        "contact",
        "updated",
        &row.pid.to_string(),
        &row.display_name,
        caller.actor(),
        None,
    )
    .await?;
    workflows::fire(
        &mut txn,
        &workflows::Event::contact("contact_updated", row.pid),
        0,
        caller.actor(),
    )
    .await?;
    txn.commit().await?;
    let body = serde_json::to_value(&row).map_err(Error::wrap)?;
    format::json(mask_written_contact(&caller, &row, body))
}

/// `GET /api/contacts` — active contacts.
#[debug_handler]
async fn list_contacts(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Query(tag): Query<super::tags::TagFilter>,
    uri: axum::http::Uri,
) -> Result<Response> {
    let page = Page::new(&uri, 1000)?;
    let pool = db::pool(&ctx);
    let tagged: Option<Vec<Uuid>> = super::tags::filter_pids(db::pool(&ctx), "contact", &tag)
        .await?
        .map(|pids| pids.into_iter().collect());
    let (tagged, caller_ref) = (tagged.as_deref(), &caller);
    // Filled from rows the caller may read (CRM-T326). Narrowing by tag must not show which
    // masked records carry it, so those are left out.
    let filled = page
        .fill(|limit, offset| async move {
            let rows = rows::contacts_page(pool, tagged, limit, offset).await?;
            Ok(rows
                .iter()
                .map(|row| readable_contact(row, caller_ref, tagged.is_some()))
                .collect())
        })
        .await?;
    Audit::record_read_on(
        pool,
        "contact",
        Uuid::nil(),
        "contact_list_read",
        caller.actor(),
        Some(serde_json::json!({ "returned": filled.rows.len() })),
    )
    .await?;
    page.respond_filled(filled)
}

/// A changed contact as the answer to the write shows it: see [`auth::mask_written`].
pub(super) fn mask_written_contact(
    caller: &MaybeAuthUser,
    row: &contacts::Model,
    body: serde_json::Value,
) -> serde_json::Value {
    auth::mask_written(
        caller,
        &auth::contact_resource_attrs(row),
        body,
        &auth::Hidden {
            nulled: &[],
            masked: &["preferred_channel"],
            names: &["display_name", "given_name", "family_name"],
        },
    )
}

/// One contact as `caller`'s record-level ABAC policy allows it to be read,
/// or `None` when it may not be: `preferred_channel` masked on a row whose decision
/// carries the `mask` obligation. A denied row is **omitted** — with
/// enforcement on and a policy that denies read on some contacts, a
/// collection read must not disclose more than the equivalent single
/// `GET /{pid}` would (CRM-T24; `agents/share/security.md` invariant 5).
/// With enforcement off (the default) or no deny rule configured,
/// `authorize_record` never denies, so this is a no-op.
fn readable_contact(
    row: &contacts::Model,
    caller: &MaybeAuthUser,
    drop_masked: bool,
) -> Option<serde_json::Value> {
    let obligations = auth::authorize_record(
        caller,
        authentication_verifier::Action::Read,
        &auth::contact_resource_attrs(row),
    )
    .ok()?;
    let mut value = serde_json::json!(row);
    if obligations.iter().any(|o| o == "mask") {
        if drop_masked {
            return None;
        }
        value = auth::mask_text_json(value, &["preferred_channel"]);
    }
    Some(value)
}

/// Serialize rows to JSON values for masking.
fn to_values<T: serde::Serialize>(rows: &[T]) -> Vec<serde_json::Value> {
    rows.iter().map(|row| serde_json::json!(row)).collect()
}

/// The most activities, deals and tickets `GET /api/contacts/{pid}` returns each.
const DETAIL_ROWS: u64 = 200;

/// [`DETAIL_ROWS`] and the one row more that says a list was cut, as `sqlx` binds a limit.
const DETAIL_PROBE: i64 = 201;

/// Drop the one row read past [`DETAIL_ROWS`]; true when there was one.
fn cut<T>(rows: &mut Vec<T>) -> bool {
    let more = crate::rules::bounds::len_u64(rows.len()) > DETAIL_ROWS;
    rows.truncate(usize::try_from(DETAIL_ROWS).unwrap_or(usize::MAX));
    more
}

/// Which lists of `GET /api/contacts/{pid}` were cut at [`DETAIL_ROWS`].
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ContactDetailTruncated")]
pub(crate) struct Truncated {
    activities: bool,
    deals: bool,
    tickets: bool,
}

/// `GET /api/contacts/{pid}`: the contact and its timeline. The rows are JSON
/// values because masking rewrites them per caller; the schema attributes say
/// what they are.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct ContactDetail {
    #[schemars(with = "contacts::Model")]
    contact: serde_json::Value,
    #[schemars(with = "Vec<activities::Model>")]
    activities: Vec<serde_json::Value>,
    #[schemars(with = "Vec<super::board::ExactDeal>")]
    deals: Vec<serde_json::Value>,
    #[schemars(with = "Vec<tickets::Model>")]
    tickets: Vec<serde_json::Value>,
    /// Which lists were cut at 200 rows (newest first).
    truncated: Truncated,
    /// The organizations the worker service says the contact works for (CRM-R92). While there is
    /// one, the contact gets no marketing; their consent is unchanged.
    employments: Vec<crate::models::employments::Employment>,
}

/// `GET /api/accounts/{pid}`: the account with its contacts and deals.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct AccountDetail {
    account: accounts::Model,
    #[schemars(with = "Vec<contacts::Model>")]
    contacts: Vec<serde_json::Value>,
    #[schemars(with = "Vec<super::board::ExactDeal>")]
    deals: Vec<serde_json::Value>,
}

/// The contact a duplicate candidate names.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ContactDuplicateContact")]
pub(crate) struct DuplicateContact {
    pid: Uuid,
    display_name: String,
    account_pid: Option<Uuid>,
    job_title: Option<String>,
    status: String,
}

/// How one field compared; the matcher's `FieldScore`, as the API shows it.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ContactDuplicateField")]
pub(crate) struct DuplicateField {
    field: String,
    outcome: String,
    similarity: f64,
    weight: f64,
}

/// A recorded reviewer deferral keeping two ambiguous duplicate candidates apart (CRM-T328).
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub(crate) struct DuplicateDeferral {
    reason: String,
    deferred_until: Option<crate::time::Date>,
    deferred_by: Option<String>,
    #[schemars(with = "crate::time::Timestamp")]
    deferred_at: DateTimeWithTimeZone,
}

/// `POST /api/contacts/{pid}/duplicates/defer` body (CRM-T328).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct DeferDuplicatePayload {
    candidate_pid: Uuid,
    reason: String,
    #[serde(default)]
    deferred_until: Option<crate::time::Date>,
}

/// `DELETE /api/contacts/{pid}/duplicates/defer` query (CRM-T328).
#[derive(Debug, Deserialize)]
struct DeferDeleteQuery {
    candidate_pid: Uuid,
}

/// `DELETE /api/contacts/{pid}/duplicates/defer` response (CRM-T328).
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct DuplicateDeferralCleared {
    cleared: bool,
}

/// Canonical pair order for symmetric duplicate-pair rows.
fn canonical_pair(a: Uuid, b: Uuid) -> (Uuid, Uuid) {
    if a < b { (a, b) } else { (b, a) }
}

/// One likely duplicate.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ContactDuplicate")]
pub(crate) struct DuplicateEntry {
    contact: DuplicateContact,
    probability: f64,
    #[schemars(with = "String")]
    verdict: Verdict,
    deterministic: bool,
    email_checked: bool,
    #[schemars(with = "Vec<DuplicateField>")]
    fields: Vec<contact_relationship_management_matcher::FieldScore>,
    deferred: Option<DuplicateDeferral>,
}

/// `GET /api/contacts/{pid}/duplicates`: advice only.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct ContactDuplicates {
    contact_pid: Uuid,
    compared: usize,
    truncated: bool,
    duplicates: Vec<DuplicateEntry>,
}

/// `GET /api/contacts/{pid}` — the contact + its merged timeline
/// (activities, deals, tickets — chronological; CRM-R1).
///
/// Record-level ABAC (CRM-T24): a `mask` obligation on the decision
/// redacts the contact's `preferred_channel`
/// (`auth::mask_json`/`auth::MASKED` names it as the channel-detail
/// field CRM-R15 masks). The bundled rows follow the contact's decision
/// (CRM-T32), and each bundled deal and ticket also its own (CRM-T321):
/// one the caller may not read is left out, and one read masked is masked
/// as its own read would be. Activities have no attributes of their own.
///
/// # Errors
///
/// `403` when the record-level ABAC policy denies reading this contact.
#[debug_handler]
async fn get_contact(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let contact = find_contact(pool, pid).await?;
    let obligations = auth::authorize_record(
        &caller,
        authentication_verifier::Action::Read,
        &auth::contact_resource_attrs(&contact),
    )
    .map_err(record_rejection)?;
    // Each list is cut at DETAIL_ROWS, newest first, and `truncated` says which
    // were cut: one row more is read to know.
    let mut activity_rows =
        rows::recent_activities_of(pool, "contact", contact.pid, DETAIL_PROBE).await?;
    let mut deal_rows = rows::recent_deals_of_contact(pool, contact.pid, DETAIL_PROBE).await?;
    let mut ticket_rows = rows::recent_tickets_of_contact(pool, contact.pid, DETAIL_PROBE).await?;
    let truncated = Truncated {
        activities: cut(&mut activity_rows),
        deals: cut(&mut deal_rows),
        tickets: cut(&mut ticket_rows),
    };
    let mut contact_json = serde_json::json!(contact);
    let masked = obligations.iter().any(|o| o == "mask");
    if masked {
        contact_json = auth::mask_text_json(contact_json, &["preferred_channel"]);
    }
    Audit::record_read_on(
        pool,
        "contact",
        contact.pid,
        "contact_read",
        caller.actor(),
        Some(serde_json::json!({
            "masked": masked,
            "break_glass": auth::break_glass_active(&caller),
        })),
    )
    .await?;
    // The bundled rows follow the contact's own decision: a masked contact
    // read must not leak, through its timeline, what a masked deal or
    // activity list would hide (CRM-T32).
    let activities_json = if masked {
        to_values(&activity_rows)
            .into_iter()
            .map(|v| auth::mask_text_json(v, &["summary"]))
            .collect()
    } else {
        to_values(&activity_rows)
    };
    // A row's own decision: `None` when it may not be read, else whether to mask it.
    let own = |attrs: &std::collections::BTreeMap<String, Vec<String>>| {
        auth::authorize_record(&caller, authentication_verifier::Action::Read, attrs)
            .ok()
            .map(|obligations| masked || obligations.iter().any(|o| o == "mask"))
    };
    let deals_json: Vec<serde_json::Value> = deal_rows
        .iter()
        .filter_map(|deal| {
            let mask = own(&auth::deal_resource_attrs(deal))?;
            let value = serde_json::json!(super::board::ExactDeal::from(deal.clone()));
            Some(if mask {
                auth::mask_json(value, &["amount_minor", "amount_minor_text"])
            } else {
                value
            })
        })
        .collect();
    let tickets_json: Vec<serde_json::Value> = ticket_rows
        .iter()
        .filter_map(|ticket| {
            let mask = own(&auth::ticket_resource_attrs(ticket))?;
            let value = serde_json::json!(ticket);
            Some(if mask {
                auth::mask_text_json(value, &["title"])
            } else {
                value
            })
        })
        .collect();
    format::json(ContactDetail {
        contact: contact_json,
        activities: activities_json,
        deals: deals_json,
        tickets: tickets_json,
        truncated,
        employments: crate::models::employments::of_contact(crate::db::pool(&ctx), contact.pid)
            .await?,
    })
}

/// Contacts compared against the one asked about. A larger table is cut off
/// here and the answer says so (`truncated`).
const DUPLICATE_POOL: usize = 5000;
/// Contacts past the pool compared as well: the likest by name, found by the trigram index.
const DUPLICATE_LIKE: i64 = 500;
/// How many of the best candidates get their email address fetched and the
/// comparison repeated. The CRM holds no addresses (they live on the person
/// record), so each one costs a call to the person service.
const DUPLICATE_EMAIL_CHECKS: usize = 20;

/// `GET /api/contacts/{pid}/duplicates` query.
#[derive(Debug, Deserialize)]
struct DuplicateParams {
    /// Most candidates to return (default 20, at most 100).
    limit: Option<usize>,
}

pub(crate) fn matcher() -> &'static Matcher {
    static MATCHER: OnceLock<Matcher> = OnceLock::new();
    MATCHER.get_or_init(Matcher::default)
}

/// A contact as the matcher sees it: the name, title and employer the CRM
/// holds, and the person reference.
pub(crate) fn match_contact(
    contact: &contacts::Model,
    accounts: &HashMap<Uuid, String>,
) -> MatchContact {
    MatchContact {
        person_ref: Some(contact.person_ref.clone()),
        display_name: Some(contact.display_name.clone()),
        given_name: contact.given_name.clone(),
        family_name: contact.family_name.clone(),
        job_title: contact.job_title.clone(),
        organization: contact
            .account_pid
            .and_then(|pid| accounts.get(&pid))
            .cloned(),
        ..MatchContact::default()
    }
}

/// Display names of the accounts the given contacts belong to.
pub(crate) async fn account_names<'a>(
    pool: &PgPool,
    contacts: impl Iterator<Item = &'a contacts::Model>,
) -> Result<HashMap<Uuid, String>> {
    let pids: Vec<Uuid> = contacts
        .filter_map(|c| c.account_pid)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if pids.is_empty() {
        return Ok(HashMap::new());
    }
    // A contact still names an account that was deleted, and the matcher compares by that name,
    // so the name is read whatever the account's `deleted_at`, as before.
    Ok(sqlx::query!(
        "SELECT pid, display_name, deleted_at FROM accounts WHERE pid = ANY($1)",
        &pids,
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|a| (a.pid, a.display_name))
    .collect())
}

/// Second look at the best few candidates, with email addresses fetched from
/// the person service. Rescored entries replace their first score and the
/// list is re-sorted. Returns the candidates whose
/// address was used. Does nothing when the target has no address.
async fn recheck_with_email(
    target: &contacts::Model,
    rows: &[contacts::Model],
    query: &MatchContact,
    candidates: &[MatchContact],
    ranked: &mut [Ranked],
) -> HashSet<usize> {
    let mut emailed = HashSet::new();
    let Some(target_email) = crate::clients::email_address(&target.person_ref).await else {
        return emailed;
    };
    let query = query.clone().email(target_email);
    // Asked for together: in turn, a slow person service could take 3 s for each (CRM-T331).
    let mut asked = tokio::task::JoinSet::new();
    for entry in ranked.iter().take(DUPLICATE_EMAIL_CHECKS) {
        let index = entry.index;
        if let Some(person_ref) = rows.get(index).map(|row| row.person_ref.clone()) {
            asked.spawn(async move { (index, crate::clients::email_address(&person_ref).await) });
        }
    }
    let mut found = HashMap::new();
    while let Some(answer) = asked.join_next().await {
        if let Ok((index, Some(email))) = answer {
            found.insert(index, email);
        }
    }
    for entry in ranked.iter_mut().take(DUPLICATE_EMAIL_CHECKS) {
        let (Some(candidate), Some(email)) =
            (candidates.get(entry.index), found.remove(&entry.index))
        else {
            continue;
        };
        entry.result = matcher().compare(&query, &candidate.clone().email(email));
        emailed.insert(entry.index);
    }
    sort_ranked(ranked);
    emailed
}

/// Highest probability first; ties by position, so the order is stable.
fn sort_ranked(ranked: &mut [Ranked]) {
    ranked.sort_by(|x, y| {
        y.result
            .probability
            .total_cmp(&x.result.probability)
            .then(x.index.cmp(&y.index))
    });
}

/// Load all duplicate deferrals involving `target_pid`, masking the reason when `masked` is true.
async fn load_duplicate_deferrals(
    pool: &sqlx::PgPool,
    target_pid: Uuid,
    masked: bool,
) -> Result<std::collections::HashMap<Uuid, DuplicateDeferral>> {
    let rows = sqlx::query!(
        "SELECT contact_a_pid, contact_b_pid, reason, deferred_until, deferred_by, \
           deferred_at AS \"deferred_at!: DateTimeWithTimeZone\" \
         FROM duplicate_deferrals \
         WHERE contact_a_pid = $1 OR contact_b_pid = $1",
        target_pid,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|d| {
            let other = if d.contact_a_pid == target_pid {
                d.contact_b_pid
            } else {
                d.contact_a_pid
            };
            (
                other,
                DuplicateDeferral {
                    reason: if masked {
                        auth::MASKED.to_string()
                    } else {
                        d.reason
                    },
                    deferred_until: d.deferred_until,
                    deferred_by: d.deferred_by,
                    deferred_at: d.deferred_at,
                },
            )
        })
        .collect())
}

/// Build the top `limit` non-`NonMatch` duplicate entries with any recorded reviewer deferrals.
fn build_duplicate_entries(
    ranked: &[Ranked],
    rows: &[contacts::Model],
    emailed: &std::collections::HashSet<usize>,
    deferrals: &std::collections::HashMap<Uuid, DuplicateDeferral>,
    limit: usize,
) -> Vec<DuplicateEntry> {
    ranked
        .iter()
        .filter(|entry| entry.result.verdict != Verdict::NonMatch)
        .take(limit)
        .filter_map(|entry| {
            let row = rows.get(entry.index)?;
            Some(DuplicateEntry {
                contact: DuplicateContact {
                    pid: row.pid,
                    display_name: row.display_name.clone(),
                    account_pid: row.account_pid,
                    job_title: row.job_title.clone(),
                    status: row.status.clone(),
                },
                probability: entry.result.probability,
                verdict: entry.result.verdict,
                deterministic: entry.result.deterministic,
                email_checked: emailed.contains(&entry.index),
                fields: entry.result.fields.clone(),
                deferred: deferrals.get(&row.pid).cloned(),
            })
        })
        .collect()
}

/// `GET /api/contacts/{pid}/duplicates` — other contacts that are probably
/// the same person (CRM-R23).
///
/// Candidates are the other active contacts the caller may read (record-level
/// ABAC, so a denied contact is neither compared nor disclosed). They are
/// scored on name, job title, employer and `person_ref`; the best few then
/// have their email addresses fetched from the person service and are scored
/// again, because a shared address is the strongest evidence there is. The
/// best few are chosen by their name-and-employer score whatever its verdict,
/// so a changed surname can be rescued by a shared address. Only
/// `match` and `review` verdicts are returned, best first. Each carries the
/// per-field breakdown (outcome, similarity, weight, never the values).
///
/// The answer is advice: nothing here merges, deletes or changes a contact.
///
/// # Errors
///
/// `404` for an unknown contact; `403` when the caller may not read it.
#[debug_handler]
async fn contact_duplicates(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Query(params): Query<DuplicateParams>,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let target = find_contact(pool, pid).await?;
    let obligations = auth::authorize_record(
        &caller,
        authentication_verifier::Action::Read,
        &auth::contact_resource_attrs(&target),
    )
    .map_err(record_rejection)?;
    let masked = obligations.iter().any(|o| o == "mask");
    let limit = match params.limit {
        None => 20,
        Some(n) => crate::rules::bounds::within(n, 1..=100)
            .ok_or_else(|| crate::arith::out_of_range("limit", 1, 100))?,
    };

    let mut rows = rows::other_contacts(
        pool,
        target.pid,
        crate::rules::bounds::len_i64(DUPLICATE_POOL + 1),
    )
    .await?;
    let truncated = rows.len() > DUPLICATE_POOL;
    rows.truncate(DUPLICATE_POOL);
    // Past the pool, only those the index says are like this one (CRM-T331).
    if truncated && let Some(after) = rows.last().map(|row| row.id) {
        let like = rows::contacts_like(
            pool,
            target.pid,
            &target.person_ref,
            &target.display_name,
            after,
            DUPLICATE_LIKE,
        )
        .await?;
        rows.extend(like);
    }
    rows.retain(|row| {
        auth::authorize_record(
            &caller,
            authentication_verifier::Action::Read,
            &auth::contact_resource_attrs(row),
        )
        .is_ok()
    });

    let account_names = account_names(pool, rows.iter().chain(std::iter::once(&target))).await?;

    let query = match_contact(&target, &account_names);
    let candidates: Vec<MatchContact> = rows
        .iter()
        .map(|r| match_contact(r, &account_names))
        .collect();
    // Every candidate, best first, whatever the verdict: the email look
    // below can rescue a contact whose names alone said "no" (a married name).
    let mut ranked: Vec<Ranked> = matcher()
        .compare_one_to_many(&query, &candidates)
        .into_iter()
        .enumerate()
        .map(|(index, result)| Ranked { index, result })
        .collect();
    sort_ranked(&mut ranked);

    let emailed = recheck_with_email(&target, &rows, &query, &candidates, &mut ranked).await;
    let deferrals = load_duplicate_deferrals(pool, target.pid, masked).await?;
    let duplicates = build_duplicate_entries(&ranked, &rows, &emailed, &deferrals, limit);
    Audit::record_read_on(
        pool,
        "contact",
        target.pid,
        "contact_duplicates_read",
        caller.actor(),
        Some(serde_json::json!({
            "compared": candidates.len(),
            "returned": duplicates.len(),
            "truncated": truncated,
        })),
    )
    .await?;
    format::json(ContactDuplicates {
        contact_pid: target.pid,
        compared: candidates.len(),
        truncated,
        duplicates,
    })
}

/// `POST /api/contacts/{pid}/duplicates/defer` — record a reviewer deferral keeping an ambiguous
/// duplicate pair apart without merging (CRM-T328).
#[debug_handler]
async fn defer_duplicate(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<DeferDuplicatePayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    if payload.candidate_pid == pid {
        problems.push_field("candidate_pid", "must differ from the contact");
    }
    problems.require_text("reason", &payload.reason);
    problems.not_masked("reason", &payload.reason);
    problems.finish()?;

    let pool = db::pool(&ctx);
    let target = find_contact(pool, pid).await?;
    auth::authorize_record(
        &caller,
        authentication_verifier::Action::Write,
        &auth::contact_resource_attrs(&target),
    )
    .map_err(record_rejection)?;
    let candidate = find_contact(pool, payload.candidate_pid).await?;
    auth::authorize_record(
        &caller,
        authentication_verifier::Action::Read,
        &auth::contact_resource_attrs(&candidate),
    )
    .map_err(record_rejection)?;

    let (a, b) = canonical_pair(target.pid, candidate.pid);
    let reason = payload.reason.trim().to_string();
    let now = crate::clock::now();
    let actor = caller.actor().map(str::to_string);
    let mut txn = pool.begin().await?;
    sqlx::query!(
        "INSERT INTO duplicate_deferrals \
           (contact_a_pid, contact_b_pid, reason, deferred_until, deferred_by, deferred_at) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (contact_a_pid, contact_b_pid) DO UPDATE SET \
           reason = EXCLUDED.reason, \
           deferred_until = EXCLUDED.deferred_until, \
           deferred_by = EXCLUDED.deferred_by, \
           deferred_at = EXCLUDED.deferred_at",
        a,
        b,
        reason,
        payload.deferred_until,
        actor,
        now,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "contact",
        target.pid,
        "duplicate_deferred",
        caller.actor(),
        Some(serde_json::json!({
            "candidate_pid": candidate.pid,
            "deferred_until": payload.deferred_until,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(DuplicateDeferral {
        reason,
        deferred_until: payload.deferred_until,
        deferred_by: actor,
        deferred_at: now,
    })
}

/// `DELETE /api/contacts/{pid}/duplicates/defer?candidate_pid=` — clear a duplicate deferral
/// (CRM-T328).
#[debug_handler]
async fn clear_duplicate_deferral(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Query(query): Query<DeferDeleteQuery>,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let target = find_contact(pool, pid).await?;
    auth::authorize_record(
        &caller,
        authentication_verifier::Action::Write,
        &auth::contact_resource_attrs(&target),
    )
    .map_err(record_rejection)?;
    let (a, b) = canonical_pair(target.pid, query.candidate_pid);
    let mut txn = pool.begin().await?;
    let deleted = sqlx::query!(
        "DELETE FROM duplicate_deferrals WHERE contact_a_pid = $1 AND contact_b_pid = $2",
        a,
        b,
    )
    .execute(&mut *txn)
    .await?
    .rows_affected();
    Audit::record_on(
        &mut txn,
        "contact",
        target.pid,
        "duplicate_deferral_cleared",
        caller.actor(),
        Some(serde_json::json!({
            "candidate_pid": query.candidate_pid,
            "cleared": deleted > 0,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(DuplicateDeferralCleared {
        cleared: deleted > 0,
    })
}

/// `POST /api/contacts/{pid}/repoint` — repoint the wrapper after an
/// upstream registry merge (manual v1; audited with the reason).
#[debug_handler]
async fn repoint_contact(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<RepointPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_ref(
        "person_ref",
        entity_ref::EntityType::Person,
        &payload.person_ref,
    );
    problems.require_text("reason", &payload.reason);
    let mut txn = db::pool(&ctx).begin().await?;
    // Before the row lock: a writer holding this lock may next hold the row (CRM-T505).
    rows::lock_person_refs(&mut txn, &[&payload.person_ref]).await?;
    let contact = rows::contact_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    auth::authorize_record(
        &caller,
        authentication_verifier::Action::Write,
        &auth::contact_resource_attrs(&contact),
    )
    .map_err(record_rejection)?;
    problems.finish()?;
    let from = contact.person_ref.clone();
    let row = sqlx::query_as!(
        contacts::Model,
        "UPDATE contacts SET person_ref = $2 WHERE id = $1 RETURNING created_at, updated_at, id, pid, person_ref, account_pid, owner_ref, display_name, \
            status, job_title, preferred_channel, marketing_consent, consent_changed_at AS \
            \"consent_changed_at: DateTimeWithTimeZone\", deleted_at AS \"deleted_at: \
            DateTimeWithTimeZone\", stakeholder_role, influence, interest, merged_into_pid, family_name, \
            given_name, consent_jurisdiction",
        contact.id,
        payload.person_ref,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "contact",
        row.pid,
        "repointed",
        caller.actor(),
        Some(
            serde_json::json!({ "from": from, "to": payload.person_ref, "reason": payload.reason }),
        ),
    )
    .await?;
    txn.commit().await?;
    let body = serde_json::to_value(&row).map_err(Error::wrap)?;
    format::json(mask_written_contact(&caller, &row, body))
}

/// `POST /api/accounts`.
#[debug_handler]
async fn create_account(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(mut payload): Json<AccountPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_ref(
        "organization_ref",
        entity_ref::EntityType::Organization,
        &payload.organization_ref,
    );
    problems.require_text("display_name", &payload.display_name);
    problems.require_token("tier", tokens::ACCOUNT_TIERS, &payload.tier);
    payload.owner_ref = user_ref::normalise_opt(payload.owner_ref.take());
    problems.user_opt("owner_ref", payload.owner_ref.as_deref());
    problems.cap_opt("industry", payload.industry.as_deref());
    problems.finish()?;
    let mut txn = db::pool(&ctx).begin().await?;
    let row = sqlx::query_as!(
        accounts::Model,
        "INSERT INTO accounts (pid, organization_ref, owner_ref, display_name, tier, industry) \
            VALUES ($1, $2, $3, $4, $5, $6) RETURNING created_at, updated_at, id, pid, organization_ref, owner_ref, display_name, tier, \
            industry, deleted_at AS \"deleted_at: DateTimeWithTimeZone\", stakeholder_role",
        Uuid::new_v4(),
        payload.organization_ref,
        payload.owner_ref,
        payload.display_name,
        payload.tier,
        payload.industry,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "account",
        row.pid,
        "created",
        caller.actor(),
        None,
    )
    .await?;
    streaming::emit_in(
        &mut txn,
        "account",
        "created",
        &row.pid.to_string(),
        &row.display_name,
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: row.pid.to_string(),
    })
}

/// `PUT /api/accounts/{pid}` — change an account's own fields (CRM-R39). The audit row names the
/// fields that changed, never their values.
#[debug_handler]
async fn update_account(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(mut change): Json<AccountChange>,
) -> Result<Response> {
    let mut problems = Problems::new();
    if let Some(name) = &change.display_name {
        problems.require_text("display_name", name);
        problems.not_masked("display_name", name);
    }
    if let Some(tier) = &change.tier {
        problems.require_token("tier", tokens::ACCOUNT_TIERS, tier);
    }
    change.owner_ref.normalise_user();
    problems.user_opt("owner_ref", change.owner_ref.set().map(String::as_str));
    problems.cap_opt("industry", change.industry.set().map(String::as_str));
    let mut txn = db::pool(&ctx).begin().await?;
    let account = rows::account_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    authorize_account(&caller, authentication_verifier::Action::Write, &account)?;
    problems.finish()?;
    // The row is locked, so each column is written from it or from the change.
    let mut changed = Vec::new();
    let mut next = account;
    if let Some(name) = change.display_name {
        next.display_name = name;
        changed.push("display_name");
    }
    if let Some(tier) = change.tier {
        next.tier = tier;
        changed.push("tier");
    }
    if change.owner_ref.is_sent() {
        next.owner_ref = change.owner_ref.into_value();
        changed.push("owner_ref");
    }
    if change.industry.is_sent() {
        next.industry = change.industry.into_value();
        changed.push("industry");
    }
    if changed.is_empty() {
        return Err(unprocessable("nothing to change"));
    }
    let row = sqlx::query_as!(
        accounts::Model,
        "UPDATE accounts SET display_name = $2, tier = $3, owner_ref = $4, industry = $5 \
            WHERE id = $1 RETURNING created_at, updated_at, id, pid, organization_ref, owner_ref, display_name, tier, \
            industry, deleted_at AS \"deleted_at: DateTimeWithTimeZone\", stakeholder_role",
        next.id,
        next.display_name,
        next.tier,
        next.owner_ref,
        next.industry,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "account",
        row.pid,
        "updated",
        caller.actor(),
        Some(serde_json::json!({ "fields": changed })),
    )
    .await?;
    streaming::emit_in(
        &mut txn,
        "account",
        "updated",
        &row.pid.to_string(),
        &row.display_name,
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(written_account(&caller, &row)?)
}

/// `GET /api/accounts`: those the caller may read (CRM-T403).
#[debug_handler]
async fn list_accounts(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Query(tag): Query<super::tags::TagFilter>,
    uri: axum::http::Uri,
) -> Result<Response> {
    let page = Page::new(&uri, 500)?;
    let pool = db::pool(&ctx);
    let tagged: Option<Vec<Uuid>> = super::tags::filter_pids(db::pool(&ctx), "account", &tag)
        .await?
        .map(|pids| pids.into_iter().collect());
    let (tagged, caller_ref) = (tagged.as_deref(), &caller);
    // Filled from rows the caller may read, as the list of contacts is (CRM-T326).
    let filled = page
        .fill(|limit, offset| async move {
            let rows = rows::accounts_page(pool, tagged, limit, offset).await?;
            Ok(rows
                .into_iter()
                .map(|row| {
                    authorize_account(caller_ref, authentication_verifier::Action::Read, &row)
                        .is_ok()
                        .then_some(row)
                })
                .collect())
        })
        .await?;
    Audit::record_read_on(
        pool,
        "account",
        Uuid::nil(),
        "account_list_read",
        caller.actor(),
        Some(serde_json::json!({ "returned": filled.rows.len() })),
    )
    .await?;
    page.respond_filled(filled)
}

/// `GET /api/accounts/{pid}` — account + its contacts and deals.
#[debug_handler]
async fn get_account(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let account = find_account(pool, pid).await?;
    authorize_account(&caller, authentication_verifier::Action::Read, &account)?;
    let contact_rows = rows::contacts_of_account(pool, account.pid).await?;
    let deal_rows = rows::deals_of_account(pool, account.pid).await?;
    // The bundled contacts and deals follow the same record-level decisions
    // as their own endpoints (CRM-T32): a denied row is omitted, a masked
    // one loses its channel detail or amount.
    let contacts_json: Vec<serde_json::Value> = contact_rows
        .iter()
        .filter_map(|row| readable_contact(row, &caller, false))
        .collect();
    let deals_json: Vec<serde_json::Value> = deal_rows
        .iter()
        .filter_map(|deal| {
            let obligations = auth::authorize_record(
                &caller,
                authentication_verifier::Action::Read,
                &auth::deal_resource_attrs(deal),
            )
            .ok()?;
            let value = serde_json::json!(super::board::ExactDeal::from(deal.clone()));
            Some(if obligations.iter().any(|o| o == "mask") {
                auth::mask_json(value, &["amount_minor", "amount_minor_text"])
            } else {
                value
            })
        })
        .collect();
    Audit::record_read_on(
        pool,
        "account",
        account.pid,
        "account_read",
        caller.actor(),
        None,
    )
    .await?;
    format::json(AccountDetail {
        account,
        contacts: contacts_json,
        deals: deals_json,
    })
}

/// `POST /api/activities` — log an interaction against any
/// relationship object (CRM-R2). Stamps the ticket first-response
/// when an assignee's outbound call/email hits an open ticket.
#[debug_handler]
async fn create_activity(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(mut payload): Json<ActivityPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_token(
        "subject_kind",
        tokens::ACTIVITY_SUBJECTS,
        &payload.subject_kind,
    );
    problems.token_opt(
        "sentiment",
        crate::rules::engagement::SENTIMENTS,
        payload.sentiment.as_deref(),
    );
    problems.require_token("kind", tokens::ACTIVITY_KINDS, &payload.kind);
    problems.require_text("summary", &payload.summary);
    payload.actor_ref = user_ref::normalise_opt(payload.actor_ref.take());
    payload.assignee_ref = user_ref::normalise_opt(payload.assignee_ref.take());
    problems.user_opt("actor_ref", payload.actor_ref.as_deref());
    problems.user_opt("assignee_ref", payload.assignee_ref.as_deref());
    if payload.kind != "task" && (payload.assignee_ref.is_some() || payload.remind_at.is_some()) {
        problems.push("only a task has an assignee or a reminder");
    }
    problems.finish()?;
    // Logging an activity changes its subject's record: the subject's own write decision applies.
    authorize_subject_write(
        db::pool(&ctx),
        &caller,
        &payload.subject_kind,
        payload.subject_pid,
    )
    .await?;
    let occurred_at: DateTimeWithTimeZone = payload.occurred_at.unwrap_or_else(crate::clock::now);
    let pid = Uuid::new_v4();
    let mut txn = db::pool(&ctx).begin().await?;
    // A contact being erased or merged at this moment: wait for it, and then keep nothing on a
    // contact that is gone, since the erasure has already scrubbed its activities.
    if !rows::hold_live_subject(&mut txn, &payload.subject_kind, payload.subject_pid).await? {
        return Err(Error::NotFound);
    }
    // `summary` is sealed: binding `EncryptedText` seals it (CRM-T41).
    sqlx::query!(
        "INSERT INTO activities (pid, subject_kind, sentiment, subject_pid, kind, occurred_at, \
         actor_ref, summary, due_on, assignee_ref, remind_at, done) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, false)",
        pid,
        payload.subject_kind,
        payload.sentiment,
        payload.subject_pid,
        payload.kind,
        occurred_at,
        payload.actor_ref,
        EncryptedText(payload.summary.clone()) as _,
        payload.due_on,
        payload.assignee_ref,
        payload.remind_at,
    )
    .execute(&mut *txn)
    .await?;
    // First-response stamping (CRM-R10): the assignee's first outbound call/email on a ticket
    // not closed. The ticket is stamped once: the statement sets it only while it is unset.
    if payload.subject_kind == "ticket"
        && (payload.kind == "call" || payload.kind == "email")
        && let Some(actor) = payload.actor_ref.as_deref()
    {
        let stamped = sqlx::query_scalar!(
            "UPDATE tickets SET first_responded_at = $3 WHERE pid = $1 AND deleted_at IS NULL \
             AND assignee_ref = $2 AND first_responded_at IS NULL AND status <> 'closed' \
             RETURNING pid",
            payload.subject_pid,
            actor,
            occurred_at,
        )
        .fetch_optional(&mut *txn)
        .await?;
        if let Some(ticket_pid) = stamped {
            streaming::emit_in(
                &mut txn,
                "ticket",
                "ticket_first_response",
                &ticket_pid.to_string(),
                "",
                caller.actor(),
                None,
            )
            .await?;
        }
    }
    Audit::record_on(&mut txn, "activity", pid, "created", caller.actor(), None).await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// `GET /api/activities?subject_kind=&subject_pid=` — one object's
/// activities, or the recent feed with no filter (CRM-R14).
#[derive(Debug, Deserialize)]
struct ActivityListParams {
    #[serde(default)]
    subject_kind: Option<String>,
    #[serde(default)]
    subject_pid: Option<Uuid>,
}

#[debug_handler]
async fn list_activities(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Query(params): Query<ActivityListParams>,
    uri: axum::http::Uri,
) -> Result<Response> {
    let page = Page::new(&uri, 200)?;
    let pool = db::pool(&ctx);
    let (kind, subject, caller_ref) = (params.subject_kind.as_deref(), params.subject_pid, &caller);
    // Filled from activities whose subject the caller may read (CRM-T326).
    let filled = page
        .fill(|limit, offset| async move {
            let rows = rows::activities_page(pool, kind, subject, limit, offset).await?;
            readable_activities(pool, caller_ref, rows).await
        })
        .await?;
    Audit::record_read_on(
        pool,
        "activity",
        Uuid::nil(),
        "activity_list_read",
        caller.actor(),
        Some(serde_json::json!({ "returned": filled.rows.len() })),
    )
    .await?;
    page.respond_filled(filled)
}

/// The write decision on the subject `kind`/`pid` of an activity (CRM-T321): logging, editing or
/// ticking an activity changes what is recorded about its subject. With enforcement off this is a
/// no-op. A subject that is not there cannot be decided on, so enforcement answers `404`.
///
/// # Errors
///
/// `404` for a missing subject, `403` when the policy denies the write, or a database error.
pub(super) async fn authorize_subject_write<'e>(
    db: impl sqlx::PgExecutor<'e>,
    caller: &MaybeAuthUser,
    kind: &str,
    pid: Uuid,
) -> Result<()> {
    // The subject must exist whether or not sign-in is required: an activity on nothing would
    // be kept, and shown nowhere.
    let attrs = crate::notifications::subject_attrs(db, kind, pid)
        .await?
        .ok_or(Error::NotFound)?;
    if !auth::require_auth() {
        return Ok(());
    }
    auth::authorize_record(caller, authentication_verifier::Action::Write, &attrs)
        .map_err(record_rejection)?;
    Ok(())
}

/// Each activity as `caller` may see it: `None` for one whose subject it may not read, the
/// summary masked for one whose subject it reads masked (CRM-T321), so the feed does not show
/// what the subject's own read would hide. One decision per subject. An activity whose subject is
/// gone is `None`, as no decision can be made on it. With enforcement off every row is shown as
/// it is.
pub(crate) async fn readable_activities(
    pool: &PgPool,
    caller: &MaybeAuthUser,
    rows: Vec<activities::Model>,
) -> Result<Vec<Option<activities::Model>>> {
    if !auth::require_auth() {
        return Ok(rows.into_iter().map(Some).collect());
    }
    let mut decisions: HashMap<(String, Uuid), Option<bool>> = HashMap::new();
    let mut shown = Vec::with_capacity(rows.len());
    for mut row in rows {
        let key = (row.subject_kind.clone(), row.subject_pid);
        let decision = if let Some(decision) = decisions.get(&key) {
            *decision
        } else {
            let decision =
                crate::notifications::subject_attrs(pool, &row.subject_kind, row.subject_pid)
                    .await?
                    .and_then(|attrs| {
                        auth::authorize_record(
                            caller,
                            authentication_verifier::Action::Read,
                            &attrs,
                        )
                        .ok()
                    })
                    .map(|obligations| obligations.iter().any(|o| o == "mask"));
            decisions.insert(key, decision);
            decision
        };
        // `None`: denied or gone, so not shown; `Some(true)`: read masked.
        shown.push(decision.map(|masked| {
            if masked {
                row.summary = auth::MASKED.to_string().into();
            }
            row
        }));
    }
    Ok(shown)
}

/// `PUT /api/activities/{pid}/done` — tick a task activity.
#[debug_handler]
async fn activity_done(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let mut txn = db::pool(&ctx).begin().await?;
    let row = rows::activity_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    authorize_subject_write(&mut *txn, &caller, &row.subject_kind, row.subject_pid).await?;
    if row.kind != "task" {
        return Err(unprocessable("only task activities can be marked done"));
    }
    let row = sqlx::query_as!(
        activities::Model,
        "UPDATE activities SET done = true WHERE id = $1 RETURNING created_at, updated_at, id, pid, subject_kind, subject_pid, kind, occurred_at, \
            actor_ref, summary, due_on, done, deleted_at AS \"deleted_at: DateTimeWithTimeZone\", \
            sentiment, assignee_ref, remind_at AS \"remind_at: DateTimeWithTimeZone\"",
        row.id,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "activity",
        row.pid,
        "updated",
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    let mut row = row;
    if auth::require_auth() {
        let masked =
            crate::notifications::subject_attrs(db::pool(&ctx), &row.subject_kind, row.subject_pid)
                .await?
                .is_none_or(|attrs| {
                    auth::authorize_record(&caller, authentication_verifier::Action::Read, &attrs)
                        .map_or(true, |obligations| obligations.iter().any(|o| o == "mask"))
                });
        if masked {
            row.summary = auth::MASKED.to_string().into();
        }
    }
    format::json(row)
}

/// The relationship routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/contacts", post(create_contact))
        .add("/contacts", get(list_contacts))
        .add("/contacts/{pid}", get(get_contact))
        .add("/contacts/{pid}", put(update_contact))
        .add("/contacts/{pid}/duplicates", get(contact_duplicates))
        .add("/contacts/{pid}/duplicates/defer", post(defer_duplicate))
        .add(
            "/contacts/{pid}/duplicates/defer",
            delete(clear_duplicate_deferral),
        )
        .add("/contacts/{pid}/repoint", post(repoint_contact))
        .add("/accounts", post(create_account))
        .add("/accounts", get(list_accounts))
        .add("/accounts/{pid}", get(get_account))
        .add("/accounts/{pid}", put(update_account))
        .add("/activities", post(create_activity))
        .add("/activities", get(list_activities))
        .add("/activities/{pid}/done", put(activity_done))
}
