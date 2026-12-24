//! SQL rollups of the activities table for the insight views (CRM-T80).
//!
//! The views used to load every activity and fold them in memory, which cost
//! time and memory in step with the table, and decrypted every summary on the
//! way. Each needs only a per-subject digest (the latest touch, and whether a
//! dated follow-up is still open) or counts for a window, so the database
//! computes those and sends back one row per subject or per group.
//!
//! On `sqlx` (CRM-D24, CRM-T207).

use crate::arith::{OrOverflow, Tally};
use crate::auth::{self, MaybeAuthUser};
use crate::time::Timestamp;
use sqlx::PgPool;
use uuid::Uuid;

type Result<T> = axa::Result<T>;

/// What the activities on one subject add up to.
#[derive(Debug, Clone)]
pub(super) struct Touch {
    /// `contact`, `account`, `deal` or `lead`.
    pub subject_kind: String,
    /// The subject.
    pub subject_pid: Uuid,
    /// When its latest activity happened.
    pub last_at: Timestamp,
    /// How many of its activities are not done and carry a due date.
    pub open_next: i64,
}

/// The digest of every live activity, one row per subject that has any.
pub(super) async fn touches(pool: &PgPool) -> Result<Vec<Touch>> {
    Ok(sqlx::query_as!(
        Touch,
        "SELECT subject_kind, subject_pid, MAX(occurred_at) AS \"last_at!\", \
                COUNT(*) FILTER (WHERE NOT done AND due_on IS NOT NULL) AS \"open_next!\" \
         FROM activities \
         WHERE deleted_at IS NULL \
           AND subject_kind IN ('contact', 'account', 'deal', 'lead') \
         GROUP BY subject_kind, subject_pid"
    )
    .fetch_all(pool)
    .await?)
}

/// How many activities fall in one group of the engagement view.
#[derive(Debug, Clone)]
pub(super) struct EngagementCount {
    /// Who recorded them, if anyone.
    pub actor_ref: Option<String>,
    /// The month they happened in, `YYYY-MM`, in the zone asked for.
    pub month: String,
    /// `call`, `email`, ….
    pub kind: String,
    /// The recorded sentiment, if any.
    pub sentiment: Option<String>,
    /// How many.
    pub count: i64,
}

/// Live activities that happened between `since` and `until`, inclusive,
/// grouped by recorder, month, kind and sentiment. The month is the one in `zone`, an IANA name
/// bound as a value (CRM-R117).
pub(super) async fn engagement_counts(
    pool: &PgPool,
    since: Timestamp,
    until: Timestamp,
    zone: &str,
) -> Result<Vec<EngagementCount>> {
    Ok(sqlx::query_as!(
        EngagementCount,
        "SELECT actor_ref, to_char(occurred_at AT TIME ZONE $3, 'YYYY-MM') AS \"month!\", \
                kind, sentiment, COUNT(*) AS \"count!\" \
         FROM activities \
         WHERE deleted_at IS NULL AND occurred_at >= $1 AND occurred_at <= $2 \
         GROUP BY 1, 2, 3, 4",
        since,
        until,
        zone,
    )
    .fetch_all(pool)
    .await?)
}

/// How many consent events each `source` has recorded, ever, leaving out those of a contact the
/// caller may not read (CRM-T444).
pub(super) async fn consent_events_by_source(
    pool: &PgPool,
    caller: &MaybeAuthUser,
) -> Result<std::collections::BTreeMap<String, usize>> {
    let rows = sqlx::query!(
        "SELECT e.source, c.owner_ref AS \"owner_ref?\", c.status AS \"status?\", \
                COUNT(*) AS \"n!\" \
         FROM consent_events e LEFT JOIN contacts c ON c.pid = e.contact_pid \
         /* deleted_at set or not: the event is kept either way */ \
         GROUP BY 1, 2, 3"
    )
    .fetch_all(pool)
    .await?;
    let mut counts = std::collections::BTreeMap::new();
    for row in rows {
        if auth::may_read_contact(caller, row.owner_ref.as_deref(), row.status.as_deref()) {
            let slot: &mut usize = counts.entry(row.source).or_default();
            *slot = slot.tally(usize::try_from(row.n).ok().or_overflow("consent_events")?);
        }
    }
    Ok(counts)
}

/// How many withdrawals happened from `since` up to `until` (or without end), estate-wide, leaving
/// out those of a contact the caller may not read (CRM-T444).
pub(super) async fn withdrawals_between(
    pool: &PgPool,
    caller: &MaybeAuthUser,
    since: Timestamp,
    until: Option<Timestamp>,
) -> Result<usize> {
    let rows = sqlx::query!(
        "SELECT c.owner_ref AS \"owner_ref?\", c.status AS \"status?\", COUNT(*) AS \"n!\" \
         FROM consent_events e LEFT JOIN contacts c ON c.pid = e.contact_pid \
         /* deleted_at set or not: the withdrawal happened either way */ \
         WHERE e.action = 'withdrawn' AND e.occurred_at >= $1 \
           AND ($2::timestamptz IS NULL OR e.occurred_at <= $2) \
         GROUP BY 1, 2",
        since,
        until as _,
    )
    .fetch_all(pool)
    .await?;
    let mut total = 0usize;
    for row in rows {
        if auth::may_read_contact(caller, row.owner_ref.as_deref(), row.status.as_deref()) {
            total = total.tally(usize::try_from(row.n).ok().or_overflow("withdrawals")?);
        }
    }
    Ok(total)
}

/// Withdrawals since `since` by the account of the contact (live contacts that
/// have an account; a withdrawal for any other contact, or for one the caller may not read, is not
/// counted).
pub(super) async fn withdrawals_by_account(
    pool: &PgPool,
    caller: &MaybeAuthUser,
    since: Timestamp,
) -> Result<std::collections::BTreeMap<Uuid, usize>> {
    let rows = sqlx::query!(
        "SELECT c.account_pid AS \"account_pid!\", c.owner_ref, c.status, COUNT(*) AS \"n!\" \
         FROM consent_events e \
         JOIN contacts c ON c.pid = e.contact_pid \
          AND c.deleted_at IS NULL AND c.account_pid IS NOT NULL \
         WHERE e.action = 'withdrawn' AND e.occurred_at >= $1 \
         GROUP BY c.account_pid, c.owner_ref, c.status",
        since,
    )
    .fetch_all(pool)
    .await?;
    let mut counts = std::collections::BTreeMap::new();
    for row in rows {
        if auth::may_read_contact(caller, row.owner_ref.as_deref(), Some(&row.status)) {
            let slot: &mut usize = counts.entry(row.account_pid).or_default();
            *slot = slot.tally(usize::try_from(row.n).ok().or_overflow("withdrawals")?);
        }
    }
    Ok(counts)
}
