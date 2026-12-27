//! Explicit, at-least-once publication of the outbox (CRM-T466).
use crate::audit_stream::{HttpsSender, Target};
use crate::models::event_outbox::Model;
use crate::webhooks::{Outcome, Sender};
use axa::prelude::*;
use axa::task::{TaskInfo, Vars};

/// Publish one bounded batch. Receivers deduplicate by event ID.
///
/// # Errors
///
/// A database failure or an unacknowledged batch leaves the events pending.
pub async fn publish(pool: &sqlx::PgPool, sender: &dyn Sender, target: &Target) -> Result<u64> {
    let mut txn = pool.begin().await?;
    let rows = Model::unpublished(&mut txn, 500).await?;
    if rows.is_empty() {
        txn.commit().await?;
        return Ok(0);
    }
    let mut ids = Vec::with_capacity(rows.len());
    let mut body = String::new();
    for event in rows {
        ids.push(event.id);
        body.push_str(&crate::rules::webhooks::body(
            event.event_id,
            &event.entity,
            &event.kind,
            event.entity_pid,
            event.occurred_at,
        ));
        body.push('\n');
    }
    if !matches!(
        target.post_lines(sender, body).await,
        Outcome::Status(200..=299)
    ) {
        return Err(Error::string(
            "event receiver did not acknowledge the batch",
        ));
    }
    let accepted = Model::mark_published(&mut txn, &ids).await?;
    txn.commit().await?;
    Ok(accepted)
}

/// The operator command.
pub struct PublishEvents;

#[async_trait]
impl Task for PublishEvents {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "publish_events".to_string(),
            detail: "Report backlog and send up to 500 events to CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_STREAM_URL".to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, _vars: &Vars) -> Result<()> {
        let pool = crate::db::pool(ctx);
        let backlog = sqlx::query!(
            "SELECT count(*) AS \"pending!\", COALESCE(extract(epoch FROM now() - min(created_at)), 0)::bigint AS \"age!\" FROM event_outbox WHERE published_at IS NULL"
        ).fetch_one(pool).await?;
        println!(
            "{} unpublished events, oldest {} seconds",
            backlog.pending, backlog.age
        );
        let target = Target::from_settings(
            "CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_STREAM_URL",
            "CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_STREAM_TOKEN",
        )
        .map_err(|e| Error::string(&e))?;
        let accepted = publish(pool, &HttpsSender, &target).await?;
        println!("{accepted} events accepted");
        Ok(())
    }
}
