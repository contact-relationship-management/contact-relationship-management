//! Every `GET` route without a path parameter either writes an audit row or is named here with
//! why not (CRM-R104, CRM-T281). A new route that reads without auditing fails this test until it
//! audits or is added to a list on purpose; a route that starts auditing must leave its list.
//!
//! Routes with a path parameter are held to the same by a unit test beside the read-audit
//! middleware; the second test here reads each one that audits in its handler, on a record made
//! for it, and counts the row.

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
    (
        "/api/consent-profiles",
        "consent jurisdiction and profile definitions",
    ),
    ("/api/consent-purposes", "consent purpose definitions"),
    ("/api/custom-fields", "field definitions, not values"),
    ("/api/email-templates", "template text"),
    ("/api/email-templates/tokens", "a fixed list"),
    (
        "/api/engagement-exercises",
        "engagement exercise definitions",
    ),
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
    ("/api/ticket-themes", "deployment ticket theme definitions"),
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
        "/api/notifications",
        "a person's own inbox (not probed: it needs a recipient)",
    ),
    (
        "/api/notifications/unread-count",
        "a person's own inbox, asked for often (not probed)",
    ),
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

/// Reads about one record that audit in their handler, and the record each is read on.
const IN_THE_HANDLER: &[(&str, &str)] = &[
    ("/api/accounts/{pid}", "account"),
    ("/api/accounts/{pid}/attachments", "account"),
    ("/api/accounts/{pid}/custom-fields", "account"),
    ("/api/accounts/{pid}/external-links", "account"),
    ("/api/accounts/{pid}/tags", "account"),
    ("/api/contacts/{pid}", "contact"),
    ("/api/contacts/{pid}/attachments", "contact"),
    ("/api/contacts/{pid}/consent", "contact"),
    ("/api/contacts/{pid}/custom-fields", "contact"),
    ("/api/contacts/{pid}/duplicates", "contact"),
    ("/api/contacts/{pid}/email-suppression", "contact"),
    ("/api/contacts/{pid}/external-links", "contact"),
    ("/api/contacts/{pid}/merges", "contact"),
    ("/api/contacts/{pid}/subject-access", "contact"),
    ("/api/contacts/{pid}/tags", "contact"),
    ("/api/deals/{pid}/attachments", "deal"),
    ("/api/deals/{pid}/custom-fields", "deal"),
    ("/api/deals/{pid}/external-links", "deal"),
    ("/api/deals/{pid}/tags", "deal"),
    ("/api/groups/{pid}", "group"),
    ("/api/leads/{pid}", "lead"),
    ("/api/leads/{pid}/attachments", "lead"),
    ("/api/leads/{pid}/custom-fields", "lead"),
    ("/api/leads/{pid}/external-links", "lead"),
    ("/api/leads/{pid}/tags", "lead"),
    ("/api/reports/{pid}/run", "report"),
    ("/api/segments/{pid}/preview", "segment"),
    ("/api/tickets/{pid}", "ticket"),
];

/// Reads with a path parameter that this test does not make: audited by the middleware or not a
/// record (the unit test beside the middleware says which), and one that needs a file store.
const NOT_READ_HERE: &[&str] = &[
    "/api/account-imports/{pid}",
    "/api/accounts/{pid}/clv",
    "/api/accounts/{pid}/partnerships",
    "/api/accounts/{pid}/team",
    "/api/articles/{pid}/versions",
    // Downloaded, and its row found, in `attachments.rs`.
    "/api/attachments/{pid}/content",
    "/api/audits/{entity_pid}",
    "/api/business-calendars/{pid}",
    "/api/campaigns/{pid}/deliveries",
    "/api/campaigns/{pid}/funnel",
    "/api/campaigns/{pid}/preview",
    "/api/contact-imports/{pid}",
    "/api/contacts/{pid}/consents",
    "/api/email-templates/{pid}",
    "/api/engagement-exercises/{pid}",
    "/api/lead-imports/{pid}",
    "/api/quotas/clawbacks/{pid}",
    "/api/quotas/splits/{pid}",
    "/api/support-grants/{pid}/export",
    "/api/tickets/{pid}/suggested-articles",
    "/api/webhook-subscriptions/{pid}/deliveries",
    "/api/workflows/{pid}",
    "/api/workflows/{pid}/runs",
];

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn every_read_that_audits_in_its_handler_writes_its_row() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let made = |created: Value| created["pid"].as_str().unwrap().to_string();
        let contact = super::seed_contact!(&request, "Census Subject").await;
        let account = made(
            request
                .post("/api/accounts")
                .json(&serde_json::json!({
                    "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                    "display_name": "Census Account",
                }))
                .await
                .json(),
        );
        let lead = made(
            request
                .post("/api/leads")
                .json(&serde_json::json!({ "display_name": "Census Lead", "source": "web" }))
                .await
                .json(),
        );
        let (pipeline, _) = super::seed_pipeline!(&request).await;
        let deal = made(
            request
                .post("/api/deals")
                .json(&serde_json::json!({
                    "name": "Census Deal", "pipeline_pid": pipeline,
                    "amount_minor": 100_000, "currency": "GBP",
                }))
                .await
                .json(),
        );
        let ticket = made(
            request
                .post("/api/tickets")
                .json(&serde_json::json!({ "title": "Census ticket", "priority": "normal" }))
                .await
                .json(),
        );
        let group = made(
            request
                .post("/api/groups")
                .json(&serde_json::json!({ "name": "Census group", "purpose": "To be read" }))
                .await
                .json(),
        );
        let segment = made(
            request
                .post("/api/segments")
                .json(&serde_json::json!({ "name": "Census segment", "filter": {} }))
                .await
                .json(),
        );
        let report = made(
            request
                .post("/api/reports")
                .json(&serde_json::json!({
                    "name": "Census report",
                    "spec": { "kind": "contact", "group_by": "status" },
                    "shared": true,
                }))
                .await
                .json(),
        );

        let mut wrong = Vec::new();
        for (path, on) in IN_THE_HANDLER {
            let pid = match *on {
                "account" => &account,
                "contact" => &contact,
                "deal" => &deal,
                "group" => &group,
                "lead" => &lead,
                "report" => &report,
                "segment" => &segment,
                "ticket" => &ticket,
                other => panic!("no record of kind {other}"),
            };
            let before = audit_rows(pool).await;
            let status = request.get(&path.replace("{pid}", pid)).await.status_code();
            if status != 200 {
                wrong.push(format!("{path} answered {status}"));
            } else if audit_rows(pool).await <= before {
                wrong.push(format!("{path} wrote no audit row"));
            }
        }

        // Every such route is read here or named as not read here, and nothing is named twice.
        let doc: Value = request.get("/api-docs/openapi.json").await.json();
        for (path, item) in doc["paths"].as_object().unwrap() {
            if item.get("get").is_none() || !path.contains('{') || !path.starts_with("/api/") {
                continue;
            }
            let read = IN_THE_HANDLER.iter().any(|(p, _)| p == path);
            let named = NOT_READ_HERE.contains(&path.as_str());
            if read == named {
                wrong.push(format!(
                    "{path}: read here {read}, named as not read {named}"
                ));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    })
    .await;
}
