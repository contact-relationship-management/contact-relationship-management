//! Stakeholder-engagement / innovation-partnership / confederation
//! sub-resources — all **declared** data (a role, a grid score, a
//! partnership stage, a membership) recorded by an operator; nothing
//! here is inferred. Lifecycles live in
//! [`crate::rules::engagement`]; the derived views live in
//! [`super::insights`].

//!
//! On `sqlx` since CRM-T212 (CRM-D24): each change and its audit row commit in one transaction.

use crate::controllers::PidPath;
use crate::db;
use crate::json::Json;
use crate::models::DateTimeWithTimeZone;
use axa::extract::Path;
use axa::prelude::*;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use super::relationships::{authorize_account, written_account};
use super::unprocessable;
use crate::models::_entities::{
    accounts, activities, contacts, memberships, partnerships, working_groups,
};
use crate::models::audit_logs::Model as Audit;
use crate::models::records;
use crate::models::rows;
use crate::rules::engagement as rules;
use crate::validation::Problems;
use authentication_verifier::Action;

/// The auth extractor (actor stamping only).
use crate::auth::MaybeAuthUser;

/// `PUT /api/contacts/{pid}/stakeholder` body — declared typing; an
/// omitted field clears the declaration.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContactStakeholderPayload {
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    influence: Option<i32>,
    #[serde(default)]
    interest: Option<i32>,
}

/// `PUT /api/contacts/{pid}/stakeholder` — declare (or clear) a
/// contact's stakeholder role and power–interest scores (1–5).
#[debug_handler]
async fn declare_contact_stakeholder(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<ContactStakeholderPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.token_opt("role", rules::STAKEHOLDER_ROLES, payload.role.as_deref());
    for (field, score) in [
        ("influence", payload.influence),
        ("interest", payload.interest),
    ] {
        if let Some(score) = score
            && !rules::valid_grid_score(score)
        {
            problems.push(format!("{field} must be between 1 and 5"));
        }
    }
    problems.finish()?;
    let mut txn = db::pool(&ctx).begin().await?;
    let existing = rows::contact(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    crate::auth::authorize_record(
        &caller,
        authentication_verifier::Action::Write,
        &crate::auth::contact_resource_attrs(&existing),
    )
    .map_err(super::record_rejection)?;
    let row = sqlx::query_as!(
        contacts::Model,
        "UPDATE contacts SET stakeholder_role = $2, influence = $3, interest = $4 \
            WHERE pid = $1 AND deleted_at IS NULL RETURNING created_at, updated_at, id, pid, person_ref, account_pid, owner_ref, display_name, \
            status, job_title, preferred_channel, marketing_consent, consent_changed_at AS \
            \"consent_changed_at: DateTimeWithTimeZone\", deleted_at AS \"deleted_at: \
            DateTimeWithTimeZone\", stakeholder_role, influence, interest, merged_into_pid, family_name, \
            given_name, consent_jurisdiction",
        pid,
        payload.role,
        payload.influence,
        payload.interest,
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?;
    Audit::record_on(
        &mut txn,
        "contact",
        row.pid,
        "stakeholder_declared",
        caller.actor(),
        Some(serde_json::json!({
            "role": payload.role, "influence": payload.influence, "interest": payload.interest,
        })),
    )
    .await?;
    txn.commit().await?;
    let body = serde_json::to_value(&row).map_err(Error::wrap)?;
    format::json(super::relationships::mask_written_contact(
        &caller, &row, body,
    ))
}

/// `PUT /api/accounts/{pid}/stakeholder` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AccountStakeholderPayload {
    #[serde(default)]
    role: Option<String>,
}

/// `PUT /api/accounts/{pid}/stakeholder` — declare (or clear) an
/// account's stakeholder role.
#[debug_handler]
async fn declare_account_stakeholder(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<AccountStakeholderPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.token_opt("role", rules::STAKEHOLDER_ROLES, payload.role.as_deref());
    problems.finish()?;
    let mut txn = db::pool(&ctx).begin().await?;
    let account = rows::account_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    authorize_account(&caller, Action::Write, &account)?;
    let row = sqlx::query_as!(
        accounts::Model,
        "UPDATE accounts SET stakeholder_role = $2 WHERE pid = $1 AND deleted_at IS NULL \
            RETURNING created_at, updated_at, id, pid, organization_ref, owner_ref, display_name, tier, \
            industry, deleted_at AS \"deleted_at: DateTimeWithTimeZone\", stakeholder_role",
        pid,
        payload.role,
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?;
    Audit::record_on(
        &mut txn,
        "account",
        row.pid,
        "stakeholder_declared",
        caller.actor(),
        Some(serde_json::json!({ "role": payload.role })),
    )
    .await?;
    txn.commit().await?;
    format::json(written_account(&caller, &row)?)
}

/// `POST /api/accounts/{pid}/partnerships` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PartnershipPayload {
    kind: String,
    summary: String,
    #[serde(default)]
    started_on: Option<crate::time::Date>,
}

/// `POST /api/accounts/{pid}/partnerships` — open a partnership record
/// (starts at `scouting`).
#[debug_handler]
async fn create_partnership(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<PartnershipPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_token("kind", rules::PARTNERSHIP_KINDS, &payload.kind);
    problems.require_text("summary", &payload.summary);
    problems.cap_text("summary", &payload.summary);
    problems.finish()?;
    let pool = db::pool(&ctx);
    let account = find_account(pool, pid).await?;
    authorize_account(&caller, Action::Write, &account)?;
    let mut txn = pool.begin().await?;
    // Held until the partnership is saved, so an import's undo cannot remove it meanwhile (CRM-T410).
    if !rows::hold_live_account(&mut txn, account.pid).await? {
        return Err(Error::NotFound);
    }
    let row = sqlx::query_as!(
        partnerships::Model,
        "INSERT INTO partnerships (pid, account_pid, kind, stage, summary, started_on) \
            VALUES ($1, $2, $3, 'scouting', $4, $5) RETURNING created_at, updated_at, id, pid, account_pid, kind, stage, summary, started_on, \
            deleted_at AS \"deleted_at: DateTimeWithTimeZone\"",
        Uuid::new_v4(),
        account.pid,
        payload.kind,
        payload.summary,
        payload.started_on,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "partnership",
        row.pid,
        "created",
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(row)
}

/// `GET /api/accounts/{pid}/partnerships` — the account's partnership
/// records, newest first.
#[debug_handler]
async fn list_partnerships(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let account = find_account(pool, pid).await?;
    authorize_account(&caller, Action::Read, &account)?;
    format::json(rows::partnerships_of_account(pool, account.pid).await?)
}

/// `POST /api/partnerships/{pid}/stage` — the lifecycle move (forward
/// one step, or retire; the pure machine refuses everything else).
#[debug_handler]
async fn partnership_stage(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<super::StatusPayload>,
) -> Result<Response> {
    let mut txn = db::pool(&ctx).begin().await?;
    let row = rows::partnership_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    let account = rows::account(&mut *txn, row.account_pid)
        .await?
        .ok_or(Error::NotFound)?;
    authorize_account(&caller, Action::Write, &account)?;
    rules::partnership_transition(&row.stage, &payload.to)
        .map_err(|reason| unprocessable(&reason.to_string()))?;
    let updated = sqlx::query_as!(
        partnerships::Model,
        "UPDATE partnerships SET stage = $2 WHERE id = $1 RETURNING created_at, updated_at, id, pid, account_pid, kind, stage, summary, started_on, \
            deleted_at AS \"deleted_at: DateTimeWithTimeZone\"",
        row.id,
        payload.to,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "partnership",
        row.pid,
        "partnership_stage_changed",
        caller.actor(),
        Some(serde_json::json!({ "from": row.stage, "to": payload.to })),
    )
    .await?;
    txn.commit().await?;
    format::json(updated)
}

/// `PUT /api/accounts/{pid}/membership` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct MembershipPayload {
    joined_on: crate::time::Date,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    renewal_on: Option<crate::time::Date>,
}

/// `PUT /api/accounts/{pid}/membership` — declare or update the
/// account's confederation membership (one record per account).
#[debug_handler]
async fn upsert_membership(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<MembershipPayload>,
) -> Result<Response> {
    let status = payload
        .status
        .clone()
        .unwrap_or_else(|| "active".to_string());
    let mut problems = Problems::new();
    problems.require_token("status", rules::MEMBERSHIP_STATUSES, &status);
    problems.finish()?;
    let pool = db::pool(&ctx);
    let account = find_account(pool, pid).await?;
    authorize_account(&caller, Action::Write, &account)?;
    let mut txn = pool.begin().await?;
    // Held until the membership is saved, so an import's undo cannot remove it meanwhile (CRM-T410).
    if !rows::hold_live_account(&mut txn, account.pid).await? {
        return Err(Error::NotFound);
    }
    // One record per account: a deleted one is taken back into use, as before, so it is read
    // whatever its `deleted_at`.
    let existing = sqlx::query!(
        "SELECT id, deleted_at FROM memberships WHERE account_pid = $1 ORDER BY id LIMIT 1 \
         FOR UPDATE",
        account.pid,
    )
    .fetch_optional(&mut *txn)
    .await?;
    let row = match existing {
        Some(found) => {
            sqlx::query_as!(
                memberships::Model,
                "UPDATE memberships SET joined_on = $2, status = $3, renewal_on = $4, \
                    deleted_at = NULL WHERE id = $1 RETURNING created_at, updated_at, id, pid, account_pid, joined_on, status, renewal_on, \
            deleted_at AS \"deleted_at: DateTimeWithTimeZone\"",
                found.id,
                payload.joined_on,
                status,
                payload.renewal_on,
            )
            .fetch_one(&mut *txn)
            .await?
        }
        None => {
            sqlx::query_as!(
                memberships::Model,
                "INSERT INTO memberships (pid, account_pid, joined_on, status, renewal_on) \
                    VALUES ($1, $2, $3, $4, $5) RETURNING created_at, updated_at, id, pid, account_pid, joined_on, status, renewal_on, \
            deleted_at AS \"deleted_at: DateTimeWithTimeZone\"",
                Uuid::new_v4(),
                account.pid,
                payload.joined_on,
                status,
                payload.renewal_on,
            )
            .fetch_one(&mut *txn)
            .await?
        }
    };
    Audit::record_on(
        &mut txn,
        "membership",
        row.pid,
        "membership_declared",
        caller.actor(),
        Some(serde_json::json!({ "status": status, "renewal_on": payload.renewal_on })),
    )
    .await?;
    txn.commit().await?;
    format::json(row)
}

/// `POST /api/groups` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GroupPayload {
    name: String,
    #[serde(default)]
    purpose: Option<String>,
}

/// `POST /api/groups` — create a working group.
#[debug_handler]
async fn create_group(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<GroupPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_text("name", &payload.name);
    problems.cap_text("name", &payload.name);
    problems.cap_opt("purpose", payload.purpose.as_deref());
    problems.finish()?;
    let mut txn = db::pool(&ctx).begin().await?;
    let row = sqlx::query_as!(
        working_groups::Model,
        "INSERT INTO working_groups (pid, name, purpose) VALUES ($1, $2, $3) RETURNING created_at, updated_at, id, pid, name, purpose, deleted_at AS \"deleted_at: \
            DateTimeWithTimeZone\"",
        Uuid::new_v4(),
        payload.name,
        payload.purpose,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "working_group",
        row.pid,
        "created",
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(row)
}

/// `GET /api/groups` — all live working groups with member counts.
#[debug_handler]
async fn list_groups(State(ctx): State<AppContext>) -> Result<Response> {
    let pool = db::pool(&ctx);
    let groups = rows::working_groups(pool).await?;
    let counts: std::collections::BTreeMap<Uuid, i64> = sqlx::query!(
        "SELECT group_pid, COUNT(*) AS \"n!\" FROM working_group_members GROUP BY group_pid"
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|row| (row.group_pid, row.n))
    .collect();
    let view: Vec<serde_json::Value> = groups
        .iter()
        .map(|group| {
            serde_json::json!({
                "pid": group.pid,
                "name": group.name,
                "purpose": group.purpose,
                "members": counts.get(&group.pid).copied().unwrap_or(0),
            })
        })
        .collect();
    format::json(view)
}

/// `POST` / `PUT /api/groups/{pid}/members` body (CRM-T324, idea 10: optional role and dates).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct MemberPayload {
    contact_pid: Uuid,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    joined_on: Option<crate::time::Date>,
    #[serde(default)]
    left_on: Option<crate::time::Date>,
}

fn validate_member_meta(payload: &MemberPayload) -> Result<Option<String>> {
    let mut problems = Problems::new();
    let role = match payload.role.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                if trimmed.chars().count() > 64 {
                    problems.push_field("role", "role exceeds 64 characters");
                }
                if trimmed.chars().any(char::is_control) {
                    problems.push_field("role", "role contains a control character");
                }
                Some(trimmed)
            }
        }
        None => None,
    };
    if let (Some(joined), Some(left)) = (payload.joined_on, payload.left_on)
        && left < joined
    {
        problems.push_field("left_on", "left_on cannot be before joined_on");
    }
    problems.finish()?;
    Ok(role)
}

/// `POST /api/groups/{pid}/members` — add a contact to the roster
/// (`422` if already a member).
#[debug_handler]
async fn add_member(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Path(pid): Path<String>,
    Json(payload): Json<MemberPayload>,
) -> Result<Response> {
    let role = validate_member_meta(&payload)?;
    let pool = db::pool(&ctx);
    let group = find_group(pool, &pid).await?;
    let contact = rows::contact(pool, payload.contact_pid)
        .await?
        .ok_or(Error::NotFound)?;
    crate::auth::authorize_record(
        &caller,
        authentication_verifier::Action::Write,
        &crate::auth::contact_resource_attrs(&contact),
    )
    .map_err(super::record_rejection)?;
    let mut txn = pool.begin().await?;
    // A contact being erased or merged: wait for it, then add nothing for one that is gone (CRM-T409).
    if !rows::hold_live_contact(&mut txn, contact.pid).await? {
        return Err(Error::NotFound);
    }
    let already = sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM working_group_members WHERE group_pid = $1 \
         AND contact_pid = $2) AS \"found!\"",
        group.pid,
        contact.pid,
    )
    .fetch_one(&mut *txn)
    .await?;
    if already {
        return Err(unprocessable("contact is already a member of this group"));
    }
    sqlx::query!(
        "INSERT INTO working_group_members (group_pid, contact_pid, role, joined_on, left_on) \
         VALUES ($1, $2, $3, $4, $5)",
        group.pid,
        contact.pid,
        role,
        payload.joined_on,
        payload.left_on,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "working_group",
        group.pid,
        "member_added",
        caller.actor(),
        Some(serde_json::json!({
            "contact_pid": contact.pid,
            "role": role,
            "joined_on": payload.joined_on,
            "left_on": payload.left_on,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(serde_json::json!({
        "group_pid": group.pid,
        "contact_pid": contact.pid,
        "role": role,
        "joined_on": payload.joined_on,
        "left_on": payload.left_on,
    }))
}

/// `PUT /api/groups/{pid}/members` — update a member's role and/or dates on a network
/// (`404` if not a member; CRM-T324, idea 10).
#[debug_handler]
async fn update_member(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Path(pid): Path<String>,
    Json(payload): Json<MemberPayload>,
) -> Result<Response> {
    let role = validate_member_meta(&payload)?;
    let pool = db::pool(&ctx);
    let group = find_group(pool, &pid).await?;
    let contact = rows::contact(pool, payload.contact_pid)
        .await?
        .ok_or(Error::NotFound)?;
    crate::auth::authorize_record(
        &caller,
        authentication_verifier::Action::Write,
        &crate::auth::contact_resource_attrs(&contact),
    )
    .map_err(super::record_rejection)?;
    let mut txn = pool.begin().await?;
    if !rows::hold_live_contact(&mut txn, contact.pid).await? {
        return Err(Error::NotFound);
    }
    let updated = sqlx::query!(
        "UPDATE working_group_members SET role = $3, joined_on = $4, left_on = $5 \
         WHERE group_pid = $1 AND contact_pid = $2",
        group.pid,
        contact.pid,
        role,
        payload.joined_on,
        payload.left_on,
    )
    .execute(&mut *txn)
    .await?
    .rows_affected();
    if updated == 0 {
        return Err(Error::NotFound);
    }
    Audit::record_on(
        &mut txn,
        "working_group",
        group.pid,
        "member_updated",
        caller.actor(),
        Some(serde_json::json!({
            "contact_pid": contact.pid,
            "role": role,
            "joined_on": payload.joined_on,
            "left_on": payload.left_on,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(serde_json::json!({
        "group_pid": group.pid,
        "contact_pid": contact.pid,
        "role": role,
        "joined_on": payload.joined_on,
        "left_on": payload.left_on,
    }))
}

/// A member of a group's roster.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "GroupRosterMember")]
pub(crate) struct RosterMember {
    pid: Uuid,
    display_name: String,
    account_pid: Option<Uuid>,
    stakeholder_role: Option<String>,
    role: Option<String>,
    joined_on: Option<crate::time::Date>,
    left_on: Option<crate::time::Date>,
}

/// `GET /api/groups/{pid}`: the group, its roster and the recent activity of its members.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[expect(
    clippy::struct_field_names,
    reason = "`group` is the response member clients read"
)]
pub(crate) struct Group {
    group: working_groups::Model,
    roster: Vec<RosterMember>,
    feed: Vec<activities::Model>,
    /// How the feed was derived.
    feed_note: &'static str,
}

/// `GET /api/groups/{pid}` — the group, its roster (with each
/// member's account), and the recent activity feed derived from the
/// members' recorded activities (cap 50; derivation disclosed).
#[debug_handler]
async fn get_group(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Path(pid): Path<String>,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let group = find_group(pool, &pid).await?;
    let member_rows = sqlx::query!(
        "SELECT contact_pid, role, joined_on, left_on \
         FROM working_group_members WHERE group_pid = $1 ORDER BY id",
        group.pid,
    )
    .fetch_all(pool)
    .await?;
    let member_pids: Vec<Uuid> = member_rows.iter().map(|r| r.contact_pid).collect();
    let member_meta: std::collections::HashMap<_, _> = member_rows
        .into_iter()
        .map(|r| (r.contact_pid, (r.role, r.joined_on, r.left_on)))
        .collect();
    let contact_rows = rows::contacts_page(pool, Some(&member_pids), i64::MAX, 0).await?;
    let visible_contacts: Vec<&contacts::Model> = contact_rows
        .iter()
        .filter(|contact| {
            crate::auth::authorize_record(
                &caller,
                authentication_verifier::Action::Read,
                &crate::auth::contact_resource_attrs(contact),
            )
            .is_ok()
        })
        .collect();
    let roster: Vec<RosterMember> = visible_contacts
        .iter()
        .map(|contact| {
            let (role, joined_on, left_on) = member_meta
                .get(&contact.pid)
                .cloned()
                .unwrap_or((None, None, None));
            RosterMember {
                pid: contact.pid,
                display_name: contact.display_name.clone(),
                account_pid: contact.account_pid,
                stakeholder_role: contact.stakeholder_role.clone(),
                role,
                joined_on,
                left_on,
            }
        })
        .collect();
    let visible_pids: Vec<Uuid> = visible_contacts.iter().map(|c| c.pid).collect();
    let feed = if visible_pids.is_empty() {
        Vec::new()
    } else {
        let raw = rows::recent_activities_of_contacts(pool, &visible_pids, 50).await?;
        super::relationships::readable_activities(pool, &caller, raw)
            .await?
            .into_iter()
            .flatten()
            .collect()
    };
    // A read of what is held about a record is audited, and refused if it cannot be (CRM-R104).
    Audit::record_read_on(
        pool,
        "working_group",
        group.pid,
        "group_read",
        caller.actor(),
        Some(serde_json::json!({ "members": roster.len() })),
    )
    .await?;
    format::json(Group {
        group,
        roster,
        feed,
        feed_note: "recent contact-subject activities of roster members (cap 50)",
    })
}

/// Find one live working group by pid, or 404.
async fn find_group(pool: &PgPool, pid: &str) -> Result<working_groups::Model> {
    rows::working_group(pool, records::parse_pid(pid)?)
        .await?
        .ok_or(Error::NotFound)
}

/// The live account `pid`, or `404`.
async fn find_account(pool: &PgPool, pid: Uuid) -> Result<accounts::Model> {
    rows::account(pool, pid).await?.ok_or(Error::NotFound)
}

/// One member of an account team (CRM-T324, idea 11).
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub(crate) struct AccountTeamMember {
    pub person_ref: String,
    pub role: String,
    pub added_at: DateTimeWithTimeZone,
    pub added_by: Option<String>,
}

/// `PUT /api/accounts/{pid}/team` body (CRM-T324, idea 11).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AccountTeamMemberPayload {
    person_ref: String,
    role: String,
}

/// `DELETE /api/accounts/{pid}/team?person_ref=` query (CRM-T324, idea 11).
#[derive(Debug, Deserialize)]
struct RemoveTeamMemberQuery {
    person_ref: String,
}

/// `DELETE /api/accounts/{pid}/team` response (CRM-T324, idea 11).
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct AccountTeamRemoved {
    removed: bool,
}

/// `GET /api/accounts/{pid}/team` — list the account's team members (CRM-T324, idea 11).
#[debug_handler]
async fn list_account_team(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let account = find_account(pool, pid).await?;
    authorize_account(&caller, Action::Read, &account)?;
    let members = sqlx::query!(
        "SELECT person_ref, role, added_at AS \"added_at: DateTimeWithTimeZone\", added_by \
         FROM account_team_members WHERE account_pid = $1 ORDER BY role, person_ref",
        account.pid,
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|row| AccountTeamMember {
        person_ref: row.person_ref,
        role: row.role,
        added_at: row.added_at,
        added_by: row.added_by,
    })
    .collect::<Vec<_>>();
    format::json(members)
}

/// `PUT /api/accounts/{pid}/team` — add or update an account team member (CRM-T324, idea 11).
#[debug_handler]
async fn upsert_account_team_member(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<AccountTeamMemberPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    let person_ref = payload.person_ref.trim().to_string();
    if !person_ref.starts_with("person:")
        || person_ref.len() <= "person:".len()
        || person_ref.len() > 128
    {
        problems.push_field("person_ref", "person_ref must be a person: URN");
    } else if person_ref.chars().any(char::is_control) {
        problems.push_field("person_ref", "person_ref contains a control character");
    }
    let role = payload.role.trim().to_string();
    if role.is_empty() {
        problems.push_field("role", "role cannot be blank");
    } else if role.chars().count() > 64 {
        problems.push_field("role", "role exceeds 64 characters");
    } else if role.chars().any(char::is_control) {
        problems.push_field("role", "role contains a control character");
    }
    problems.finish()?;
    let now = crate::clock::now();
    let actor = caller.actor().map(ToString::to_string);
    let pool = db::pool(&ctx);
    let account = find_account(pool, pid).await?;
    authorize_account(&caller, Action::Write, &account)?;
    let mut txn = pool.begin().await?;
    if !rows::hold_live_account(&mut txn, account.pid).await? {
        return Err(Error::NotFound);
    }
    let row = sqlx::query!(
        "INSERT INTO account_team_members (account_pid, person_ref, role, added_at, added_by) \
         VALUES ($1, $2, $3, $4, $5) \
         ON CONFLICT (account_pid, person_ref) DO UPDATE SET \
           role = EXCLUDED.role, \
           added_at = EXCLUDED.added_at, \
           added_by = EXCLUDED.added_by \
         RETURNING person_ref, role, added_at AS \"added_at: DateTimeWithTimeZone\", added_by",
        account.pid,
        person_ref,
        role,
        now,
        actor,
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "account",
        account.pid,
        "team_member_set",
        caller.actor(),
        Some(serde_json::json!({ "person_ref": row.person_ref, "role": row.role })),
    )
    .await?;
    txn.commit().await?;
    format::json(AccountTeamMember {
        person_ref: row.person_ref,
        role: row.role,
        added_at: row.added_at,
        added_by: row.added_by,
    })
}

/// `DELETE /api/accounts/{pid}/team?person_ref=` — remove a member from an account team (CRM-T324, idea 11).
#[debug_handler]
async fn remove_account_team_member(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    axa::extract::Query(query): axa::extract::Query<RemoveTeamMemberQuery>,
) -> Result<Response> {
    let person_ref = query.person_ref.trim().to_string();
    if person_ref.is_empty() {
        return Err(crate::controllers::invalid_field(
            "person_ref",
            "person_ref is required",
        ));
    }
    let pool = db::pool(&ctx);
    let account = find_account(pool, pid).await?;
    authorize_account(&caller, Action::Write, &account)?;
    let mut txn = pool.begin().await?;
    if !rows::hold_live_account(&mut txn, account.pid).await? {
        return Err(Error::NotFound);
    }
    let removed = sqlx::query!(
        "DELETE FROM account_team_members WHERE account_pid = $1 AND person_ref = $2",
        account.pid,
        person_ref,
    )
    .execute(&mut *txn)
    .await?
    .rows_affected();
    if removed == 0 {
        return Err(Error::NotFound);
    }
    Audit::record_on(
        &mut txn,
        "account",
        account.pid,
        "team_member_removed",
        caller.actor(),
        Some(serde_json::json!({ "person_ref": person_ref })),
    )
    .await?;
    txn.commit().await?;
    format::json(AccountTeamRemoved { removed: true })
}

const EXERCISE_STATUSES: &[&str] = &["planned", "open", "closed", "archived"];
const PARTICIPANT_OUTCOMES: &[&str] = &["invited", "responded", "declined", "no_response"];

/// An engagement exercise definition (CRM-T324, idea 7).
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub(crate) struct EngagementExercise {
    pub pid: Uuid,
    pub title: String,
    pub purpose: String,
    pub status: String,
    pub opens_on: Option<crate::time::Date>,
    pub closes_on: Option<crate::time::Date>,
    pub summary: Option<String>,
    pub created_at: DateTimeWithTimeZone,
}

/// `POST /api/engagement-exercises` body (CRM-T324, idea 7).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct EngagementExercisePayload {
    title: String,
    purpose: String,
    #[serde(default = "default_planned")]
    status: String,
    #[serde(default)]
    opens_on: Option<crate::time::Date>,
    #[serde(default)]
    closes_on: Option<crate::time::Date>,
    #[serde(default)]
    summary: Option<String>,
}

fn default_planned() -> String {
    "planned".to_string()
}

/// One visible participant in an engagement exercise (CRM-T324, idea 7).
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub(crate) struct ExerciseParticipant {
    pub contact_pid: Uuid,
    pub display_name: String,
    pub outcome: String,
    pub invited_on: Option<crate::time::Date>,
    pub responded_on: Option<crate::time::Date>,
}

/// `GET /api/engagement-exercises/{pid}` response (CRM-T324, idea 7).
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct EngagementExerciseDetail {
    exercise: EngagementExercise,
    participants: Vec<ExerciseParticipant>,
}

/// `PUT /api/engagement-exercises/{pid}/participants` body (CRM-T324, idea 7).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExerciseParticipantPayload {
    contact_pid: Uuid,
    #[serde(default = "default_invited")]
    outcome: String,
    #[serde(default)]
    invited_on: Option<crate::time::Date>,
    #[serde(default)]
    responded_on: Option<crate::time::Date>,
}

fn default_invited() -> String {
    "invited".to_string()
}

/// `GET /api/engagement-exercises` — list engagement exercises (CRM-T324, idea 7).
#[debug_handler]
async fn list_exercises(State(ctx): State<AppContext>) -> Result<Response> {
    let rows = sqlx::query!(
        "SELECT pid, title, purpose, status, opens_on, closes_on, summary, \
           created_at AS \"created_at: DateTimeWithTimeZone\" \
         FROM engagement_exercises ORDER BY created_at DESC, pid ASC"
    )
    .fetch_all(db::pool(&ctx))
    .await?
    .into_iter()
    .map(|r| EngagementExercise {
        pid: r.pid,
        title: r.title,
        purpose: r.purpose,
        status: r.status,
        opens_on: r.opens_on,
        closes_on: r.closes_on,
        summary: r.summary,
        created_at: r.created_at,
    })
    .collect::<Vec<_>>();
    format::json(rows)
}

/// `POST /api/engagement-exercises` — create a structured engagement exercise linked to an active
/// consent purpose (CRM-T323, CRM-T324 idea 7).
#[debug_handler]
async fn create_exercise(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<EngagementExercisePayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    let title = payload.title.trim().to_string();
    if title.is_empty() {
        problems.push_field("title", "title cannot be blank");
    } else if title.chars().count() > 200 {
        problems.push_field("title", "title exceeds 200 characters");
    } else if title.chars().any(char::is_control) {
        problems.push_field("title", "title contains a control character");
    }
    problems.require_token("status", EXERCISE_STATUSES, &payload.status);
    if let (Some(opens), Some(closes)) = (payload.opens_on, payload.closes_on)
        && closes < opens
    {
        problems.push_field("closes_on", "closes_on cannot be before opens_on");
    }
    let summary = match payload.summary {
        Some(raw) => {
            let trimmed = raw.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                if trimmed.chars().count() > 1000 {
                    problems.push_field("summary", "summary exceeds 1000 characters");
                }
                if trimmed.chars().any(char::is_control) {
                    problems.push_field("summary", "summary contains a control character");
                }
                Some(trimmed)
            }
        }
        None => None,
    };
    problems.finish()?;
    let pool = db::pool(&ctx);
    let Some(purpose_def) = crate::consent_profiles::purpose(pool, &payload.purpose).await? else {
        return Err(crate::controllers::invalid_field(
            "purpose",
            "purpose must be a defined consent purpose",
        ));
    };
    if !purpose_def.active {
        return Err(crate::controllers::invalid_field(
            "purpose",
            "cannot create an engagement exercise with a retired consent purpose",
        ));
    }
    let pid = Uuid::new_v4();
    let now = crate::clock::now();
    let actor = caller.actor().map(ToString::to_string);
    let mut txn = pool.begin().await?;
    sqlx::query!(
        "INSERT INTO engagement_exercises \
         (pid, title, purpose, status, opens_on, closes_on, summary, created_at, updated_at, created_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8, $9)",
        pid,
        title,
        payload.purpose,
        payload.status,
        payload.opens_on,
        payload.closes_on,
        summary,
        now,
        actor,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "engagement_exercise",
        pid,
        "created",
        caller.actor(),
        Some(serde_json::json!({ "purpose": payload.purpose, "status": payload.status })),
    )
    .await?;
    txn.commit().await?;
    format::json(EngagementExercise {
        pid,
        title,
        purpose: payload.purpose,
        status: payload.status,
        opens_on: payload.opens_on,
        closes_on: payload.closes_on,
        summary,
        created_at: now,
    })
}

/// `GET /api/engagement-exercises/{pid}` — detail with visible participants (CRM-T324, idea 7).
#[debug_handler]
async fn get_exercise(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let row = sqlx::query!(
        "SELECT pid, title, purpose, status, opens_on, closes_on, summary, \
           created_at AS \"created_at: DateTimeWithTimeZone\" \
         FROM engagement_exercises WHERE pid = $1",
        pid,
    )
    .fetch_optional(pool)
    .await?
    .ok_or(Error::NotFound)?;
    let exercise = EngagementExercise {
        pid: row.pid,
        title: row.title,
        purpose: row.purpose,
        status: row.status,
        opens_on: row.opens_on,
        closes_on: row.closes_on,
        summary: row.summary,
        created_at: row.created_at,
    };
    let part_rows = sqlx::query!(
        "SELECT contact_pid, outcome, invited_on, responded_on \
         FROM engagement_exercise_participants WHERE exercise_pid = $1 ORDER BY contact_pid",
        exercise.pid,
    )
    .fetch_all(pool)
    .await?;
    let cpids: Vec<Uuid> = part_rows.iter().map(|r| r.contact_pid).collect();
    let contacts = rows::contacts_page(pool, Some(&cpids), i64::MAX, 0).await?;
    let visible: std::collections::HashMap<Uuid, String> = contacts
        .into_iter()
        .filter(|c| {
            crate::auth::authorize_record(
                &caller,
                Action::Read,
                &crate::auth::contact_resource_attrs(c),
            )
            .is_ok()
        })
        .map(|c| (c.pid, c.display_name))
        .collect();
    let participants: Vec<ExerciseParticipant> = part_rows
        .into_iter()
        .filter_map(|p| {
            let display_name = visible.get(&p.contact_pid)?.clone();
            Some(ExerciseParticipant {
                contact_pid: p.contact_pid,
                display_name,
                outcome: p.outcome,
                invited_on: p.invited_on,
                responded_on: p.responded_on,
            })
        })
        .collect();
    Audit::record_read_on(
        pool,
        "engagement_exercise",
        exercise.pid,
        "exercise_read",
        caller.actor(),
        Some(serde_json::json!({ "participants": participants.len() })),
    )
    .await?;
    format::json(EngagementExerciseDetail {
        exercise,
        participants,
    })
}

/// `PUT /api/engagement-exercises/{pid}/participants` — record or update a contact's
/// participation in an engagement exercise (CRM-T324, idea 7).
#[debug_handler]
async fn upsert_exercise_participant(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<ExerciseParticipantPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_token("outcome", PARTICIPANT_OUTCOMES, &payload.outcome);
    if let (Some(inv), Some(resp)) = (payload.invited_on, payload.responded_on)
        && resp < inv
    {
        problems.push_field("responded_on", "responded_on cannot be before invited_on");
    }
    problems.finish()?;
    let pool = db::pool(&ctx);
    let exists = sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM engagement_exercises WHERE pid = $1) AS \"found!\"",
        pid,
    )
    .fetch_one(pool)
    .await?;
    if !exists {
        return Err(Error::NotFound);
    }
    let contact = rows::contact(pool, payload.contact_pid)
        .await?
        .ok_or(Error::NotFound)?;
    crate::auth::authorize_record(
        &caller,
        Action::Write,
        &crate::auth::contact_resource_attrs(&contact),
    )
    .map_err(super::record_rejection)?;
    let now = crate::clock::now();
    let actor = caller.actor().map(ToString::to_string);
    let mut txn = pool.begin().await?;
    if !rows::hold_live_contact(&mut txn, contact.pid).await? {
        return Err(Error::NotFound);
    }
    sqlx::query!(
        "INSERT INTO engagement_exercise_participants \
         (exercise_pid, contact_pid, invited_on, responded_on, outcome, recorded_at, recorded_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) \
         ON CONFLICT (exercise_pid, contact_pid) DO UPDATE SET \
           invited_on = EXCLUDED.invited_on, \
           responded_on = EXCLUDED.responded_on, \
           outcome = EXCLUDED.outcome, \
           recorded_at = EXCLUDED.recorded_at, \
           recorded_by = EXCLUDED.recorded_by",
        pid,
        contact.pid,
        payload.invited_on,
        payload.responded_on,
        payload.outcome,
        now,
        actor,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "engagement_exercise",
        pid,
        "participant_set",
        caller.actor(),
        Some(serde_json::json!({
            "contact_pid": contact.pid,
            "outcome": payload.outcome,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(ExerciseParticipant {
        contact_pid: contact.pid,
        display_name: contact.display_name,
        outcome: payload.outcome,
        invited_on: payload.invited_on,
        responded_on: payload.responded_on,
    })
}

/// The engagement routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/engagement-exercises", get(list_exercises))
        .add("/engagement-exercises", post(create_exercise))
        .add("/engagement-exercises/{pid}", get(get_exercise))
        .add(
            "/engagement-exercises/{pid}/participants",
            put(upsert_exercise_participant),
        )
        .add(
            "/contacts/{pid}/stakeholder",
            put(declare_contact_stakeholder),
        )
        .add(
            "/accounts/{pid}/stakeholder",
            put(declare_account_stakeholder),
        )
        .add("/accounts/{pid}/partnerships", post(create_partnership))
        .add("/accounts/{pid}/partnerships", get(list_partnerships))
        .add("/accounts/{pid}/team", get(list_account_team))
        .add("/accounts/{pid}/team", put(upsert_account_team_member))
        .add("/accounts/{pid}/team", delete(remove_account_team_member))
        .add("/partnerships/{pid}/stage", post(partnership_stage))
        .add("/accounts/{pid}/membership", put(upsert_membership))
        .add("/groups", post(create_group))
        .add("/groups", get(list_groups))
        .add("/groups/{pid}", get(get_group))
        .add("/groups/{pid}/members", post(add_member))
        .add("/groups/{pid}/members", put(update_member))
}
