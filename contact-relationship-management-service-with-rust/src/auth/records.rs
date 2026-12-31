//! Per-record decisions: resource attributes, masking, request attributes, break-glass.

use super::{
    Action, BTreeMap, Claims, ENTITY, MaybeAuthUser, StatusCode, accounts, contacts, deals, leads,
    policy, require_auth, tickets,
};

/// The `owner` and `owner_ref` attributes of a record owned by the person `owner_ref` (a `person:`
/// URN): `owner` is the bare id after the scheme, the form a sign-in subject takes, so a `$sub` rule
/// matches it; `owner_ref` is the URN as stored. An unowned record has neither key, so an ownership
/// rule never matches it.
fn owner_attrs(owner_ref: Option<&str>) -> BTreeMap<String, Vec<String>> {
    let mut attrs = BTreeMap::new();
    if let Some(owner_ref) = owner_ref {
        let owner = owner_ref.split_once(':').map_or(owner_ref, |(_, id)| id);
        attrs.insert("owner".to_string(), vec![owner.to_string()]);
        attrs.insert("owner_ref".to_string(), vec![owner_ref.to_string()]);
    }
    attrs
}

/// Record-level attributes from columns a query loaded, for a count that does not load the records:
/// the owner, and each named attribute that has a value.
#[must_use]
pub fn record_attrs_of(
    owner_ref: Option<&str>,
    named: &[(&str, Option<&str>)],
) -> BTreeMap<String, Vec<String>> {
    let mut attrs = owner_attrs(owner_ref);
    for (name, value) in named {
        if let Some(value) = value {
            attrs.insert((*name).to_string(), vec![(*value).to_string()]);
        }
    }
    attrs
}

/// Derive the **record-level resource attributes** of a stored deal
/// for the ABAC decision (`authorization-attributes.md` §9). Keys a
/// policy matches with `resource.<key>`:
///
/// | Resource key | From | Example tokens |
/// |---|---|---|
/// | `resource.owner` | `Deal::owner_ref` | the bare person uuid, the sign-in subject (enables `$sub` ownership, CRM-D18) |
/// | `resource.owner_ref` | `Deal::owner_ref` | the full `person:` URN |
/// | `resource.status` | `won`/`closed_at` | `open`, `won`, `lost` |
///
/// A deployment can then write e.g. "allow write only when
/// `resource.owner = $sub`" (rep ownership, CRM-R15), or "allow a
/// **masked** read otherwise" (an `allow` rule with the `mask`
/// obligation) — entirely as policy, no code change.
#[must_use]
pub fn deal_resource_attrs(deal: &deals::Model) -> BTreeMap<String, Vec<String>> {
    let mut attrs = owner_attrs(deal.owner_ref.as_deref());
    let status = if deal.closed_at.is_none() {
        "open"
    } else if deal.won {
        "won"
    } else {
        "lost"
    };
    attrs.insert("status".to_string(), vec![status.to_string()]);
    attrs.insert("entity".to_string(), vec!["deal".to_string()]);
    attrs.insert("pid".to_string(), vec![deal.pid.to_string()]);
    attrs
}

/// Record-level resource attributes of a **contact**: `resource.owner`
/// (bare person uuid + full URN, when owned) and `resource.status`.
#[must_use]
pub fn contact_resource_attrs(contact: &contacts::Model) -> BTreeMap<String, Vec<String>> {
    let mut attrs = owner_attrs(contact.owner_ref.as_deref());
    attrs.insert("status".to_string(), vec![contact.status.clone()]);
    attrs.insert("entity".to_string(), vec!["contact".to_string()]);
    attrs.insert("pid".to_string(), vec![contact.pid.to_string()]);
    attrs
}

/// Record-level resource attributes of an **account** (CRM-T403; the owner's decision, 2026-12-24):
/// `resource.owner` and `resource.owner_ref` (when owned) and `resource.tier`.
#[must_use]
pub fn account_resource_attrs(account: &accounts::Model) -> BTreeMap<String, Vec<String>> {
    let mut attrs = record_attrs_of(
        account.owner_ref.as_deref(),
        &[("tier", Some(&account.tier))],
    );
    attrs.insert("entity".to_string(), vec!["account".to_string()]);
    attrs.insert("pid".to_string(), vec![account.pid.to_string()]);
    attrs
}

/// Whether `caller` may read an account with this owner and tier, for a query that does not load the
/// account (CRM-T403). Always true with enforcement off.
#[must_use]
pub fn may_read_account(caller: &MaybeAuthUser, owner_ref: Option<&str>, tier: &str) -> bool {
    let attrs = record_attrs_of(owner_ref, &[("tier", Some(tier))]);
    authorize_record(caller, Action::Read, &attrs).is_ok()
}

/// The accounts of `rows` that `caller` may read: what a list or a view of accounts shows
/// (CRM-T403).
#[must_use]
pub fn readable_account_rows(
    caller: &MaybeAuthUser,
    rows: Vec<accounts::Model>,
) -> Vec<accounts::Model> {
    rows.into_iter()
        .filter(|account| {
            authorize_record(caller, Action::Read, &account_resource_attrs(account)).is_ok()
        })
        .collect()
}

/// Record-level resource attributes of a **lead** (AG-18): `resource.owner` / `resource.owner_ref`
/// (when owned), `resource.status`, and `resource.source`.
#[must_use]
pub fn lead_resource_attrs(lead: &leads::Model) -> BTreeMap<String, Vec<String>> {
    let mut attrs = owner_attrs(lead.owner_ref.as_deref());
    attrs.insert("status".to_string(), vec![lead.status.clone()]);
    attrs.insert("source".to_string(), vec![lead.source.clone()]);
    attrs.insert("entity".to_string(), vec!["lead".to_string()]);
    attrs.insert("pid".to_string(), vec![lead.pid.to_string()]);
    attrs
}

/// Record-level resource attributes of a **ticket** (CRM-T321, CRM-T326): `resource.owner` and
/// `resource.owner_ref` (the assignee, when there is one), `resource.team` (when assigned to a
/// team), `resource.status`, `resource.priority` and `resource.channel`. A deployment can then
/// confine a ticket to its assignee or owning team, or hide a channel, as policy.
#[must_use]
pub fn ticket_resource_attrs(ticket: &tickets::Model) -> BTreeMap<String, Vec<String>> {
    let mut attrs = ticket_attrs_of(
        ticket.assignee_ref.as_deref(),
        &ticket.status,
        &ticket.priority,
        &ticket.channel,
        ticket.team.as_deref(),
    );
    attrs.insert("entity".to_string(), vec!["ticket".to_string()]);
    attrs.insert("pid".to_string(), vec![ticket.pid.to_string()]);
    attrs
}

/// [`ticket_resource_attrs`] from the five columns it reads, for a query that loads only those.
#[must_use]
pub fn ticket_attrs_of(
    assignee_ref: Option<&str>,
    status: &str,
    priority: &str,
    channel: &str,
    team: Option<&str>,
) -> BTreeMap<String, Vec<String>> {
    let mut attrs = owner_attrs(assignee_ref);
    attrs.insert("status".to_string(), vec![status.to_string()]);
    attrs.insert("priority".to_string(), vec![priority.to_string()]);
    attrs.insert("channel".to_string(), vec![channel.to_string()]);
    if let Some(team) = team {
        attrs.insert("team".to_string(), vec![team.to_string()]);
    }
    attrs
}

/// The tickets of `rows` that `caller` may read (CRM-T321).
#[must_use]
pub fn readable_ticket_rows(
    caller: &MaybeAuthUser,
    rows: Vec<tickets::Model>,
) -> Vec<tickets::Model> {
    rows.into_iter()
        .filter(|ticket| may_read_ticket(caller, &ticket_resource_attrs(ticket)))
        .collect()
}

/// How many of these tickets `caller` may read, each given by the five columns its decision reads
/// (assignee, status, priority, channel, team): a count that leaves the others out (CRM-T321,
/// CRM-T326).
#[must_use]
pub fn readable_tickets<'a>(
    caller: &MaybeAuthUser,
    tickets: impl IntoIterator<Item = (Option<&'a str>, &'a str, &'a str, &'a str, Option<&'a str>)>,
) -> usize {
    tickets
        .into_iter()
        .filter(|(assignee, status, priority, channel, team)| {
            may_read_ticket(
                caller,
                &ticket_attrs_of(*assignee, status, priority, channel, *team),
            )
        })
        .count()
}

/// Whether `caller` may read a ticket with these attributes: what a count of tickets asks, so
/// that a count does not reveal a ticket the caller could not list (owner's decision,
/// 2026-11-26). Always true with enforcement off.
#[must_use]
pub fn may_read_ticket(caller: &MaybeAuthUser, attrs: &BTreeMap<String, Vec<String>>) -> bool {
    authorize_record(caller, Action::Read, attrs).is_ok()
}

/// Whether `caller` may read a deal with this owner and status (`open`, `won` or `lost`), for a
/// total that does not load the deals: one that added in a deal the caller is denied would show its
/// amount when it is the only one (CRM-T321). Always true with enforcement off.
#[must_use]
pub fn may_read_deal(caller: &MaybeAuthUser, owner_ref: Option<&str>, status: &str) -> bool {
    let attrs = record_attrs_of(owner_ref, &[("status", Some(status))]);
    authorize_record(caller, Action::Read, &attrs).is_ok()
}

/// Whether `caller` may read a contact with this owner and status, for a count that does not load the
/// contacts (CRM-T444; the owner's decision, 2026-12-24). One that is gone has neither, and is
/// decided as an unowned record. Always true with enforcement off.
#[must_use]
pub fn may_read_contact(
    caller: &MaybeAuthUser,
    owner_ref: Option<&str>,
    status: Option<&str>,
) -> bool {
    let attrs = record_attrs_of(owner_ref, &[("status", status)]);
    authorize_record(caller, Action::Read, &attrs).is_ok()
}

/// Whether `caller` may read a lead with this owner, status and source, for a count that does not
/// load the leads (CRM-T444; the owner's decision, 2026-12-24). Always true with enforcement off.
#[must_use]
pub fn may_read_lead(
    caller: &MaybeAuthUser,
    owner_ref: Option<&str>,
    status: &str,
    source: &str,
) -> bool {
    let attrs = record_attrs_of(
        owner_ref,
        &[("status", Some(status)), ("source", Some(source))],
    );
    authorize_record(caller, Action::Read, &attrs).is_ok()
}

/// The deals of `rows` that `caller` may read: what a total of deals adds up (CRM-T321).
#[must_use]
pub fn readable_deal_rows(caller: &MaybeAuthUser, rows: Vec<deals::Model>) -> Vec<deals::Model> {
    rows.into_iter()
        .filter(|deal| authorize_record(caller, Action::Read, &deal_resource_attrs(deal)).is_ok())
        .collect()
}

/// The fields of a record a write's answer hides, by who is asking.
pub struct Hidden<'a> {
    /// Set to `null` when the caller reads the record masked or not at all.
    pub nulled: &'a [&'a str],
    /// Set to [`MASKED`] when the caller reads the record masked or not at all.
    pub masked: &'a [&'a str],
    /// What names the record: set to [`MASKED`] when the caller is denied reading it. A masked read
    /// shows it.
    pub names: &'a [&'a str],
}

/// The answer to a write, as `caller`'s own read of the record would show it: a caller who may write
/// a record but not read it is not told its name (owner's decision, 2026-12-19; CRM-T278).
#[must_use]
pub fn mask_written(
    caller: &MaybeAuthUser,
    resource: &BTreeMap<String, Vec<String>>,
    body: serde_json::Value,
    hidden: &Hidden<'_>,
) -> serde_json::Value {
    let read = authorize_record(caller, Action::Read, resource);
    mask_for_read(read.ok().as_deref(), body, hidden)
}

/// [`mask_written`] given the read's obligations, `None` for a denied read.
#[must_use]
pub(super) fn mask_for_read(
    obligations: Option<&[String]>,
    body: serde_json::Value,
    hidden: &Hidden<'_>,
) -> serde_json::Value {
    if obligations.is_some_and(|o| !o.iter().any(|o| o == "mask")) {
        return body;
    }
    let body = mask_text_json(mask_json(body, hidden.nulled), hidden.masked);
    if obligations.is_some() {
        body
    } else {
        mask_text_json(body, hidden.names)
    }
}

/// The placeholder shown for a redacted text field under the `mask`
/// obligation (spec `auth.md`).
pub const MASKED: &str = "\u{2022}\u{2022}\u{2022}";

/// Apply the `mask` obligation to a JSON value: set each named
/// top-level key to `null` (CRM-R15 masks **amounts** — deal values,
/// forecast totals, ROI — while structure stays visible). Setting to
/// `null` rather than `0` keeps the family's honesty rule: a masked
/// amount is *absent*, never a fake zero.
#[must_use]
pub fn mask_json(mut value: serde_json::Value, keys: &[&str]) -> serde_json::Value {
    if let Some(object) = value.as_object_mut() {
        for key in keys {
            if object.contains_key(*key) {
                object.insert((*key).to_string(), serde_json::Value::Null);
            }
        }
    }
    value
}

/// Apply the `mask` obligation to a **text** field (CRM-R15 masks
/// contact channel detail): set each named top-level key to
/// [`MASKED`] rather than `null`. Unlike an amount, a redacted string
/// has no "looks like a real value" failure mode `null` is guarding
/// against for [`mask_json`] — a visible, obviously-redacted
/// placeholder keeps the field's type (a string, not an absence) while
/// still hiding the content.
#[must_use]
pub fn mask_text_json(mut value: serde_json::Value, keys: &[&str]) -> serde_json::Value {
    if let Some(object) = value.as_object_mut() {
        for key in keys {
            if object.contains_key(*key) {
                object.insert(
                    (*key).to_string(),
                    serde_json::Value::String(MASKED.to_string()),
                );
            }
        }
    }
    value
}

/// Environment attributes for the current request, for the `env.*`
/// policy namespace (`authorization-attributes.md` §10). Derived here —
/// not in the pure engine — so the clock stays at the service edge and
/// the engine stays deterministic:
///
/// | Env key | Meaning |
/// |---|---|
/// | `env.hour` | Current UTC hour, `0`–`23`. |
/// | `env.after_hours` | `true` outside 08:00–17:59 UTC, else `false`. |
///
/// A deployment can then write e.g. "deny write when
/// `env.after_hours=true` unless `access=admin`". With no `env.*` rule
/// these attributes are inert.
#[must_use]
pub fn request_env_attrs() -> BTreeMap<String, Vec<String>> {
    env_attrs_at(u32::from(crate::clock::now().utc().hour().unsigned_abs()))
}

/// Pure derivation of the environment attributes for a given UTC `hour`
/// (`0`–`23`), split out of [`request_env_attrs`] so it is unit-testable
/// without a clock.
#[must_use]
pub(super) fn env_attrs_at(hour: u32) -> BTreeMap<String, Vec<String>> {
    let after_hours = !(8..18).contains(&hour);
    let mut env = BTreeMap::new();
    env.insert("hour".to_string(), vec![hour.to_string()]);
    env.insert("after_hours".to_string(), vec![after_hours.to_string()]);
    env
}

/// Whether `claims` are of the supplier's support persona (CRM-R103): the attribute the reference
/// policy's supplier rules match.
#[must_use]
pub fn is_supplier_support(claims: &Claims) -> bool {
    claims
        .attrs
        .get("supplier_support")
        .is_some_and(|values| values.iter().any(|value| value == "true"))
}

/// Whether `claims` hold a live read elevation that counts: a break-glass grant is for the
/// customer's own staff, so one never counts for the supplier's support persona (CRM-R103), whatever
/// the mounted policy says about `env.break_glass`.
#[must_use]
pub(super) fn elevated(claims: &Claims, now: crate::time::Timestamp) -> bool {
    !is_supplier_support(claims) && crate::break_glass::registry().active(&claims.sub, now)
}

/// Build request environment attributes including live break-glass (`env.break_glass`),
/// customer-approved support grant (`env.support_grant`), and per-record second approval
/// (`env.support_grant_record`) when `resource` names an approved `(entity, pid)` (CRM-T280).
fn env_with_grants(
    claims: &Claims,
    resource: &BTreeMap<String, Vec<String>>,
) -> BTreeMap<String, Vec<String>> {
    let mut env = request_env_attrs();
    let now = crate::clock::now();
    if elevated(claims, now) {
        env.insert("break_glass".to_string(), vec!["true".to_string()]);
    }
    let sub = claims.sub.as_str();
    let grants = crate::support_grants::registry();
    if grants.active(sub, now) {
        env.insert("support_grant".to_string(), vec!["true".to_string()]);
        if let (Some(entity), Some(pid_str)) = (
            resource.get("entity").and_then(|v| v.first()),
            resource.get("pid").and_then(|v| v.first()),
        ) && let Ok(pid) = uuid::Uuid::parse_str(pid_str)
            && grants.record_approved(sub, entity, pid, now)
        {
            env.insert("support_grant_record".to_string(), vec!["true".to_string()]);
        }
    }
    env
}

/// **Record-level** authorization for a handler that has loaded the
/// target record: evaluate the policy with the record's resource
/// attributes ([`stay_resource_attrs`] / [`ward_resource_attrs`]) and
/// the request's environment attributes
/// ([`request_env_attrs`]). A finer, second pass on top of the coarse
/// blanket guard — the guard already required a valid token and a
/// coarse (entity-level) allow before the handler ran; this refines the
/// decision with attributes of the *specific* record and the request
/// context.
///
/// Gated on the same `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH` flag as the blanket guard:
/// when enforcement is **off** this is a no-op (behaviour-neutral, no
/// authn/authz); when **on**, the blanket guard guarantees a token, so
/// absent claims here are a `401` fail-safe.
///
/// # Errors
///
/// `401` if enforcement is on but no verified claims are present (should
/// not happen behind the blanket guard — fail safe). `403` if the policy
/// denies the action given the record's / request's attributes (the
/// message names the deciding rule).
/// On an **allow**, returns the decision's **obligations** — advisory
/// instructions the handler must honour, e.g. `["mask"]` (return the
/// masked view). When enforcement is off the vec is empty (no authz).
pub fn authorize_record(
    caller: &MaybeAuthUser,
    action: Action,
    resource: &BTreeMap<String, Vec<String>>,
) -> Result<Vec<String>, (StatusCode, String)> {
    if !require_auth() {
        return Ok(Vec::new());
    }
    let claims = caller
        .claims()
        .ok_or((StatusCode::UNAUTHORIZED, "missing bearer token".to_string()))?;
    let env = env_with_grants(claims, resource);
    let decision = policy()
        .current()
        .evaluate_with_context(claims, action, ENTITY, resource, &env);
    if decision.allowed {
        Ok(decision.obligations)
    } else {
        Err((StatusCode::FORBIDDEN, decision.reason))
    }
}

/// Whether the policy lets `claims` read a record with these `resource` attributes. Always true
/// when enforcement is off. The same decision [`authorize_record`] makes, as a yes or no, for a
/// list that leaves out what the caller may not see (CRM-R32).
#[must_use]
pub fn may_read(claims: &Claims, resource: &BTreeMap<String, Vec<String>>) -> bool {
    if !require_auth() {
        return true;
    }
    let env = env_with_grants(claims, resource);
    policy()
        .current()
        .evaluate_with_context(claims, Action::Read, ENTITY, resource, &env)
        .allowed
}

/// What the sweep knows of a user who is not making a request: who they are and nothing else
/// (a token's attributes exist only on a request). `worker_ref` is the user's `person:` URN
/// (CRM-D18); its id is the sign-in subject.
#[must_use]
pub fn claims_for_worker(worker_ref: &str) -> Claims {
    Claims {
        sub: worker_ref
            .split_once(':')
            .map_or(worker_ref, |(_, id)| id)
            .to_string(),
        email: String::new(),
        name: String::new(),
        iss: String::new(),
        aud: String::new(),
        exp: i64::MAX,
        iat: 0,
        nbf: None,
        sid: String::new(),
        scope: Vec::new(),
        roles: Vec::new(),
        attrs: BTreeMap::new(),
    }
}

/// Whether the caller currently holds a live break-glass grant (CRM-T44).
#[must_use]
pub fn break_glass_active(caller: &MaybeAuthUser) -> bool {
    caller
        .claims()
        .is_some_and(|claims| elevated(claims, crate::clock::now()))
}

/// Whether the caller's **collection-level** read carries the `mask`
/// obligation (CRM-T32). Aggregate views (forecast, pipeline value,
/// campaign cost and ROI) have no single record to match, so the decision
/// is made with no `resource.*` attributes: a rule that depends on
/// `resource.owner` does not apply, and a caller is unmasked only by a
/// rule that does not need one (service, admin, manager in the reference
/// policy). With enforcement off this is always `false`.
///
/// # Errors
///
/// `401` without a token and `403` when the policy denies the read.
pub fn aggregate_masked(caller: &MaybeAuthUser) -> Result<bool, (StatusCode, String)> {
    authorize_record(caller, Action::Read, &BTreeMap::new())
        .map(|obligations| obligations.iter().any(|o| o == "mask"))
}
