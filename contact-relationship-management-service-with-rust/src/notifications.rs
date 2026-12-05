//! Task reminders and SLA breaches turned into inbox rows (CRM-R32).
//!
//! The sweep finds what is due, asks the access policy whether the recipient may read the
//! record, and writes one row per recipient, kind and cause. A database uniqueness rule makes
//! each fire once, so a second sweep, a second replica or a retry makes nothing more. A
//! notification holds no record text.
//!
//! The sweep runs on `sqlx` (CRM-D24, CRM-T206), and so, since CRM-T216, does [`subject_attrs`].

use crate::arith::Tally;
use std::collections::BTreeMap;

use serde::Serialize;
use sqlx::{PgConnection, PgExecutor, PgPool};
use uuid::Uuid;

use crate::models::rows;

/// The most candidates handled per kind in one sweep; the rest wait for the next.
const BATCH: i64 = 500;

/// What one sweep did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[schemars(rename = "NotificationSweep")]
pub struct Outcome {
    /// Notifications made for the recipient's inbox.
    pub created: u64,
    /// Due, but the recipient may not read the record (or it is gone), so none was shown.
    pub suppressed: u64,
}

/// The attributes the policy matches on for the record a notification is about, or `None` when
/// the record is gone. Only contacts, deals and tickets carry record-level attributes; the others are
/// decided on the entity alone.
///
/// # Errors
///
/// A database error.
pub async fn subject_attrs<'e>(
    db: impl PgExecutor<'e>,
    kind: &str,
    pid: Uuid,
) -> Result<Option<BTreeMap<String, Vec<String>>>, sqlx::Error> {
    // One checked statement per kind, in place of a table name written into the SQL.
    let live = |found: bool| found.then(BTreeMap::new);
    Ok(match kind {
        "contact" => rows::contact(db, pid)
            .await?
            .map(|c| crate::auth::contact_resource_attrs(&c)),
        "deal" => rows::deal(db, pid)
            .await?
            .map(|d| crate::auth::deal_resource_attrs(&d)),
        "account" => live(
            sqlx::query_scalar!(
                "SELECT EXISTS (SELECT 1 FROM accounts WHERE pid = $1 AND deleted_at IS NULL) \
                 AS \"found!\"",
                pid,
            )
            .fetch_one(db)
            .await?,
        ),
        "lead" => rows::lead(db, pid)
            .await?
            .map(|l| crate::auth::lead_resource_attrs(&l)),
        "ticket" => rows::ticket(db, pid)
            .await?
            .map(|t| crate::auth::ticket_resource_attrs(&t)),
        _ => None,
    })
}

/// One thing that is due and would notify `recipient`.
struct Due {
    kind: &'static str,
    recipient: String,
    subject_kind: String,
    subject_pid: Uuid,
    source_pid: Uuid,
    source_key: String,
}

async fn due_reminders(conn: &mut PgConnection) -> Result<Vec<Due>, sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT a.pid, a.subject_kind, a.subject_pid, a.assignee_ref AS \"assignee_ref!\", \
                (extract(epoch FROM a.remind_at) * 1000000)::bigint AS \"micros!\" \
         FROM activities a \
         WHERE a.kind = 'task' AND a.done = FALSE AND a.deleted_at IS NULL \
           AND a.assignee_ref IS NOT NULL AND a.remind_at <= now() \
           AND NOT EXISTS (SELECT 1 FROM notifications n \
                WHERE n.kind = 'task_reminder' AND n.source_pid = a.pid \
                  AND n.recipient_ref = a.assignee_ref \
                  AND n.source_key = (extract(epoch FROM a.remind_at) * 1000000)::bigint::text) \
         ORDER BY a.remind_at LIMIT $1",
        BATCH
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Due {
            kind: "task_reminder",
            recipient: row.assignee_ref,
            subject_kind: row.subject_kind,
            subject_pid: row.subject_pid,
            source_pid: row.pid,
            source_key: row.micros.to_string(),
        })
        .collect())
}

/// A breached ticket and its assignee.
struct Breached {
    pid: Uuid,
    assignee_ref: String,
}

async fn due_breaches(conn: &mut PgConnection) -> Result<Vec<Due>, sqlx::Error> {
    // One statement per flag, because a column name cannot be bound.
    let first_response = sqlx::query_as!(
        Breached,
        "SELECT t.pid, t.assignee_ref AS \"assignee_ref!\" FROM tickets t \
         WHERE t.first_response_breached = TRUE AND t.deleted_at IS NULL \
           AND t.status IN ('open', 'pending', 'resolved') \
           AND t.assignee_ref IS NOT NULL \
           AND NOT EXISTS (SELECT 1 FROM notifications n \
                WHERE n.kind = 'sla_breach' AND n.source_pid = t.pid \
                  AND n.recipient_ref = t.assignee_ref AND n.source_key = 'first_response') \
         ORDER BY t.id LIMIT $1",
        BATCH
    )
    .fetch_all(&mut *conn)
    .await?;
    let resolution = sqlx::query_as!(
        Breached,
        "SELECT t.pid, t.assignee_ref AS \"assignee_ref!\" FROM tickets t \
         WHERE t.resolution_breached = TRUE AND t.deleted_at IS NULL \
           AND t.status IN ('open', 'pending', 'resolved') \
           AND t.assignee_ref IS NOT NULL \
           AND NOT EXISTS (SELECT 1 FROM notifications n \
                WHERE n.kind = 'sla_breach' AND n.source_pid = t.pid \
                  AND n.recipient_ref = t.assignee_ref AND n.source_key = 'resolution') \
         ORDER BY t.id LIMIT $1",
        BATCH
    )
    .fetch_all(&mut *conn)
    .await?;
    let tagged = |rows: Vec<Breached>, key: &str| {
        rows.into_iter()
            .map(|row| Due {
                kind: "sla_breach",
                recipient: row.assignee_ref,
                subject_kind: "ticket".to_string(),
                subject_pid: row.pid,
                source_pid: row.pid,
                source_key: key.to_string(),
            })
            .collect::<Vec<_>>()
    };
    let mut out = tagged(first_response, "first_response");
    out.extend(tagged(resolution, "resolution"));
    Ok(out)
}

/// Make the notifications that are due. Idempotent: what already has a row is not found again,
/// and a concurrent sweep that races to the same row loses on the uniqueness rule.
///
/// It holds one connection throughout, and reads each record's attributes on it, so it never
/// waits for a second connection from the pool.
///
/// # Errors
///
/// A database error.
pub async fn sweep(pool: &PgPool) -> axa::Result<Outcome> {
    type AttrsMap = BTreeMap<String, Vec<String>>;
    let mut conn = pool.acquire().await?;
    let mut due = due_reminders(&mut conn).await?;
    due.extend(due_breaches(&mut conn).await?);
    let mut attrs_cache: std::collections::HashMap<(String, Uuid), Option<AttrsMap>> =
        std::collections::HashMap::new();
    let mut outcome = Outcome::default();
    for item in due {
        let key = (item.subject_kind.clone(), item.subject_pid);
        let attrs = if let Some(cached) = attrs_cache.get(&key) {
            cached
        } else {
            let loaded = subject_attrs(&mut *conn, &item.subject_kind, item.subject_pid).await?;
            attrs_cache.entry(key).or_insert(loaded)
        };
        let readable = attrs.as_ref().is_some_and(|attrs| {
            crate::auth::may_read(&crate::auth::claims_for_worker(&item.recipient), attrs)
        });
        let inserted = sqlx::query!(
            "INSERT INTO notifications \
             (pid, recipient_ref, kind, subject_kind, subject_pid, source_pid, source_key, \
              suppressed) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT DO NOTHING",
            Uuid::new_v4(),
            item.recipient,
            item.kind,
            item.subject_kind,
            item.subject_pid,
            item.source_pid,
            item.source_key,
            !readable,
        )
        .execute(&mut *conn)
        .await?
        .rows_affected();
        if inserted == 1 {
            if readable {
                outcome.created = outcome.created.tally(1);
            } else {
                outcome.suppressed = outcome.suppressed.tally(1);
            }
        }
    }
    Ok(outcome)
}
