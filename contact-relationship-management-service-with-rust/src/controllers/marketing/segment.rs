//! Segments and their preview (CRM-R7).

use super::{
    AppContext, Audit, Deserialize, Error, MaybeAuthUser, PidRef, Problems, Response, Result,
    State, Uuid, contacts, debug_handler, format, segment_rules, segments, tokens,
};
use crate::rules::absent::OrEmpty;
use std::collections::{HashMap, HashSet};

use sqlx::PgPool;

use crate::controllers::PidPath;
use crate::db;
use crate::json::Json;
use crate::models::rows;

/// `POST /api/segments` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SegmentPayload {
    name: String,
    /// The filter language of `rules::segment` (see the segment spec).
    #[serde(default)]
    #[schemars(with = "serde_json::Map<String, serde_json::Value>")]
    filter: segment_rules::Filter,
}

/// `POST /api/segments`.
#[debug_handler]
pub(super) async fn create_segment(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<SegmentPayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    problems.require_text("name", &payload.name);
    for status in &payload.filter.statuses {
        problems.require_token("filter.statuses", tokens::CONTACT_STATUSES, status);
    }
    for channel in &payload.filter.channels {
        problems.require_token("filter.channels", tokens::CHANNELS, channel);
    }
    for tier in &payload.filter.account_tiers {
        problems.require_token("filter.account_tiers", tokens::ACCOUNT_TIERS, tier);
    }
    // Tags are tidied the way a record's are, so a segment and a record agree on a name.
    let mut filter = payload.filter.clone();
    match crate::rules::tags::set_of(&payload.filter.tags) {
        Ok(tags) => filter.tags = tags,
        Err(why) => problems.push_field("filter.tags", why),
    }
    problems.finish()?;
    let pid = Uuid::new_v4();
    let mut txn = db::pool(&ctx).begin().await?;
    sqlx::query!(
        "INSERT INTO segments (pid, name, filter) VALUES ($1, $2, $3)",
        pid,
        payload.name,
        serde_json::to_value(&filter)
            .map_err(|_| Error::string("the segment filter could not be stored"))?,
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(&mut txn, "segment", pid, "created", caller.actor(), None).await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// The contacts a segment matches right now, gated on consent for `purpose` under `send_code`.
pub(super) async fn evaluate_segment(
    pool: &PgPool,
    segment: &segments::Model,
    purpose: &str,
    send_code: Option<&str>,
) -> Result<Vec<contacts::Model>> {
    evaluate_selected(pool, segment, purpose, send_code, None).await
}

pub(super) async fn evaluate_selected(
    pool: &PgPool,
    segment: &segments::Model,
    purpose: &str,
    send_code: Option<&str>,
    pids: Option<&[Uuid]>,
) -> Result<Vec<contacts::Model>> {
    Ok(
        evaluate_with_decisions(pool, segment, purpose, send_code, pids)
            .await?
            .into_iter()
            .map(|(contact, _)| contact)
            .collect(),
    )
}

/// Evaluate `segment` and return each matching contact together with its consent [`Decision`]
/// (CRM-D21 / CRM-T166). Employees are always excluded (`!facts.employee`); consent is evaluated
/// under the applicable jurisdiction profile (defaulting to strict `opt_in` when no profile applies).
pub(super) async fn evaluate_with_decisions(
    pool: &PgPool,
    segment: &segments::Model,
    purpose: &str,
    send_code: Option<&str>,
    pids: Option<&[Uuid]>,
) -> Result<Vec<(contacts::Model, crate::consent_profiles::Decision)>> {
    let filter: segment_rules::Filter = crate::json::stored(segment.filter.clone(), "filter")?;
    let all = rows::selected_contacts(pool, pids).await?;
    let facts = facts_of_all(pool, &all, purpose).await?;
    let profiles = crate::consent_profiles::load(&mut *pool.acquire().await?).await?;
    let (calendar, _) = crate::controllers::organization::mail_settings(pool).await?;
    let now = crate::clock::now();
    let day = crate::rules::periods::today_in(now, &calendar.zone);
    let decisions = crate::consent_profiles::decide_many(
        pool,
        &profiles,
        &all,
        purpose,
        crate::rules::consent_regime::SEND_CHANNEL,
        send_code,
        now,
        day,
    )
    .await?;
    Ok(all
        .into_iter()
        .zip(facts)
        .zip(decisions)
        .filter(|((_, facts), decision)| {
            !facts.employee && segment_rules::clauses_match(&filter, facts) && decision.sends()
        })
        .map(|((contact, _), decision)| (contact, decision))
        .collect())
}

/// Each contact's segment facts, in the order given, from four queries whatever the number of
/// contacts (CRM-T243): their accounts' tiers, their tags, which of them are employees, and their
/// consent for `purpose` when it is not `marketing` (whose state is on the contact). One query a
/// contact for each of these made a preview of a few thousand contacts take most of a second and
/// hold a connection all the while.
pub(super) async fn facts_of_all(
    pool: &PgPool,
    contacts: &[contacts::Model],
    purpose: &str,
) -> Result<Vec<segment_rules::ContactFacts>> {
    let pids: Vec<Uuid> = contacts.iter().map(|c| c.pid).collect();
    let account_pids: Vec<Uuid> = contacts.iter().filter_map(|c| c.account_pid).collect();
    let tiers: HashMap<Uuid, String> = sqlx::query!(
        "SELECT pid, tier FROM accounts WHERE pid = ANY($1) AND deleted_at IS NULL",
        &account_pids,
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|row| (row.pid, row.tier))
    .collect();
    let mut tags: HashMap<Uuid, Vec<String>> = HashMap::new();
    for row in sqlx::query!(
        "SELECT g.subject_pid, t.name FROM taggings g JOIN tags t ON t.pid = g.tag_pid \
         WHERE g.subject_pid = ANY($1) ORDER BY g.subject_pid, lower(t.name)",
        &pids,
    )
    .fetch_all(pool)
    .await?
    {
        tags.entry(row.subject_pid).or_default().push(row.name);
    }
    let employees: HashSet<Uuid> = crate::models::employments::employees_among(pool, &pids).await?;
    let consents: HashMap<Uuid, String> = if purpose == tokens::DEFAULT_PURPOSE {
        HashMap::new()
    } else {
        sqlx::query!(
            "SELECT contact_pid, state FROM contact_consents \
             WHERE contact_pid = ANY($1) AND purpose = $2 AND channel = 'email'",
            &pids,
            purpose,
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| (row.contact_pid, row.state))
        .collect()
    };
    Ok(contacts
        .iter()
        .map(|contact| segment_rules::ContactFacts {
            consent: if purpose == tokens::DEFAULT_PURPOSE {
                contact.marketing_consent.clone()
            } else {
                // A purpose nobody has asked about is `never`, as `consents::state_of` says.
                consents
                    .get(&contact.pid)
                    .cloned()
                    .unwrap_or_else(|| "never".to_string())
            },
            status: contact.status.clone(),
            channel: contact.preferred_channel.as_str().to_string(),
            account_tier: contact.account_pid.and_then(|a| tiers.get(&a).cloned()),
            tags: tags.remove(&contact.pid).or_empty(),
            employee: employees.contains(&contact.pid),
        })
        .collect())
}

/// `GET /api/segments/{pid}/preview` query.
#[derive(Debug, Deserialize)]
pub(super) struct PreviewQuery {
    /// The consent purpose to gate on (`marketing` when absent).
    purpose: Option<String>,
}

/// `GET /api/segments/{pid}/preview`: how many contacts match, and a few names.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct Preview {
    count: usize,
    sample: Vec<String>,
}

/// `GET /api/segments/{pid}/preview` — count + sample before
/// scheduling (CRM-R7).
#[debug_handler]
pub(super) async fn preview_segment(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    axa::extract::Query(query): axa::extract::Query<PreviewQuery>,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let purpose = query.purpose.as_deref().unwrap_or(tokens::DEFAULT_PURPOSE);
    if crate::consent_profiles::purpose(pool, purpose)
        .await?
        .is_none()
    {
        return Err(crate::controllers::invalid_field(
            "purpose",
            "purpose must be a defined consent purpose",
        ));
    }
    let segment = rows::segment(pool, pid).await?.ok_or(Error::NotFound)?;
    let matched = preview_contacts(pool, &segment, purpose, &caller).await?;
    let sample: Vec<_> = matched
        .iter()
        .take(5)
        .map(|c| c.display_name.clone())
        .collect();
    // The sample is names: a read of personal data, audited and refused if it cannot be (CRM-R104).
    Audit::record_read_on(
        pool,
        "segment",
        segment.pid,
        "segment_preview_read",
        caller.actor(),
        Some(serde_json::json!({ "count": matched.len(), "sampled": sample.len() })),
    )
    .await?;
    format::json(Preview {
        count: matched.len(),
        sample,
    })
}

/// Segment and campaign previews share both filter restrictions and record visibility.
pub(super) async fn preview_contacts(
    pool: &PgPool,
    segment: &segments::Model,
    purpose: &str,
    caller: &MaybeAuthUser,
) -> Result<Vec<contacts::Model>> {
    Ok(
        preview_contacts_with_decisions(pool, segment, purpose, None, caller)
            .await?
            .into_iter()
            .map(|(contact, _)| contact)
            .collect(),
    )
}

/// Same as [`preview_contacts`], returning each visible contact with its consent decision under
/// `send_code`.
pub(super) async fn preview_contacts_with_decisions(
    pool: &PgPool,
    segment: &segments::Model,
    purpose: &str,
    send_code: Option<&str>,
    caller: &MaybeAuthUser,
) -> Result<Vec<(contacts::Model, crate::consent_profiles::Decision)>> {
    if crate::auth::require_auth() {
        let filter: segment_rules::Filter = crate::json::stored(segment.filter.clone(), "filter")?;
        if (!filter.channels.is_empty() || !filter.tags.is_empty())
            && crate::auth::aggregate_masked(caller)
                .map_err(crate::controllers::record_rejection)?
        {
            return Err(crate::controllers::record_rejection((
                axum::http::StatusCode::FORBIDDEN,
                "masked callers cannot preview segments filtered by channel or tags".to_string(),
            )));
        }
    }
    Ok(
        evaluate_with_decisions(pool, segment, purpose, send_code, None)
            .await?
            .into_iter()
            .filter(|(contact, _)| {
                crate::auth::authorize_record(
                    caller,
                    authentication_verifier::Action::Read,
                    &crate::auth::contact_resource_attrs(contact),
                )
                .is_ok()
            })
            .collect(),
    )
}

/// `GET /api/segments`.
#[debug_handler]
pub(super) async fn list_segments(State(ctx): State<AppContext>) -> Result<Response> {
    format::json(rows::segments(db::pool(&ctx)).await?)
}
