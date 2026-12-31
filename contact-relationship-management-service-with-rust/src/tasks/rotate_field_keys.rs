//! `cargo run -- task rotate_field_keys` — re-seal every encrypted column under
//! the active key (CRM-T41). Run it after adding a new first key to
//! `CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS`, and before retiring an old one; it also seals any legacy
//! plaintext. It is idempotent: values already under the active key are left
//! alone, and it reports the counts.

use axa::prelude::*;
use axa::task::{TaskInfo, Vars};
use sqlx::{AssertSqlSafe, PgPool};

use crate::arith::Tally;
use crate::crypto;

/// The non-null encrypted columns: `(table, column)`.
pub const ENCRYPTED_COLUMNS: [(&str, &str); 3] = [
    ("contacts", "preferred_channel"),
    ("activities", "summary"),
    ("webhook_subscriptions", "secret"),
];

/// Nullable encrypted columns: `(table, column)`.
pub const NULLABLE_ENCRYPTED_COLUMNS: [(&str, &str); 1] =
    [("webhook_subscriptions", "previous_secret")];

/// Re-seal every encrypted column; returns the rows changed per column.
///
/// The sealed columns are named from [`ENCRYPTED_COLUMNS`] and [`NULLABLE_ENCRYPTED_COLUMNS`] at
/// run time, so their statements are not checked by the `sqlx` macros (CRM-D24); they read the
/// stored text as it is, every row, deleted or not, rather than through `EncryptedText`. Every
/// update compares against the previously read stored value (`AND {column} = $3`) so a concurrent
/// write (which is already sealed under the active key) is never overwritten with stale plaintext.
///
/// # Errors
///
/// When no keyring is configured, a stored value cannot be opened (for
/// example its key was already retired), or a statement fails. Nothing is
/// written for a column after the first failure in it.
pub async fn rotate(pool: &PgPool) -> std::result::Result<Vec<(String, u64)>, String> {
    let ring = crypto::current()
        .ok_or("no field keys are configured (CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS)")?;
    let mut report = Vec::new();
    for (table, column) in ENCRYPTED_COLUMNS {
        // Both names come from the constant above, never from a caller.
        let select = format!("SELECT id, {column} AS value FROM {table} ORDER BY id");
        let rows: Vec<(i32, String)> = sqlx::query_as(AssertSqlSafe(select))
            .fetch_all(pool)
            .await
            .map_err(|e| e.to_string())?;
        let mut updates = Vec::new();
        for (id, stored) in &rows {
            if ring.needs_rotation(stored) {
                let plain = ring
                    .open(stored)
                    .map_err(|e| format!("{table}.{column} row {id}: {e}"))?;
                updates.push((
                    *id,
                    stored.as_str(),
                    ring.seal(&plain)
                        .map_err(|e| format!("{table}.{column} row {id}: {e}"))?,
                ));
            }
        }
        let update = format!("UPDATE {table} SET {column} = $1 WHERE id = $2 AND {column} = $3");
        let mut changed = 0_u64;
        for (id, prior, sealed) in &updates {
            let n = sqlx::query(AssertSqlSafe(update.as_str()))
                .bind(sealed)
                .bind(id)
                .bind(prior)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?
                .rows_affected();
            changed = changed.tally(n);
        }
        report.push((format!("{table}.{column}"), changed));
    }
    for (table, column) in NULLABLE_ENCRYPTED_COLUMNS {
        let select = format!(
            "SELECT id, {column} AS value FROM {table} WHERE {column} IS NOT NULL ORDER BY id"
        );
        let rows: Vec<(i32, String)> = sqlx::query_as(AssertSqlSafe(select))
            .fetch_all(pool)
            .await
            .map_err(|e| e.to_string())?;
        let mut updates = Vec::new();
        for (id, stored) in &rows {
            if ring.needs_rotation(stored) {
                let plain = ring
                    .open(stored)
                    .map_err(|e| format!("{table}.{column} row {id}: {e}"))?;
                updates.push((
                    *id,
                    stored.as_str(),
                    ring.seal(&plain)
                        .map_err(|e| format!("{table}.{column} row {id}: {e}"))?,
                ));
            }
        }
        let update = format!("UPDATE {table} SET {column} = $1 WHERE id = $2 AND {column} = $3");
        let mut changed = 0_u64;
        for (id, prior, sealed) in &updates {
            let n = sqlx::query(AssertSqlSafe(update.as_str()))
                .bind(sealed)
                .bind(id)
                .bind(prior)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?
                .rows_affected();
            changed = changed.tally(n);
        }
        report.push((format!("{table}.{column}"), changed));
    }
    report.push((
        "custom_field_values.value (sensitive fields)".to_string(),
        rotate_custom(pool, &ring).await?,
    ));
    report.push((
        "idempotency_keys.body".to_string(),
        rotate_idempotent_answers(pool, &ring).await?,
    ));
    report.push((
        "ticket_theme_assignments.action".to_string(),
        rotate_ticket_theme_actions(pool, &ring).await?,
    ));
    if let Some(files) = rotate_stored_files(pool, &ring).await? {
        report.push(("attachments (files)".to_string(), files));
    }
    Ok(report)
}

/// Re-seal the attachment files; `None` when no directory is set and none are stored.
async fn rotate_stored_files(
    pool: &PgPool,
    ring: &crypto::Keyring,
) -> std::result::Result<Option<u64>, String> {
    if let Some(dir) = crate::settings::current().attachment_dir.as_deref() {
        return rotate_attachments(pool, std::path::Path::new(dir), ring)
            .await
            .map(Some);
    }
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM attachments")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    if stored > 0 {
        return Err(format!(
            "every column was re-sealed, but {stored} attachment file(s) were not: \
             CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_DIR is not set; keep the old key"
        ));
    }
    Ok(None)
}

/// Re-seal `ticket_theme_assignments.action` free text under the active key (CRM-T279, CRM-T319).
async fn rotate_ticket_theme_actions(
    pool: &PgPool,
    ring: &crypto::Keyring,
) -> std::result::Result<u64, String> {
    let rows: Vec<(uuid::Uuid, String)> = sqlx::query_as(
        "SELECT ticket_pid, action FROM ticket_theme_assignments \
         WHERE action IS NOT NULL ORDER BY ticket_pid",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut changed = 0_u64;
    for (ticket_pid, stored) in &rows {
        if ring.needs_rotation(stored) {
            let plain = ring
                .open(stored)
                .map_err(|e| format!("ticket_theme_assignments.action {ticket_pid}: {e}"))?;
            let sealed = ring
                .seal(&plain)
                .map_err(|e| format!("ticket_theme_assignments.action {ticket_pid}: {e}"))?;
            let n = sqlx::query(
                "UPDATE ticket_theme_assignments SET action = $1 \
                 WHERE ticket_pid = $2 AND action = $3",
            )
            .bind(sealed)
            .bind(ticket_pid)
            .bind(stored)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?
            .rows_affected();
            changed = changed.tally(n);
        }
    }
    Ok(changed)
}

/// Re-seal every stored attachment file on disk under the active key (CRM-T279, CRM-R102). A file
/// that cannot be re-sealed does not stop the rest; they are named together at the end.
///
/// Each file is rewritten while its row is locked, so a deletion or an erasure waits and then
/// removes the new file, and a file whose row is already gone is never written back.
async fn rotate_attachments(
    pool: &PgPool,
    dir: &std::path::Path,
    ring: &crypto::Keyring,
) -> std::result::Result<u64, String> {
    let keys: Vec<uuid::Uuid> = sqlx::query_scalar("SELECT pid FROM attachments ORDER BY id")
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
    let mut changed = 0_u64;
    let mut failed = Vec::new();
    for key in keys {
        let mut txn = pool.begin().await.map_err(|e| e.to_string())?;
        let held: Option<uuid::Uuid> =
            sqlx::query_scalar("SELECT pid FROM attachments WHERE pid = $1 FOR UPDATE")
                .bind(key)
                .fetch_optional(&mut *txn)
                .await
                .map_err(|e| e.to_string())?;
        if held.is_some() {
            match crate::attachments::rotate_file(dir, key, ring).await {
                Ok(true) => changed = changed.tally(1),
                Ok(false) => {}
                Err(why) => failed.push(why),
            }
        }
        txn.commit().await.map_err(|e| e.to_string())?;
    }
    if failed.is_empty() {
        Ok(changed)
    } else {
        Err(format!(
            "every column was re-sealed, but {} attachment file(s) were not; keep the old key: {}",
            failed.len(),
            failed.join("; ")
        ))
    }
}

/// Re-seal the answers kept for `Idempotency-Key` retries (CRM-T427). An answer past its 24 hours is
/// never replayed again and only waits for the purge, so one sealed under a key that is gone does not
/// stop a rotation for longer than that.
async fn rotate_idempotent_answers(
    pool: &PgPool,
    ring: &crypto::Keyring,
) -> std::result::Result<u64, String> {
    let rows = sqlx::query!(
        "SELECT scope, key, body AS \"body!\" FROM idempotency_keys \
         WHERE body IS NOT NULL AND created_at >= now() - interval '24 hours' ORDER BY created_at"
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut changed = 0_u64;
    for row in rows.iter().filter(|row| ring.needs_rotation(&row.body)) {
        let plain = ring
            .open(&row.body)
            .map_err(|e| format!("idempotency_keys.body: {e}"))?;
        let sealed = ring
            .seal(&plain)
            .map_err(|e| format!("idempotency_keys.body: {e}"))?;
        let n = sqlx::query!(
            "UPDATE idempotency_keys SET body = $3 WHERE scope = $1 AND key = $2 AND body = $4",
            row.scope,
            row.key,
            sealed,
            row.body,
        )
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?
        .rows_affected();
        changed = changed.tally(n);
    }
    Ok(changed)
}

/// Re-seal the values of `sensitive` custom fields (CRM-R41). The other fields' values are kept
/// as plain text, so they are left alone.
async fn rotate_custom(pool: &PgPool, ring: &crypto::Keyring) -> std::result::Result<u64, String> {
    let rows = sqlx::query!(
        "SELECT v.id, v.value FROM custom_field_values v JOIN custom_field_defs d \
         ON d.pid = v.field_pid WHERE d.sensitivity = 'sensitive' ORDER BY v.id"
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut updates = Vec::new();
    for row in &rows {
        if ring.needs_rotation(&row.value) {
            let plain = ring
                .open(&row.value)
                .map_err(|e| format!("custom_field_values row {}: {e}", row.id))?;
            updates.push((
                row.id,
                row.value.as_str(),
                ring.seal(&plain)
                    .map_err(|e| format!("custom_field_values row {}: {e}", row.id))?,
            ));
        }
    }
    let mut changed = 0_u64;
    for (id, prior, sealed) in &updates {
        let n =
            sqlx::query("UPDATE custom_field_values SET value = $1 WHERE id = $2 AND value = $3")
                .bind(sealed)
                .bind(id)
                .bind(prior)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?
                .rows_affected();
        changed = changed.tally(n);
    }
    Ok(changed)
}

/// The task wrapper.
pub struct RotateFieldKeys;

#[async_trait]
impl Task for RotateFieldKeys {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "rotate_field_keys".to_string(),
            detail: "Re-seal encrypted columns under the active CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS key".to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, _vars: &Vars) -> Result<()> {
        let report = rotate(crate::db::pool(ctx))
            .await
            .map_err(|e| Error::string(&e))?;
        for (column, count) in report {
            tracing::info!(%column, count, "re-sealed");
            println!("{column}: {count} row(s) re-sealed");
        }
        Ok(())
    }
}
