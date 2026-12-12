//! `task orphan_files` (CRM-T325): list the files in the attachment directory that no attachment row
//! names and no removal has queued, older than an hour; with `apply:yes`, remove them.
//!
//! **Without `apply:yes` it changes nothing.** A removal cannot be undone. It refuses to remove
//! anything when not one stored file is named by a row, which is what a directory paired with
//! another deployment's database looks like; such a directory is cleared by hand, if at all.

use std::time::Duration;

use axa::prelude::*;
use axa::task::{TaskInfo, Vars};

use crate::arith::Tally as _;

/// Younger files may belong to an upload under way.
const MIN_AGE: Duration = Duration::from_hours(1);

/// The task wrapper.
pub struct OrphanFiles;

#[async_trait]
impl Task for OrphanFiles {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "orphan_files".to_string(),
            detail: "List attachment files nothing names; with apply:yes, remove them (cannot be undone)"
                .to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, vars: &Vars) -> Result<()> {
        let apply = match vars.cli.get("apply").map(String::as_str) {
            None => false,
            Some("yes") => true,
            Some(other) => {
                return Err(Error::string(&format!(
                    "apply takes only `yes`, not `{other}`"
                )));
            }
        };
        let Some(dir) = crate::settings::current().attachment_dir.clone() else {
            println!("no attachment directory is configured; nothing to look at");
            return Ok(());
        };
        let dir = std::path::Path::new(&dir);
        let pool = crate::db::pool(ctx);
        let orphans = crate::attachments::find_orphans(pool, dir, MIN_AGE)
            .await
            .map_err(|e| Error::string(&format!("the directory could not be read: {e}")))?;
        for key in &orphans.stored {
            println!("stored file {key}: no attachment names it");
        }
        for key in &orphans.incoming {
            println!("incoming file {key}: left by an upload that did not finish");
        }
        let found = orphans.stored.len().tally(orphans.incoming.len());
        tracing::info!(found, named = orphans.named, apply, "orphan_files");
        if !apply || found == 0 {
            println!(
                "{found} file(s) nothing names{}",
                if found == 0 {
                    ""
                } else {
                    "; run again with apply:yes to remove them"
                }
            );
            return Ok(());
        }
        if orphans.named == 0 && !orphans.stored.is_empty() {
            return Err(Error::string(
                "no stored file is named by an attachment: this directory may belong to another \
                 database; nothing was removed",
            ));
        }
        let left = crate::attachments::remove_orphans(pool, dir, &orphans).await?;
        println!("{found} file(s) nothing named: {left} of them still on disk");
        Ok(())
    }
}
