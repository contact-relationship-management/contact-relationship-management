//! Contacts the worker service says are employees (CRM-R92), and the events it sent.
//!
//! Raw SQL over the two tables of migration 000052, like [`super::deliveries`]: an employment row
//! pauses marketing to the contact (segments leave them out, a campaign or nurture step skips
//! them) and its removal lifts the pause. Consent is never touched here. Migration 000053 adds
//! `employment_last_events`, the last hire or leave applied per person and organization, which
//! orders the events (CRM-R93).
//!
//! An employment stays on the contact it was recorded for when that contact is merged into another,
//! and counts for the one that is left (CRM-T426): the readers here follow `merged_into_pid` up from
//! the few contacts employed. An unmerge so gives it back, and a leave for the merged person ends it.
//!
//! On `sqlx` since CRM-T216 (CRM-D24): each function is one statement on any executor.

use std::collections::HashSet;

use axa::prelude::*;
use serde::Serialize;
use sqlx::PgExecutor;
use uuid::Uuid;

/// How often [`hold_contacts_of`] looks again when a contact it found was merged or erased meanwhile.
const HOLD_ATTEMPTS: u8 = 3;

/// One employment, as the contact's page and the subject-access export show it.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ContactEmployment")]
pub struct Employment {
    /// The employer, an `organization:` URN.
    pub organization_ref: String,
    /// The first day of employment WPM gave.
    pub since: crate::time::Date,
}

/// Which of `contacts` are employees of any organization, themselves or by a contact merged into
/// them (their marketing is paused).
///
/// # Errors
///
/// When the query fails.
pub async fn employees_among<'e>(
    db: impl PgExecutor<'e>,
    contacts: &[Uuid],
) -> Result<HashSet<Uuid>> {
    Ok(sqlx::query_scalar!(
        "WITH RECURSIVE held(pid) AS ( \
           SELECT contact_pid FROM contact_employments \
           UNION \
           SELECT c.merged_into_pid FROM held JOIN contacts c ON c.pid = held.pid \
           WHERE c.merged_into_pid IS NOT NULL /* deleted_at set: a merged contact */ \
         ) \
         SELECT pid AS \"pid!\" FROM held WHERE pid = ANY($1)",
        contacts,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .collect())
}

/// Whether the contact is an employee of any organization, themselves or by a contact merged into
/// them.
///
/// # Errors
///
/// When the query fails.
pub async fn is_employee<'e>(db: impl PgExecutor<'e>, contact_pid: Uuid) -> Result<bool> {
    Ok(!employees_among(db, &[contact_pid]).await?.is_empty())
}

/// The contact's employments, with those of the contacts merged into it, by organization; the
/// earliest day when two name one organization.
///
/// # Errors
///
/// When the query fails.
pub async fn of_contact<'e>(db: impl PgExecutor<'e>, contact_pid: Uuid) -> Result<Vec<Employment>> {
    Ok(sqlx::query_as!(
        Employment,
        "WITH RECURSIVE held(pid, organization_ref, since) AS ( \
           SELECT contact_pid, organization_ref, since FROM contact_employments \
           UNION \
           SELECT c.merged_into_pid, held.organization_ref, held.since \
           FROM held JOIN contacts c ON c.pid = held.pid \
           WHERE c.merged_into_pid IS NOT NULL /* deleted_at set: a merged contact */ \
         ) \
         SELECT organization_ref AS \"organization_ref!\", min(since) AS \"since!: crate::time::Date\" \
         FROM held WHERE pid = $1 GROUP BY organization_ref ORDER BY organization_ref",
        contact_pid,
    )
    .fetch_all(db)
    .await?)
}

/// The employments of any of the contacts, by organization.
///
/// # Errors
///
/// When the query fails.
pub async fn of_contacts<'e>(
    db: impl PgExecutor<'e>,
    contacts: &[Uuid],
) -> Result<Vec<Employment>> {
    Ok(sqlx::query_as!(
        Employment,
        "SELECT organization_ref, since FROM contact_employments \
         WHERE contact_pid = ANY($1) ORDER BY organization_ref, since",
        contacts,
    )
    .fetch_all(db)
    .await?)
}

/// Record an event id. `false` when it was already recorded: the event was applied before.
///
/// # Errors
///
/// When the statement fails.
pub async fn claim_event<'e>(db: impl PgExecutor<'e>, event_id: &str, kind: &str) -> Result<bool> {
    let done = sqlx::query!(
        "INSERT INTO wpm_events (event_id, kind, outcome) VALUES ($1, $2, 'received') \
         ON CONFLICT (event_id) DO NOTHING",
        event_id,
        kind,
    )
    .execute(db)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Note what an event did.
///
/// # Errors
///
/// When the statement fails.
pub async fn settle_event<'e>(
    db: impl PgExecutor<'e>,
    event_id: &str,
    outcome: &str,
) -> Result<()> {
    sqlx::query!(
        "UPDATE wpm_events SET outcome = $2 WHERE event_id = $1",
        event_id,
        outcome,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The contacts that carry `person_ref`: the live ones, and those merged into a contact that is live
/// now, whether the merged contact's own row still names the person or, after a retention sweep, only
/// the merge ledger does. Each one's live contact is held until the transaction ends
/// ([`super::rows::hold_live_contact`]): one being erased is waited for and left out, so no employment
/// is written on a contact whose erasure has already deleted them, and one being merged is waited for
/// and found again by the contact it was merged into (CRM-T426, CRM-T427).
///
/// # Errors
///
/// When a query fails.
pub async fn hold_contacts_of(
    conn: &mut sqlx::PgConnection,
    person_ref: &str,
) -> Result<Vec<Uuid>> {
    let mut held = Vec::new();
    for _ in 0..HOLD_ATTEMPTS {
        held.clear();
        let found = sqlx::query!(
            "WITH RECURSIVE up(carrier, holder, id, merged_into_pid, deleted_at) AS ( \
               SELECT pid, pid, id, merged_into_pid, deleted_at FROM contacts \
               WHERE person_ref = $1 OR pid IN (SELECT merged_pid FROM contact_merges \
                 WHERE merged_person_ref = $1 AND unmerged_at IS NULL) \
               UNION \
               SELECT up.carrier, c.pid, c.id, c.merged_into_pid, c.deleted_at \
               FROM up JOIN contacts c ON c.pid = up.merged_into_pid \
             ) \
             SELECT carrier AS \"carrier!\", holder AS \"holder!\" FROM up \
             WHERE deleted_at IS NULL ORDER BY id, carrier",
            person_ref,
        )
        .fetch_all(&mut *conn)
        .await?;
        let mut moved = false;
        for row in found {
            if super::rows::hold_live_contact(&mut *conn, row.holder).await? {
                held.push(row.carrier);
            } else {
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    Ok(held)
}

/// Mark the contact an employee of `organization_ref`. `false` when they already were (the first
/// record is kept).
///
/// # Errors
///
/// When the statement fails.
pub async fn record<'e>(
    db: impl PgExecutor<'e>,
    contact_pid: Uuid,
    person_ref: &str,
    organization_ref: &str,
    since: crate::time::Date,
    event_id: &str,
) -> Result<bool> {
    let done = sqlx::query!(
        "INSERT INTO contact_employments \
           (contact_pid, person_ref, organization_ref, since, source_event_id) \
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT (contact_pid, organization_ref) DO NOTHING",
        contact_pid,
        person_ref,
        organization_ref,
        since,
        event_id,
    )
    .execute(db)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// End the contact's employment by `organization_ref`. `false` when there was none.
///
/// # Errors
///
/// When the statement fails.
pub async fn end<'e>(
    db: impl PgExecutor<'e>,
    contact_pid: Uuid,
    organization_ref: &str,
) -> Result<bool> {
    let done = sqlx::query!(
        "DELETE FROM contact_employments WHERE contact_pid = $1 AND organization_ref = $2",
        contact_pid,
        organization_ref,
    )
    .execute(db)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// The last hire or leave applied for a person by an organization (CRM-R93), as the
/// subject-access export shows it.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[schemars(rename = "EmploymentLastEvent")]
pub struct LastEvent {
    /// The employer, an `organization:` URN.
    pub organization_ref: String,
    /// `hired` or `left`.
    pub kind: String,
    /// When WPM recorded it.
    pub occurred_at: crate::time::Timestamp,
    /// The day it took effect.
    pub effective_on: crate::time::Date,
}

/// Hold the order of `person_ref`'s employment by `organization_ref` until the transaction ends,
/// so two events for it are judged one after the other (CRM-R93). A transaction-scoped advisory
/// lock: it works before the row exists and goes with the commit.
///
/// # Errors
///
/// When the statement fails.
pub async fn lock_order<'e>(
    db: impl PgExecutor<'e>,
    person_ref: &str,
    organization_ref: &str,
) -> Result<()> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended($1 || ' ' || $2, 92)) IS NULL AS locked",
        person_ref,
        organization_ref,
    )
    .fetch_one(db)
    .await?;
    Ok(())
}

/// The stamp of the last hire or leave applied for `person_ref` by `organization_ref`, if any.
///
/// # Errors
///
/// When the query fails.
pub async fn last_applied<'e>(
    db: impl PgExecutor<'e>,
    person_ref: &str,
    organization_ref: &str,
) -> Result<Option<crate::rules::wpm_events::Stamp>> {
    Ok(sqlx::query!(
        "SELECT occurred_at, effective_on FROM employment_last_events \
         WHERE person_ref = $1 AND organization_ref = $2",
        person_ref,
        organization_ref,
    )
    .fetch_optional(db)
    .await?
    .map(|row| crate::rules::wpm_events::Stamp {
        occurred_at: row.occurred_at,
        effective_on: row.effective_on,
    }))
}

/// Note that a hire (`hired`) or leave (`left`) stamped `stamp` was applied for `person_ref` by
/// `organization_ref`, replacing the one before.
///
/// # Errors
///
/// When the statement fails.
pub async fn note_applied<'e>(
    db: impl PgExecutor<'e>,
    person_ref: &str,
    organization_ref: &str,
    kind: &str,
    stamp: crate::rules::wpm_events::Stamp,
    event_id: &str,
) -> Result<()> {
    sqlx::query!(
        "INSERT INTO employment_last_events \
           (person_ref, organization_ref, kind, occurred_at, effective_on, event_id) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (person_ref, organization_ref) DO UPDATE SET kind = EXCLUDED.kind, \
           occurred_at = EXCLUDED.occurred_at, effective_on = EXCLUDED.effective_on, \
           event_id = EXCLUDED.event_id, applied_at = CURRENT_TIMESTAMP",
        person_ref,
        organization_ref,
        kind,
        stamp.occurred_at,
        stamp.effective_on,
        event_id,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The last hire or leave applied for `person_ref`, by organization.
///
/// # Errors
///
/// When the query fails.
pub async fn last_events_of<'e>(
    db: impl PgExecutor<'e>,
    person_refs: &[String],
) -> Result<Vec<LastEvent>> {
    Ok(sqlx::query_as!(
        LastEvent,
        "SELECT organization_ref, kind, occurred_at, effective_on FROM employment_last_events \
         WHERE person_ref = ANY($1) ORDER BY organization_ref",
        person_refs,
    )
    .fetch_all(db)
    .await?)
}

/// Delete what is kept of the order of `person_refs`' employments (erasure). The number deleted.
///
/// # Errors
///
/// When the statement fails.
pub async fn forget_last_events<'e>(
    db: impl PgExecutor<'e>,
    person_refs: &[String],
) -> Result<u64> {
    Ok(sqlx::query!(
        "DELETE FROM employment_last_events WHERE person_ref = ANY($1)",
        person_refs,
    )
    .execute(db)
    .await?
    .rows_affected())
}

/// The kind (`hired` or `left`) of the last hire or leave applied for `person_ref` by
/// `organization_ref`, if one is kept (CRM-R93).
///
/// # Errors
///
/// When the query fails.
pub async fn last_kind<'e>(
    db: impl PgExecutor<'e>,
    person_ref: &str,
    organization_ref: &str,
) -> Result<Option<String>> {
    Ok(sqlx::query_scalar!(
        "SELECT kind FROM employment_last_events \
         WHERE person_ref = $1 AND organization_ref = $2",
        person_ref,
        organization_ref,
    )
    .fetch_optional(db)
    .await?)
}

/// The distinct person references of the live contacts and of those merged into them, sorted (for
/// the employment check, CRM-R94).
///
/// # Errors
///
/// When the query fails.
pub async fn live_person_refs<'e>(db: impl PgExecutor<'e>) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar!(
        "WITH RECURSIVE up(person_ref, merged_into_pid, deleted_at) AS ( \
           SELECT person_ref, merged_into_pid, deleted_at FROM contacts \
           WHERE deleted_at IS NULL OR merged_into_pid IS NOT NULL \
           UNION \
           SELECT up.person_ref, c.merged_into_pid, c.deleted_at \
           FROM up JOIN contacts c ON c.pid = up.merged_into_pid \
         ) \
         SELECT DISTINCT person_ref AS \"person_ref!\" FROM up WHERE deleted_at IS NULL \
         ORDER BY person_ref"
    )
    .fetch_all(db)
    .await?)
}
