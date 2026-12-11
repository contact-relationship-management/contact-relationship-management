//! Every change answers for itself in the audit trail (CRM-T343).
//!
//! The audit write a change makes is also what marks its request's idempotency key, so a write
//! that makes no audit row is unprotected against a repeat, and is missing from the trail. This
//! middleware notes, for each request that is not a read, whether the audit write ran
//! ([`crate::models::audit_logs::Model::record_on`] calls [`note`]). A successful change that
//! made none, on a route not listed in [`WITHOUT_AUDIT`], is counted and logged; with
//! `CONTACT_RELATIONSHIP_MANAGEMENT_WRITE_AUDIT=strict` (set by the database test stage) it is
//! answered `500`, so the request suite fails on a new write that does not audit.

use axum::{
    extract::Request,
    http::{Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::cell::Cell;

tokio::task_local! {
    static AUDITED: Cell<bool>;
}

/// Called by the audit write of a change: this request has audited itself. Does nothing outside
/// a request (a job, a sweep).
pub(crate) fn note() {
    let _ = AUDITED.try_with(|audited| audited.set(true));
}

/// Called by a handler on a path that answers `2xx` having changed nothing (a dry run, a repeat
/// that finds the work done, a bridge in stub mode): there is nothing to audit. Say it where the
/// handler returns, so that a path that does change something cannot borrow it.
pub(crate) fn nothing_changed() {
    note();
}

/// Routes that succeed without an audit row whatever they are sent, each with why. `{pid}`
/// stands for any UUID. A route that sometimes changes nothing is not listed here: its handler
/// calls [`nothing_changed`] on that path.
pub(crate) const WITHOUT_AUDIT: &[(&str, &str, &str)] = &[
    (
        "POST",
        "/api/account-imports/preview",
        "a preview: reads the file and changes no record",
    ),
    (
        "POST",
        "/api/contact-imports/preview",
        "a preview: reads the file and changes no record",
    ),
    (
        "POST",
        "/api/lead-imports/preview",
        "a preview: reads the file and changes no record",
    ),
    (
        "POST",
        "/api/email-templates/preview",
        "renders a template from the body and writes nothing",
    ),
    (
        "POST",
        "/api/reports/run",
        "a read with a body; its handler audits it as a read",
    ),
    (
        "POST",
        "/api/workflows/{pid}/dry-run",
        "a dry run: audited as a read, and writes nothing else",
    ),
    (
        "POST",
        "/api/notifications/sweep",
        "makes due reminders from records already audited; a reminder is not in the trail",
    ),
    (
        "POST",
        "/api/nurture/advance",
        "a sweep: each send is an event, a delivery and an activity, not an audit row (CRM-T343)",
    ),
    (
        "POST",
        "/api/sla/sweep",
        "a sweep: audits each ticket it moves, in that ticket's transaction; none when none is due",
    ),
    (
        "POST",
        "/api/webhook-subscriptions/relay",
        "a sweep: each send is in the webhook delivery log; it audits only a refused host or a \
         subscription it disables",
    ),
    (
        "POST",
        "/kb/articles/{pid}/feedback",
        "an anonymous helpful or not-helpful count on a published article; it names no one",
    ),
    (
        "POST",
        "/webhooks/email",
        "a provider's delivery event, kept in the delivery's own event record; a suppression or \
         consent withdrawal it causes is audited",
    ),
    (
        "POST",
        "/webhooks/email/{provider}",
        "a provider's delivery event, kept in the delivery's own event record; a suppression or \
         consent withdrawal it causes is audited",
    ),
    (
        "POST",
        "/api/workflows/run-due",
        "a sweep: audits each record a run changes; none when no workflow is due",
    ),
];

/// The path with each UUID segment replaced by `{pid}`.
pub(crate) fn pattern(path: &str) -> String {
    path.split('/')
        .map(|segment| {
            if uuid::Uuid::try_parse(segment).is_ok() {
                "{pid}"
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether a successful request on this route is expected to leave no audit row.
pub(crate) fn listed(method: &Method, pattern: &str) -> bool {
    WITHOUT_AUDIT
        .iter()
        .any(|(m, p, _)| *m == method.as_str() && *p == pattern)
}

/// Whether unlisted writes without an audit row are refused rather than counted.
fn strict() -> bool {
    std::env::var("CONTACT_RELATIONSHIP_MANAGEMENT_WRITE_AUDIT").is_ok_and(|v| v == "strict")
}

/// See the module.
pub(crate) async fn write_audit_mw(req: Request, next: Next) -> Response {
    checked(req, next, strict()).await
}

/// The middleware with its strictness given, so a test can choose it without the environment.
async fn checked(req: Request, next: Next, strict: bool) -> Response {
    let method = req.method().clone();
    let read = matches!(method, Method::GET | Method::HEAD | Method::OPTIONS);
    // `/mcp` calls the API's own router, so each tool's write is checked there.
    if read || req.uri().path() == "/mcp" {
        return next.run(req).await;
    }
    // Outside `/api` a path can carry a secret (an unsubscribe token), so the route as matched is
    // named instead; under `/api` a record's id stands in for it, as the list is written.
    let pattern = if req.uri().path().starts_with("/api/") {
        pattern(req.uri().path())
    } else {
        req.extensions()
            .get::<axum::extract::MatchedPath>()
            .map_or_else(|| "(unmatched)".to_string(), |m| m.as_str().to_string())
    };
    let (response, audited) = AUDITED
        .scope(Cell::new(false), async move {
            let response = next.run(req).await;
            (response, AUDITED.with(Cell::get))
        })
        .await;
    if audited || !response.status().is_success() || listed(&method, &pattern) {
        return response;
    }
    crate::metrics::Metrics::global()
        .writes_without_audit_total
        .inc();
    tracing::warn!(%method, route = %pattern, "a change succeeded without an audit row");
    if strict {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            axum::Json(serde_json::json!({
                "error": "write_audit",
                "description": format!("{method} {pattern} succeeded without an audit row"),
            })),
        )
            .into_response();
    }
    response
}

#[cfg(test)]
mod tests {
    use super::{WITHOUT_AUDIT, checked, listed, note, nothing_changed, pattern};
    use axum::{
        Router,
        body::Body,
        http::{Method, Request, StatusCode},
        middleware::from_fn,
        routing::{get, post},
    };
    use tower::ServiceExt;

    /// A router whose handlers change nothing, say they audited, say nothing changed, or fail;
    /// behind the check, strict or not.
    fn app(strict: bool) -> Router {
        Router::new()
            .route("/api/silent", post(|| async { "made" }))
            .route(
                "/api/audited",
                post(|| async {
                    note();
                    "made"
                }),
            )
            .route(
                "/api/unchanged",
                post(|| async {
                    nothing_changed();
                    "same"
                }),
            )
            .route(
                "/api/refused",
                post(|| async { (StatusCode::UNPROCESSABLE_ENTITY, "no") }),
            )
            .route("/api/reports/run", post(|| async { "a read" }))
            .route("/api/silent-read", get(|| async { "read" }))
            .route("/public/silent", post(|| async { "made" }))
            .route("/unsubscribe/{token}", post(|| async { "made" }))
            .layer(from_fn(move |req, next| checked(req, next, strict)))
    }

    async fn status(strict: bool, method: Method, path: &str) -> StatusCode {
        app(strict)
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
    }

    #[tokio::test]
    async fn a_silent_change_is_refused_when_strict_and_counted_when_not() {
        let counter = &crate::metrics::Metrics::global().writes_without_audit_total;
        let before = counter.get();
        assert_eq!(
            status(true, Method::POST, "/api/silent").await,
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(
            status(false, Method::POST, "/api/silent").await,
            StatusCode::OK
        );
        assert_eq!(
            status(true, Method::POST, "/public/silent").await,
            StatusCode::INTERNAL_SERVER_ERROR,
            "a write outside /api is checked too"
        );
        assert!(
            counter.get() >= before + 2.0,
            "each silent change is counted"
        );
    }

    #[tokio::test]
    async fn what_audits_says_so_or_is_not_a_change_passes_even_when_strict() {
        for (method, path, expected) in [
            (Method::POST, "/api/audited", StatusCode::OK),
            (Method::POST, "/api/unchanged", StatusCode::OK),
            (
                Method::POST,
                "/api/refused",
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (Method::POST, "/api/reports/run", StatusCode::OK),
            (Method::GET, "/api/silent-read", StatusCode::OK),
        ] {
            assert_eq!(
                status(true, method.clone(), path).await,
                expected,
                "{method} {path}"
            );
        }
    }

    #[tokio::test]
    async fn a_secret_in_the_path_is_not_repeated() {
        let response = app(true)
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/unsubscribe/s3cr3t-t0ken")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("/unsubscribe/{token}"), "{body}");
        assert!(!body.contains("s3cr3t"), "{body}");
    }

    #[test]
    fn noting_outside_a_request_does_nothing() {
        note();
        nothing_changed();
    }

    #[test]
    fn a_record_s_id_is_not_part_of_the_route() {
        assert_eq!(
            pattern("/api/contacts/7b0c1f0e-58a4-4c3b-9d54-0a7f6a1f4f11/merge"),
            "/api/contacts/{pid}/merge"
        );
        assert_eq!(pattern("/api/reports/run"), "/api/reports/run");
    }

    #[test]
    fn a_route_is_listed_by_method_and_path() {
        assert!(listed(&Method::POST, "/api/reports/run"));
        assert!(!listed(&Method::PUT, "/api/reports/run"));
        assert!(!listed(&Method::POST, "/api/contacts"));
    }

    #[test]
    fn each_listed_route_is_listed_once_with_a_reason() {
        let mut seen = std::collections::BTreeSet::new();
        for (method, path, why) in WITHOUT_AUDIT {
            assert!(
                seen.insert((method, path)),
                "{method} {path} is listed twice"
            );
            assert!(path.starts_with('/') && *path != "/mcp", "{path}");
            assert!(why.len() > 20, "{method} {path} needs a reason");
        }
    }
}
