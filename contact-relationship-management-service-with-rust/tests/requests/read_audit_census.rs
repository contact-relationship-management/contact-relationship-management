//! Every `GET` route without a path parameter either writes an audit row or is named here with
//! why not (CRM-R104, CRM-T281). A new route that reads without auditing fails this test until it
//! audits or is added to a list on purpose; a route that starts auditing must leave its list.
//!
//! Routes with a path parameter are not covered: each needs a record to read, and has its own
//! test where it audits.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use serde_json::Value;
use serial_test::serial;

/// Reads that answer settings or definitions a deployment keeps, not a record about a person or
/// a customer, or that are public or for a scraper.
const NOT_A_RECORD: &[(&str, &str)] = &[
    (
        "/api/articles",
        "knowledge-base articles: text the organization writes",
    ),
    (
        "/api/audits/verify",
        "the trail's own verdict: a count and a hash",
    ),
    ("/api/business-calendars", "working hours and holidays"),
    ("/api/campaigns", "campaign definitions and their totals"),
    ("/api/commission-plans", "plan definitions"),
    ("/api/custom-fields", "field definitions, not values"),
    ("/api/email-templates", "template text"),
    ("/api/email-templates/tokens", "a fixed list"),
    ("/api/fx-rates", "exchange rates"),
    ("/api/nurture-sequences", "sequence definitions"),
    (
        "/api/operations/residency",
        "the deployment's declared region and hosts",
    ),
    ("/api/pipelines", "pipeline and stage definitions"),
    ("/api/reports", "saved report definitions; a run is audited"),
    ("/api/retention", "counts per table"),
    ("/api/segments", "segment definitions; a preview is audited"),
    (
        "/api/settings/organization",
        "the organization's zone and week",
    ),
    ("/api/sla-policies", "policy definitions"),
    ("/api/tags", "tag names and counts"),
    ("/api/views", "saved list layouts"),
    ("/api/webhook-subscriptions", "endpoint settings"),
    ("/api/workflows", "rule definitions"),
    ("/kb/articles", "public; off in this test (404)"),
    ("/metrics.prom", "for a scraper; counts only"),
];

/// Reads that are **not** audited and are not settled as exempt: the open part of CRM-T281.
/// Moving a route out of here means auditing it, or deciding it is not a record and saying why.
const OPEN: &[(&str, &str)] = &[
    (
        "/api/account-imports",
        "who imported what, and the identifiers created",
    ),
    ("/api/audits", "the trail itself, by owner"),
    ("/api/audits/recent", "the trail itself"),
    ("/api/break-glass", "who holds emergency access"),
    (
        "/api/contact-imports",
        "who imported what, and the identifiers created",
    ),
    ("/api/dashboards/activity", "figures over activities"),
    ("/api/dashboards/sales", "figures over deals"),
    ("/api/dashboards/sla", "figures over tickets"),
    ("/api/events/recent", "recent events, which name records"),
    ("/api/forecast", "figures over deals"),
    ("/api/groups", "working groups and their purposes"),
    (
        "/api/lead-imports",
        "who imported what, and the identifiers created",
    ),
    (
        "/api/notifications",
        "a person's inbox (not probed: it needs a recipient)",
    ),
    (
        "/api/notifications/unread-count",
        "a person's inbox (not probed)",
    ),
    ("/api/operations/jobs/waiting", "jobs waiting for a person"),
    ("/api/quotas", "targets by holder"),
    ("/api/quotas/teams", "team membership"),
    ("/api/quotas/territories", "territory rules and holders"),
];

/// Reads that need a query to answer, and the query this test gives them.
const QUERIES: &[(&str, &str)] = &[
    (
        "/api/audits",
        "?owner=worker:census&since=2026-01-01T00:00:00Z",
    ),
    ("/api/search", "?q=census"),
];

/// Audited through the insight middleware, which other tests cover, but needing a pipeline to
/// answer; not probed here.
const NEEDS_A_RECORD: &[&str] = &["/api/insights/funnel"];

async fn audit_rows(pool: &sqlx::PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM audit_logs")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn every_plain_get_audits_or_is_listed_with_a_reason() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let doc: Value = request.get("/api-docs/openapi.json").await.json();
        let mut paths: Vec<String> = doc["paths"]
            .as_object()
            .unwrap()
            .iter()
            .filter(|(path, item)| item.get("get").is_some() && !path.contains('{'))
            .map(|(path, _)| path.clone())
            .collect();
        paths.sort();
        assert!(
            paths.len() > 60,
            "the description lost its routes: {paths:?}"
        );

        let listed = |path: &str| {
            NOT_A_RECORD.iter().any(|(p, _)| *p == path) || OPEN.iter().any(|(p, _)| *p == path)
        };
        let mut wrong = Vec::new();
        for path in &paths {
            if NEEDS_A_RECORD.contains(&path.as_str()) {
                continue;
            }
            let query = QUERIES
                .iter()
                .find(|(p, _)| p == path)
                .map_or("", |(_, q)| *q);
            let before = audit_rows(pool).await;
            let status = request.get(&format!("{path}{query}")).await.status_code();
            let audited = audit_rows(pool).await > before;
            match (audited, listed(path)) {
                (true, false) | (false, true) => {}
                (true, true) => wrong.push(format!("{path} is audited: take it off its list")),
                (false, false) => wrong.push(format!(
                    "{path} ({status}) wrote no audit row and is on no list"
                )),
            }
        }
        // A list names only routes that exist, so a removed route does not linger here.
        for (path, _) in NOT_A_RECORD.iter().chain(OPEN) {
            if !paths.iter().any(|p| p == path) {
                wrong.push(format!("{path} is listed but is not a plain GET route"));
            }
        }
        for path in NEEDS_A_RECORD {
            assert!(paths.iter().any(|p| p == path), "{path} is gone");
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    })
    .await;
}
