//! Prometheus metrics endpoint.
//!
//! Exposes the process-wide registry from [`crate::metrics`] at
//! `GET /metrics.prom` (mounted at the **root**, not under `/api`) in
//! Prometheus text-exposition format. The route is public even under
//! blanket auth enforcement (see [`crate::auth::is_public_path`]) so that a
//! scraper can poll it without a bearer token. Configure your scraper with
//! `metrics_path: /metrics.prom`.
//!
//! Each scrape reads the job queue's counts when this process has a queue (`WORKER_MODE` is
//! `BackgroundQueue`), so a job waiting for a person in `needs_review` is seen (CRM-T384).

use axa::prelude::*;
use axum::http::{HeaderValue, StatusCode, header::CONTENT_TYPE};
use axum::response::{IntoResponse, Response};

use crate::metrics::{self, JobCounts, Metrics, RecordCounts};

/// Render the process-wide registry in Prometheus text-exposition format.
///
/// Responds `200` with `Content-Type: text/plain; version=0.0.4` (see
/// [`metrics::CONTENT_TYPE`]) and the gathered metric families as the body.
#[debug_handler]
async fn metrics_prom(State(ctx): State<AppContext>) -> Response {
    refresh_record_counts(crate::db::pool(&ctx)).await;
    refresh_job_counts(ctx.queue_provider.as_deref()).await;
    refresh_audit_stream_backlog(crate::db::pool(&ctx)).await;
    let body = Metrics::global().render();
    (
        StatusCode::OK,
        [(
            CONTENT_TYPE,
            HeaderValue::from_static(metrics::CONTENT_TYPE),
        )],
        body,
    )
        .into_response()
}

/// Count the open deals and tickets for this scrape, every one, whoever may read it; a failed read
/// is logged, marks the gauges unread and never fails the scrape.
pub async fn refresh_record_counts(pool: &sqlx::PgPool) {
    let read: Result<(i64, i64), sqlx::Error> = sqlx::query_as(
        "SELECT (SELECT count(*) FROM deals WHERE deleted_at IS NULL AND closed_at IS NULL), \
         (SELECT count(*) FROM tickets WHERE deleted_at IS NULL AND status IN ('open', 'pending'))",
    )
    .fetch_one(pool)
    .await;
    let counts = match read {
        Ok((deals_open, tickets_open)) => Some(RecordCounts {
            deals_open,
            tickets_open,
        }),
        Err(error) => {
            tracing::warn!(%error, "the open records could not be counted for the metrics");
            None
        }
    };
    Metrics::global().set_record_counts(counts);
}

/// Read the queue's counts into the job gauges; with no queue, or when the read fails, say that
/// they were not read. A failed read is logged and never fails the scrape.
pub async fn refresh_job_counts(queue: Option<&axa::queue::Queue>) {
    let counts = match queue {
        None => None,
        Some(queue) => match queue.counts().await {
            Ok(counts) => Some(JobCounts {
                needs_review: counts.needs_review,
                failed: counts.failed,
                ready: counts.ready,
                oldest_ready_seconds: counts.oldest_ready_seconds,
            }),
            Err(error) => {
                tracing::warn!(%error, "the job queue's counts could not be read for the metrics");
                None
            }
        },
    };
    Metrics::global().set_job_counts(counts);
}

/// Read the SIEM audit-stream cursor backlog into Prometheus gauges; logs and marks unread on error
/// without failing the scrape (CRM-T281).
pub async fn refresh_audit_stream_backlog(pool: &sqlx::PgPool) {
    let reading = match crate::audit_stream::backlog(pool).await {
        Ok(backlog) => backlog,
        Err(error) => {
            tracing::warn!(%error, "the audit stream backlog could not be read for the metrics");
            None
        }
    };
    Metrics::global().set_audit_stream_backlog(reading);
}

/// The `GET /metrics.prom` route, mounted at the root (no `/api` prefix) to
/// mirror the conventional Prometheus scrape path.
pub fn routes() -> Routes {
    Routes::new().add("/metrics.prom", get(metrics_prom))
}
