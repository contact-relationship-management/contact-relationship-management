//! Events (in-memory transport): a committed write is visible at
//! `/api/events/recent`, newest first, and a refused write emits nothing.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use serde_json::{Value, json};
use serial_test::serial;

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_committed_write_emits_an_event_and_a_refused_one_does_not() {
    request::<App, _, _>(|request, _ctx| async move {
        let name = format!("Event Lead {}", uuid::Uuid::new_v4());
        let created: Value = request
            .post("/api/leads")
            .json(
                &json!({ "display_name": name, "source": "referral", "email": "e@events.example" }),
            )
            .await
            .json();
        let pid = created["pid"].as_str().unwrap().to_string();

        let events: Vec<Value> = request.get("/api/events/recent").await.json();
        let ours: Vec<&Value> = events.iter().filter(|e| e["pid"] == pid).collect();
        assert_eq!(ours.len(), 1, "one event for the one write: {events:?}");
        assert_eq!(ours[0]["kind"], "lead_captured");
        assert_eq!(ours[0]["name"], name);

        // Newest first: sequence numbers strictly fall down the list.
        let seqs: Vec<u64> = events.iter().map(|e| e["seq"].as_u64().unwrap()).collect();
        assert!(seqs.windows(2).all(|w| w[0] > w[1]), "{seqs:?}");

        // A request the service refuses leaves no event behind.
        let before = events.len();
        request
            .post("/api/leads")
            .json(&json!({ "display_name": "", "source": "referral" }))
            .await
            .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        let after: Vec<Value> = request.get("/api/events/recent").await.json();
        assert_eq!(after.len(), before, "a refused write emits nothing");
    })
    .await;
}

/// Reopening a deal and changing a ticket's priority are evented like every other change (CRM-R16).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_reopened_deal_and_a_changed_priority_emit_events() {
    request::<App, _, _>(|request, _ctx| async move {
        let (pipeline_pid, stages) = super::seed_pipeline!(&request).await;
        let deal: Value = request
            .post("/api/deals")
            .json(&json!({ "name": "Evented", "pipeline_pid": pipeline_pid,
                            "amount_minor": 1_i64, "currency": "GBP" }))
            .await
            .json();
        let deal_pid = deal["pid"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/deals/{deal_pid}/stage"))
            .json(&json!({ "stage_pid": stages[2] }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/deals/{deal_pid}/reopen"))
            .json(&json!({ "reason": "not signed after all" }))
            .await
            .assert_status_ok();
        let ticket: Value = request
            .post("/api/tickets")
            .json(&json!({ "title": "Evented ticket" }))
            .await
            .json();
        let ticket_pid = ticket["pid"].as_str().unwrap().to_string();
        request
            .put(&format!("/api/tickets/{ticket_pid}/priority"))
            .json(&json!({ "priority": "high", "reason": "escalated" }))
            .await
            .assert_status_ok();
        let events: Vec<Value> = request.get("/api/events/recent").await.json();
        for (kind, pid) in [
            ("deal_reopened", &deal_pid),
            ("priority_changed", &ticket_pid),
        ] {
            assert!(
                events
                    .iter()
                    .any(|e| e["kind"] == kind && e["pid"] == pid.as_str()),
                "no {kind} event: {events:?}"
            );
        }
    })
    .await;
}
