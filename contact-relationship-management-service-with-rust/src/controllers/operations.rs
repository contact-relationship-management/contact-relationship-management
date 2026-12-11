//! Operational facts for an assurance review (CRM-R106, CRM-T283). Admin only: the routes are
//! under `/api/operations`, an [`crate::auth::policy::ADMIN_ONLY_PREFIXES`] entry.

use crate::rules::absent::OrEmpty;
use axa::prelude::*;
use serde::Serialize;

/// One configured outside service.
#[derive(Debug, Serialize)]
struct Outside {
    /// The setting that names it.
    setting: &'static str,
    host: String,
    /// Whether the declared list allows it; always true when there is no list.
    allowed: bool,
}

/// The answer of `GET /api/operations/residency`.
#[derive(Debug, Serialize)]
struct Residency {
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_DATA_REGION`, if set.
    region: Option<String>,
    /// Whether outside calls are limited to a declared list.
    limited: bool,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_OUTBOUND_HOSTS`, as read.
    declared_hosts: Vec<String>,
    /// Each outside service this process is configured to call.
    configured: Vec<Outside>,
    /// What the list does not cover.
    not_covered: &'static str,
}

/// `GET /api/operations/residency`: the declared region and outside hosts, and each configured
/// outside service with whether the list allows it.
#[debug_handler]
async fn residency() -> Result<Response> {
    let declared = crate::residency::declared().map_err(|e| Error::string(&e))?;
    let mail = crate::mail::current();
    let configured = crate::residency::configured(&mail)
        .into_iter()
        .map(|(setting, host)| Outside {
            allowed: crate::residency::permits(&host),
            setting,
            host,
        })
        .collect();
    format::json(Residency {
        region: crate::residency::region(),
        limited: declared.is_some(),
        declared_hosts: declared.or_empty(),
        configured,
        not_covered: "the database, Redis and the file store (the deployment's own \
                      infrastructure), and webhook addresses, which are checked when \
                      registered and at each send; where any of them is hosted is the \
                      supplier's",
    })
}

/// One job waiting for a person.
#[derive(Debug, Serialize)]
struct WaitingJob {
    id: uuid::Uuid,
    /// The worker it is for, such as `CampaignSendWorker`.
    name: String,
    /// Runs so far.
    attempts: i32,
    /// Why it waits, as the queue recorded it, cut to 500 characters.
    reason: Option<String>,
    /// When it was queued (RFC 3339, UTC).
    queued_at: String,
    /// When it was set aside (RFC 3339, UTC).
    waiting_since: String,
}

/// The answer of `GET /api/operations/jobs/waiting`.
#[derive(Debug, Serialize)]
struct WaitingJobs {
    /// Whether the queue's table was there to read. `false` when this database has never had a
    /// queue (`WORKER_MODE` was never `BackgroundQueue`), and then `jobs` says nothing.
    read: bool,
    /// Oldest first, at most [`WAITING_LIMIT`].
    jobs: Vec<WaitingJob>,
    /// More wait than are listed.
    truncated: bool,
    note: &'static str,
}

/// The most waiting jobs one answer lists.
const WAITING_LIMIT: usize = 200;
/// One more than [`WAITING_LIMIT`], read to learn whether more wait than are listed.
const WAITING_READ: i64 = 201;

/// `GET /api/operations/jobs/waiting`: the jobs the queue stopped after losing their worker and
/// keeps for a person (`needs_review`), oldest first (CRM-T384). A read only: nothing here
/// releases or cancels one. A job's arguments are not shown.
#[debug_handler]
async fn waiting_jobs(State(ctx): State<AppContext>) -> Result<Response> {
    let pool = crate::db::pool(&ctx);
    // The queue makes its own table the first time a process connects one, so a database that
    // never had a queue has none: that is "not read", not "nothing waits".
    let exists: bool = sqlx::query_scalar("SELECT to_regclass('public.axa_queue') IS NOT NULL")
        .fetch_one(pool)
        .await?;
    let mut jobs = Vec::new();
    if exists {
        let rows: Vec<(uuid::Uuid, String, i32, Option<String>, String, String)> = sqlx::query_as(
            "SELECT id, name, attempts, left(error, 500), \
                    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), \
                    to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
             FROM axa_queue WHERE status = 'needs_review' ORDER BY updated_at, id LIMIT $1",
        )
        .bind(WAITING_READ)
        .fetch_all(pool)
        .await?;
        jobs = rows
            .into_iter()
            .map(
                |(id, name, attempts, reason, queued_at, waiting_since)| WaitingJob {
                    id,
                    name,
                    attempts,
                    reason,
                    queued_at,
                    waiting_since,
                },
            )
            .collect();
    }
    let truncated = jobs.len() > WAITING_LIMIT;
    jobs.truncate(WAITING_LIMIT);
    format::json(WaitingJobs {
        read: exists,
        jobs,
        truncated,
        note: "a waiting job is never run again by itself; a campaign send is queued afresh with \
               POST /api/campaigns/{pid}/run, and the waiting row stays until it is cleared in the \
               database",
    })
}

/// The operations routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/operations")
        .add("/jobs/waiting", get(waiting_jobs))
        .add("/residency", get(residency))
}
