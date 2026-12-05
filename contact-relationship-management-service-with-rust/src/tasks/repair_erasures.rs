//! `task repair_erasures` (CRM-T377): an erasure made before CRM-T362 left the name and person
//! reference on a contact that had been merged into the erased one through another merge. This finds
//! them and, with `apply:yes`, scrubs them as an erasure does now.
//!
//! **Without `apply:yes` it changes nothing**; it lists what it would repair. A repair cannot be
//! undone. A deployer may have told a person their data was erased when it was not.

use axa::prelude::*;
use axa::task::{TaskInfo, Vars};

use crate::controllers::privacy::repair_missed_erasures;

/// The task wrapper.
pub struct RepairErasures;

#[async_trait]
impl Task for RepairErasures {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "repair_erasures".to_string(),
            detail: "List what erasures before CRM-T362 missed; with apply:yes, scrub it (cannot be undone)".to_string(),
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
        let missed = repair_missed_erasures(crate::db::pool(ctx), apply, None).await?;
        for one in &missed {
            println!(
                "erased contact {}: {} merged contact(s) {}",
                one.erased,
                one.contacts,
                if apply { "scrubbed" } else { "still named" },
            );
            if one.files_not_removed > 0 {
                println!(
                    "  {} attachment file(s) not removed from disk",
                    one.files_not_removed
                );
            }
        }
        tracing::info!(erased_contacts = missed.len(), apply, "repair_erasures");
        println!(
            "{} erased contact(s) {}",
            missed.len(),
            if apply {
                "repaired"
            } else {
                "need repair; run again with apply:yes"
            },
        );
        Ok(())
    }
}
