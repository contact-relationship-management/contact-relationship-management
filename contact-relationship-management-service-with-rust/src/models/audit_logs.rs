//! `audit_logs` model — record and query the audit trail.
//!
//! Every mutation **and every sensitive read** (consent-history and
//! unmasked-amount reads) writes one row. The `snapshot` JSON carries the action
//! detail (old/new state, override reasons, the `owner` where
//! relevant — which is what the owner-scoped query filters on).

use axa::prelude::*;
use sqlx::{PgConnection, PgPool};

use crate::rules::audit_chain;
use uuid::Uuid;

pub use super::_entities::audit_logs::{self, Model};

/// The `prev_hash` of the first row: it has no predecessor, so its chain begins from the empty hash
/// (the genesis of the chain, spec/arithmetic AUDIT-GENESIS-1). Every other row names its
/// predecessor's hash.
pub const GENESIS_PREV_HASH: &str = "";

impl Model {
    /// Record one audit entry in the caller's transaction. `actor` is the caller's `sub` when a
    /// verified token was presented, else `None`. It takes a connection, never the pool, so an
    /// audit row cannot commit apart from its mutation (family invariant 8). Chain writers are
    /// serialized by an advisory lock held until the transaction ends.
    ///
    /// # Errors
    ///
    /// When a statement fails.
    pub async fn record_on(
        conn: &mut PgConnection,
        entity: &str,
        entity_pid: Uuid,
        action: &str,
        actor: Option<&str>,
        snapshot: Option<serde_json::Value>,
    ) -> Result<Self, sqlx::Error> {
        // CRM-T343: every change writes its audit row here, so this is where the request's
        // idempotency key is marked, in the change's own transaction.
        crate::idempotency_store::mark_committed(conn).await?;
        crate::middleware::write_audit::note();
        Self::append(conn, entity, entity_pid, action, actor, snapshot).await
    }

    /// Add the row to the chain, without marking an idempotency key: a read changes nothing.
    async fn append(
        conn: &mut PgConnection,
        entity: &str,
        entity_pid: Uuid,
        action: &str,
        actor: Option<&str>,
        snapshot: Option<serde_json::Value>,
    ) -> Result<Self, sqlx::Error> {
        // `SELECT` straight from the function would be a `void` column, which the macro refuses.
        sqlx::query!("SELECT 1 AS locked FROM pg_advisory_xact_lock(7203197)")
            .fetch_one(&mut *conn)
            .await?;
        let prev_hash = sqlx::query_scalar!("SELECT hash FROM audit_logs ORDER BY id DESC LIMIT 1")
            .fetch_optional(&mut *conn)
            .await?
            .flatten()
            .unwrap_or_else(|| GENESIS_PREV_HASH.to_string());
        let entry = sqlx::query_as!(
            Self,
            "INSERT INTO audit_logs (entity, entity_pid, action, actor, snapshot, prev_hash) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             RETURNING created_at, updated_at, id, entity, entity_pid, action, actor, snapshot, \
             prev_hash, hash",
            entity,
            entity_pid,
            action,
            actor,
            snapshot,
            prev_hash,
        )
        .fetch_one(&mut *conn)
        .await?;
        // As in `record`: hash the row as stored, because jsonb normalises the snapshot.
        let chain_hash = chain_hash_of(&entry);
        sqlx::query!(
            "UPDATE audit_logs SET hash = $1 WHERE id = $2",
            chain_hash,
            entry.id,
        )
        .execute(&mut *conn)
        .await?;
        Ok(Self {
            hash: Some(chain_hash),
            ..entry
        })
    }

    /// Record a **read** of personal data (CRM-T40) in its own short transaction, so the chain
    /// lock is taken and released around just the audit row. A single-record read passes that
    /// record's pid; a list read passes [`Uuid::nil`] and a summary snapshot (count, never the
    /// rows).
    ///
    /// # Errors
    ///
    /// When the transaction or insert fails; callers should fail the read.
    pub async fn record_read_on(
        pool: &sqlx::PgPool,
        entity: &str,
        entity_pid: Uuid,
        action: &str,
        actor: Option<&str>,
        snapshot: Option<serde_json::Value>,
    ) -> Result<Self, sqlx::Error> {
        let mut txn = pool.begin().await?;
        let row = Self::append(&mut txn, entity, entity_pid, action, actor, snapshot).await?;
        txn.commit().await?;
        Ok(row)
    }

    /// Most-recent audit entries, capped at `limit`.
    ///
    /// # Errors
    ///
    /// When the query fails.
    pub async fn recent(pool: &PgPool, limit: i64) -> Result<Vec<Self>, sqlx::Error> {
        sqlx::query_as!(
            Self,
            "SELECT created_at, updated_at, id, entity, entity_pid, action, actor, snapshot, prev_hash, hash FROM audit_logs ORDER BY id DESC LIMIT $1",
            limit,
        )
        .fetch_all(pool)
        .await
    }

    /// Audit entries for one record, most-recent first.
    ///
    /// # Errors
    ///
    /// When the query fails.
    pub async fn for_entity(pool: &PgPool, entity_pid: Uuid) -> Result<Vec<Self>, sqlx::Error> {
        sqlx::query_as!(
            Self,
            "SELECT created_at, updated_at, id, entity, entity_pid, action, actor, snapshot, prev_hash, hash FROM audit_logs WHERE entity_pid = $1 ORDER BY id DESC",
            entity_pid,
        )
        .fetch_all(pool)
        .await
    }

    /// The owner-scoped query: entries since `since` whose snapshot names this `owner`,
    /// most-recent first, capped at `limit`. The owner is filtered before the cap (CRM-T371),
    /// so other owners' entries cannot crowd these out.
    ///
    /// # Errors
    ///
    /// When the query fails.
    pub async fn for_owner_since(
        pool: &PgPool,
        owner: &str,
        since: crate::time::Timestamp,
        limit: i64,
    ) -> Result<Vec<Self>, sqlx::Error> {
        sqlx::query_as!(
            Self,
            "SELECT created_at, updated_at, id, entity, entity_pid, action, actor, snapshot, prev_hash, hash FROM audit_logs WHERE created_at >= $1 AND snapshot->>'owner' = $2 ORDER BY id DESC LIMIT $3",
            since,
            owner,
            limit,
        )
        .fetch_all(pool)
        .await
    }
}

/// The chain hash of a stored row.
#[must_use]
pub fn chain_hash_of(row: &Model) -> String {
    let snapshot = row.snapshot.as_ref().map(serde_json::Value::to_string);
    audit_chain::hash(&audit_chain::Link {
        id: row.id,
        prev_hash: row.prev_hash.as_deref().unwrap_or(GENESIS_PREV_HASH),
        entity: &row.entity,
        entity_pid: &row.entity_pid.to_string(),
        action: &row.action,
        actor: row.actor.as_deref(),
        snapshot: snapshot.as_deref(),
        created_micros: row.created_at.as_microsecond(),
    })
}

/// Batch size for streaming audit-chain verification (keeps memory bounded on large tables).
const VERIFY_BATCH: i64 = 5_000;

#[derive(sqlx::FromRow)]
struct VerifyRow {
    created_at: crate::models::DateTimeWithTimeZone,
    id: i64,
    entity: String,
    entity_pid: Uuid,
    action: String,
    actor: Option<String>,
    snapshot: Option<serde_json::Value>,
    prev_hash: Option<String>,
    hash: Option<String>,
}

/// Verify the whole stored chain, oldest first, in bounded-memory batches.
///
/// # Errors
///
/// When the query fails or the row count overflows.
pub async fn verify_chain(pool: &PgPool) -> Result<audit_chain::Verdict, sqlx::Error> {
    let mut verifier = audit_chain::ChainVerifier::new();
    let mut after_id: i64 = 0;
    loop {
        let rows: Vec<VerifyRow> = sqlx::query_as(
            "SELECT created_at, id, entity, entity_pid, action, actor, snapshot, \
             prev_hash, hash FROM audit_logs WHERE id > $1 ORDER BY id LIMIT $2",
        )
        .bind(after_id)
        .bind(VERIFY_BATCH)
        .fetch_all(pool)
        .await?;
        if rows.is_empty() {
            break;
        }
        for row in &rows {
            after_id = row.id;
            let pid = row.entity_pid.to_string();
            let prev = row.prev_hash.as_deref().unwrap_or(GENESIS_PREV_HASH);
            let snapshot = row.snapshot.as_ref().map(serde_json::Value::to_string);
            let keep_going = verifier
                .feed(&audit_chain::Stored {
                    link: audit_chain::Link {
                        id: row.id,
                        prev_hash: prev,
                        entity: &row.entity,
                        entity_pid: &pid,
                        action: &row.action,
                        actor: row.actor.as_deref(),
                        snapshot: snapshot.as_deref(),
                        created_micros: row.created_at.as_microsecond(),
                    },
                    hash: row.hash.as_deref(),
                })
                .ok_or_else(|| {
                    sqlx::Error::Protocol("the audit chain could not be counted".into())
                })?;
            if !keep_going {
                return Ok(verifier.finish());
            }
        }
    }
    Ok(verifier.finish())
}
