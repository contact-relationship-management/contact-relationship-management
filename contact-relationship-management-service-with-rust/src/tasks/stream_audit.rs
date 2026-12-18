//! `cargo run -- task stream_audit` — send the audit rows the SIEM has not yet accepted
//! (CRM-R104). Run it on a schedule; see [`crate::audit_stream`].

use axa::prelude::*;
use axa::task::{TaskInfo, Vars};

use crate::audit_stream::{HttpsSender, Target, run};

/// The task wrapper.
pub struct StreamAudit;

#[async_trait]
impl Task for StreamAudit {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "stream_audit".to_string(),
            detail: "Send new audit rows to CONTACT_RELATIONSHIP_MANAGEMENT_AUDIT_STREAM_URL as JSON lines".to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, _vars: &Vars) -> Result<()> {
        let target = Target::from_env().map_err(|e| Error::string(&e))?;
        let accepted = run(crate::db::pool(ctx), &HttpsSender, &target)
            .await
            .map_err(|e| Error::string(&e))?;
        tracing::info!(accepted, "audit rows accepted by the receiver");
        println!("{accepted} audit row(s) accepted");
        Ok(())
    }
}
