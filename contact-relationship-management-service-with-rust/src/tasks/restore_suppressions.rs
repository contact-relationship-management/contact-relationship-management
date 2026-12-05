//! `task restore_suppressions` (CRM-T378): a merge made before CRM-T363 left a mailbox suppression
//! (a hard bounce or a complaint) on the merged contact only, so mail to the surviving contact was
//! no longer stopped. This copies each suppression to every contact it was merged into, through any
//! number of merges, as a merge now does.
//!
//! It is a task and not a migration because no migration inserts a row (CRM-R100). **Run it once,
//! after upgrading**: a suppression a person has since lifted from a survivor comes back if it is
//! run again while the merged contact still holds one.

use axa::prelude::*;
use axa::task::{TaskInfo, Vars};
use sqlx::PgPool;

/// Copy the suppressions; returns how many contacts gained one. A contact that already has one keeps
/// it. An erased contact gets none: erasure deletes them.
///
/// # Errors
///
/// A database error.
pub async fn restore(pool: &PgPool) -> std::result::Result<u64, sqlx::Error> {
    Ok(sqlx::query!(
        "WITH RECURSIVE up (origin, pid, reason, created_at) AS ( \
             SELECT contact_pid, contact_pid, reason, created_at FROM email_suppressions \
             UNION \
             SELECT up.origin, c.merged_into_pid, up.reason, up.created_at \
             FROM up JOIN contacts c ON c.pid = up.pid \
             WHERE c.merged_into_pid IS NOT NULL /* deleted_at set or not: merged duplicates */ \
         ) \
         INSERT INTO email_suppressions (contact_pid, reason, created_at) \
         SELECT DISTINCT ON (up.pid) up.pid, up.reason, up.created_at \
         FROM up JOIN contacts c ON c.pid = up.pid \
         WHERE up.pid <> up.origin AND c.person_ref <> 'person:00000000-0000-0000-0000-000000000000' \
         /* deleted_at set or not: a contact in the middle of a chain is deleted */ \
         ORDER BY up.pid, (up.reason = 'complaint') DESC, up.created_at \
         ON CONFLICT (contact_pid) DO NOTHING"
    )
    .execute(pool)
    .await?
    .rows_affected())
}

/// The task wrapper.
pub struct RestoreSuppressions;

#[async_trait]
impl Task for RestoreSuppressions {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "restore_suppressions".to_string(),
            detail: "Run once after upgrading: copy mailbox suppressions lost by earlier merges to the surviving contacts".to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, _vars: &Vars) -> Result<()> {
        let restored = restore(crate::db::pool(ctx))
            .await
            .map_err(|e| Error::string(&e.to_string()))?;
        tracing::info!(restored, "restored mailbox suppressions");
        println!("{restored} contact(s) suppressed again");
        Ok(())
    }
}
