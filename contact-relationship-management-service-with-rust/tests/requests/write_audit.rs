//! Writes that no other request test reached with a success (CRM-T343): each is made here once
//! and must leave an audit row. The database test stage runs with the write-audit check strict,
//! so a write that leaves none is answered `500` and fails here.

use axa_test::prelude::*;
use axum::body::Bytes;
use contact_relationship_management::app::App;
use serde_json::{Value, json};
use serial_test::serial;

use super::{seed_contact, seed_pipeline};
use crate::scoped_auth::scoped;

const PDF: &[u8] = b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n%%EOF\n";

async fn audit_rows(pool: &sqlx::PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM audit_logs")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn uploads_and_values_on_accounts_deals_and_leads_are_audited() {
    let dir = std::env::temp_dir().join(format!("crm-write-audit-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.to_string_lossy().to_string();
    let _scope = scoped(|s| {
        s.attachment_dir = Some(path);
        s.attachment_max_bytes = 1000;
    });
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let pid = |made: Value| made["pid"].as_str().unwrap().to_string();
        let _contact = seed_contact!(&request, "Write Audit").await;
        let account = pid(request
            .post("/api/accounts")
            .json(&json!({
                "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                "display_name": "Write Audit Account",
            }))
            .await
            .json());
        let lead = pid(request
            .post("/api/leads")
            .json(&json!({ "display_name": "Write Audit Lead", "source": "web" }))
            .await
            .json());
        let (pipeline, _) = seed_pipeline!(&request).await;
        let deal = pid(request
            .post("/api/deals")
            .json(&json!({
                "name": "Write Audit Deal", "pipeline_pid": pipeline,
                "amount_minor": 100_000, "currency": "GBP",
            }))
            .await
            .json());
        request
            .post("/api/custom-fields")
            .json(
                &json!({ "entity": "deal", "key": "region", "label": "Region", "kind": "text",
                           "sensitivity": "business", "choices": [] }),
            )
            .await
            .assert_status_ok();

        for (kind, record) in [("accounts", &account), ("deals", &deal), ("leads", &lead)] {
            let before = audit_rows(pool).await;
            request
                .post(&format!("/api/{kind}/{record}/attachments?name=terms.pdf"))
                .content_type("application/octet-stream")
                .bytes(Bytes::from(PDF.to_vec()))
                .await
                .assert_status_ok();
            assert!(
                audit_rows(pool).await > before,
                "an upload to {kind} wrote no audit row"
            );
        }

        let before = audit_rows(pool).await;
        request
            .put(&format!("/api/deals/{deal}/custom-fields"))
            .json(&json!({ "values": { "region": "North" } }))
            .await
            .assert_status_ok();
        assert!(
            audit_rows(pool).await > before,
            "a deal's custom fields wrote no audit row"
        );

        let before = audit_rows(pool).await;
        request
            .put(&format!("/api/deals/{deal}/tags"))
            .json(&json!({ "tags": ["renewal"] }))
            .await
            .assert_status_ok();
        assert!(
            audit_rows(pool).await > before,
            "a deal's tags wrote no audit row"
        );
    })
    .await;
    let _ = std::fs::remove_dir_all(dir);
}

/// The relay is a sweep: its sends are in the webhook delivery log, not the audit trail, so the
/// route is listed as making no audit row. With nothing due it changes nothing and answers `200`.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_webhook_relay_with_nothing_due_answers_and_writes_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let before = audit_rows(pool).await;
        request
            .post("/api/webhook-subscriptions/relay")
            .await
            .assert_status_ok();
        assert_eq!(audit_rows(pool).await, before);
    })
    .await;
}
