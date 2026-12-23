//! Consent per purpose (CRM-R29): reading and writing the state of each purpose.
//!
//! The default purpose (`marketing`) lives in `contacts.marketing_consent`, as it always has, so
//! everything that read it still works. Every other purpose is a row in `contact_consents`; no
//! row means `never`. Only `granted` allows a send.
//!
//! On `sqlx` since CRM-T215 (CRM-D24).

use std::collections::BTreeMap;

use crate::time::Timestamp;
use serde::Serialize;
use sqlx::{PgConnection, PgExecutor};
use uuid::Uuid;

use crate::models::_entities::contacts;
use crate::rules::tokens::{DEFAULT_PURPOSE, PURPOSES};

/// One purpose and where the contact stands on it.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentPurpose")]
pub struct PurposeState {
    /// `marketing`, `newsletter`, `events` or `product_updates`.
    pub purpose: String,
    /// `granted`, `withdrawn`, `never` or `pending`.
    pub state: String,
    /// When it last changed; absent for a purpose nobody has asked about.
    pub changed_at: Option<Timestamp>,
}

/// The states held for the non-default purposes, with when they changed.
///
/// # Errors
///
/// A database error.
pub async fn others<'e>(
    db: impl PgExecutor<'e>,
    contact: Uuid,
) -> Result<BTreeMap<String, (String, Timestamp)>, sqlx::Error> {
    Ok(sqlx::query!(
        "SELECT purpose, state, changed_at FROM contact_consents WHERE contact_pid = $1 \
         AND channel = 'email'",
        contact,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|row| (row.purpose, (row.state, row.changed_at)))
    .collect())
}

/// The contact's state for `purpose`. A purpose nobody has asked about is `never`.
///
/// # Errors
///
/// A database error.
pub async fn state_of<'e>(
    db: impl PgExecutor<'e>,
    contact: &contacts::Model,
    purpose: &str,
) -> Result<String, sqlx::Error> {
    if purpose == DEFAULT_PURPOSE {
        return Ok(contact.marketing_consent.clone());
    }
    Ok(others(db, contact.pid)
        .await?
        .remove(purpose)
        .map_or_else(|| "never".to_string(), |(state, _)| state))
}

/// The state of every purpose, in the fixed order.
///
/// # Errors
///
/// A database error.
pub async fn all<'e>(
    db: impl PgExecutor<'e>,
    contact: &contacts::Model,
) -> Result<Vec<PurposeState>, sqlx::Error> {
    let mut held = others(db, contact.pid).await?;
    Ok(PURPOSES
        .iter()
        .map(|purpose| {
            if *purpose == DEFAULT_PURPOSE {
                PurposeState {
                    purpose: (*purpose).to_string(),
                    state: contact.marketing_consent.clone(),
                    changed_at: contact.consent_changed_at,
                }
            } else if let Some((state, at)) = held.remove(*purpose) {
                PurposeState {
                    purpose: (*purpose).to_string(),
                    state,
                    changed_at: Some(at),
                }
            } else {
                PurposeState {
                    purpose: (*purpose).to_string(),
                    state: "never".to_string(),
                    changed_at: None,
                }
            }
        })
        .collect())
}

/// Set the state of a non-default purpose.
///
/// # Errors
///
/// A database error.
pub async fn set_other<'e>(
    db: impl PgExecutor<'e>,
    contact: Uuid,
    purpose: &str,
    state: &str,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO contact_consents (contact_pid, purpose, state, changed_at) \
         VALUES ($1, $2, $3, $4) \
         ON CONFLICT (contact_pid, purpose, channel) DO UPDATE SET state = $3, changed_at = $4",
        contact,
        purpose,
        state,
        at,
    )
    .execute(db)
    .await
    .map(|_| ())
}

/// Whether the last thing the person decided about `purpose` on `channel` was to withdraw it: the
/// newest `granted` or `withdrawn` event is a withdrawal. A `pending` recorded after it is only a
/// question, so the withdrawal is still in force (CRM-T426).
///
/// # Errors
///
/// A database error.
pub async fn withdrawal_in_force<'e>(
    db: impl PgExecutor<'e>,
    contact: Uuid,
    purpose: &str,
    channel: &str,
) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query_scalar!(
        "SELECT action = 'withdrawn' AS \"withdrawn!\" FROM consent_events \
         WHERE contact_pid = $1 AND purpose = $2 AND channel = $3 \
         AND action IN ('granted', 'withdrawn') ORDER BY occurred_at DESC, id DESC LIMIT 1",
        contact,
        purpose,
        channel,
    )
    .fetch_optional(db)
    .await?
    .unwrap_or(false))
}

/// End what a withdrawal of `purpose` ends: the contact's active nurture enrolments in sequences
/// sent under it, and the confirmation links asked for before it (CRM-T426). Returns how many
/// enrolments were exited.
///
/// # Errors
///
/// A database error.
pub async fn exit_enrolments(
    db: &mut PgConnection,
    contact: Uuid,
    purpose: &str,
) -> Result<u64, sqlx::Error> {
    crate::link_tokens::void_confirmations(&mut *db, contact, purpose).await?;
    // A deleted sequence's enrolments are exited too, as before: the withdrawal covers them.
    sqlx::query!(
        "UPDATE nurture_enrollments SET status = 'exited', next_due_at = NULL \
         WHERE contact_pid = $1 AND status = 'active' AND deleted_at IS NULL \
         AND sequence_pid IN (SELECT pid FROM nurture_sequences WHERE purpose = $2 \
         /* whatever the sequence's deleted_at */)",
        contact,
        purpose,
    )
    .execute(&mut *db)
    .await
    .map(|r| r.rows_affected())
}

/// The purpose a message was sent under: its campaign's, or its nurture step's sequence's. A
/// message that cannot be found is `marketing`.
///
/// # Errors
///
/// A database error.
pub async fn purpose_of_message<'e>(
    db: impl PgExecutor<'e>,
    message: Uuid,
) -> Result<String, sqlx::Error> {
    // The message was sent, so its campaign or sequence counts deleted or not, as before.
    Ok(sqlx::query_scalar!(
        "SELECT purpose AS \"purpose!\" FROM campaigns WHERE pid = $1 \
         /* whatever deleted_at holds: the mail went out */ \
         UNION ALL \
         SELECT q.purpose FROM nurture_steps s JOIN nurture_sequences q ON q.pid = s.sequence_pid \
         WHERE s.pid = $1 LIMIT 1",
        message,
    )
    .fetch_optional(db)
    .await?
    .unwrap_or_else(|| DEFAULT_PURPOSE.to_string()))
}

/// How one non-default purpose combined in a merge or an unmerge.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentPurposeOutcome")]
pub struct PurposeOutcome {
    /// The purpose.
    pub purpose: String,
    /// The receiving contact's state before.
    pub before: String,
    /// The other contact's state.
    pub other: String,
    /// The state the receiving contact has now: the stricter of the two.
    pub result: String,
}

/// Make `target` at least as strict as `other` on every non-default purpose (CRM-R24,
/// CRM-R26: consent never widens). Where that changes `target`, the state is written, a
/// consent event records it with `source`, and a withdrawal exits the matching enrolments.
/// Returns every purpose either contact holds something for.
///
/// # Errors
///
/// A database error.
pub async fn tighten(
    db: &mut PgConnection,
    target: Uuid,
    other: Uuid,
    source: &str,
) -> Result<Vec<PurposeOutcome>, sqlx::Error> {
    let mine = others(&mut *db, target).await?;
    let theirs = others(&mut *db, other).await?;
    let now = crate::clock::now();
    let mut out = Vec::new();
    for purpose in PURPOSES.iter().filter(|p| **p != DEFAULT_PURPOSE) {
        let held = |m: &BTreeMap<String, (String, Timestamp)>| {
            m.get(*purpose)
                .map_or_else(|| "never".to_string(), |(state, _)| state.clone())
        };
        let (before, other_state) = (held(&mine), held(&theirs));
        if !mine.contains_key(*purpose) && !theirs.contains_key(*purpose) {
            continue;
        }
        let result = crate::rules::merge::stricter_consent(&before, &other_state).to_string();
        if result != before {
            set_other(&mut *db, target, purpose, &result, now).await?;
            sqlx::query!(
                "INSERT INTO consent_events (pid, contact_pid, action, source, purpose, \
                 occurred_at) VALUES ($1, $2, $3, $4, $5, $6)",
                Uuid::new_v4(),
                target,
                result,
                source,
                *purpose,
                now,
            )
            .execute(&mut *db)
            .await?;
            if result == "withdrawn" {
                exit_enrolments(&mut *db, target, purpose).await?;
            }
        }
        out.push(PurposeOutcome {
            purpose: (*purpose).to_string(),
            before,
            other: other_state,
            result,
        });
    }
    Ok(out)
}
