//! Board edits (CRM-T55): edit a card in place, reorder it within its column,
//! and move a follow-up to another day.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use serde_json::{Value, json};
use serial_test::serial;

use super::{seed_contact, seed_pipeline};

/// The `pid`s of `items`, in order.
fn pids(items: &Value) -> Vec<String> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["pid"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
// A deal is edited in place; reordered within its stage with the order stored
// (the list comes back in that order); a closed deal is refused.
async fn deals_are_edited_and_reordered() {
    request::<App, _, _>(|request, _ctx| async move {
        let (pipeline_pid, stages) = seed_pipeline!(&request).await;
        let mut deal_pids = Vec::new();
        for name in ["Alpha", "Beta", "Gamma"] {
            let created: Value = request
                .post("/api/deals")
                .json(&json!({
                    "name": name, "pipeline_pid": pipeline_pid,
                    "amount_minor": 100_000, "currency": "GBP",
                }))
                .await
                .json();
            deal_pids.push(created["pid"].as_str().unwrap().to_string());
        }
        // Edit name and amount; a blank name and a negative amount are refused.
        let edited: Value = request
            .put(&format!("/api/deals/{}", deal_pids[0]))
            .json(&json!({ "name": "  Alpha Prime ", "amount_minor": 250_000 }))
            .await
            .json();
        assert_eq!(edited["name"], "Alpha Prime");
        assert_eq!(edited["amount_minor"], 250_000);
        assert_eq!(edited["amount_minor_text"], "250000");
        for bad in [
            json!({ "name": "  " }),
            json!({ "amount_minor": -1 }),
            json!({}),
            json!({ "amount_minor": 1, "amount_minor_text": "1" }),
            json!({ "amount_minor_text": "9223372036854775808" }),
        ] {
            let refused = request
                .put(&format!("/api/deals/{}", deal_pids[0]))
                .json(&bad)
                .await;
            assert_eq!(refused.status_code(), 422, "{bad}");
        }
        // JSON numbers cannot preserve every i64 in a browser. The string companion does, and a
        // name-only edit leaves the database value untouched.
        let maximum = i64::MAX.to_string();
        let exact: Value = request
            .put(&format!("/api/deals/{}", deal_pids[0]))
            .json(&json!({ "amount_minor_text": maximum }))
            .await
            .json();
        assert_eq!(exact["amount_minor_text"], i64::MAX.to_string());
        let renamed: Value = request
            .put(&format!("/api/deals/{}", deal_pids[0]))
            .json(&json!({ "name": "Maximum" }))
            .await
            .json();
        assert_eq!(renamed["amount_minor_text"], i64::MAX.to_string());
        let listed: Value = request
            .get(&format!("/api/deals?pipeline={pipeline_pid}"))
            .await
            .json();
        let maximum_row = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["pid"] == deal_pids[0])
            .unwrap();
        assert_eq!(maximum_row["amount_minor_text"], i64::MAX.to_string());
        // Move Alpha to the end of its stage; the list follows.
        request
            .put(&format!("/api/deals/{}/position", deal_pids[0]))
            .json(&json!({ "position": 2 }))
            .await
            .assert_status_ok();
        let listed: Value = request
            .get(&format!("/api/deals?pipeline={pipeline_pid}"))
            .await
            .json();
        let order = pids(&listed);
        assert_eq!(
            order,
            vec![
                deal_pids[1].clone(),
                deal_pids[2].clone(),
                deal_pids[0].clone()
            ]
        );
        // A closed deal can be neither edited nor reordered.
        request
            .post(&format!("/api/deals/{}/stage", deal_pids[1]))
            .json(&json!({ "stage_pid": stages[2] }))
            .await
            .assert_status_ok();
        for call in [
            request
                .put(&format!("/api/deals/{}", deal_pids[1]))
                .json(&json!({ "name": "Nope" })),
            request
                .put(&format!("/api/deals/{}/position", deal_pids[1]))
                .json(&json!({ "position": 0 })),
        ] {
            assert_eq!(call.await.status_code(), 422);
        }
        // An unknown deal is a 404.
        let missing = request
            .put(&format!("/api/deals/{}", uuid::Uuid::new_v4()))
            .json(&json!({ "name": "x" }))
            .await;
        assert_eq!(missing.status_code(), 404);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
// Leads and tickets are edited in place and reordered within their status.
async fn leads_and_tickets_are_edited_and_reordered() {
    request::<App, _, _>(|request, _ctx| async move {
        let mut leads = Vec::new();
        for name in ["Lead A", "Lead B", "Lead C"] {
            let created: Value = request
                .post("/api/leads")
                .json(&json!({ "display_name": name, "source": "web" }))
                .await
                .json();
            leads.push(created["pid"].as_str().unwrap().to_string());
        }
        let renamed: Value = request
            .put(&format!("/api/leads/{}", leads[0]))
            .json(&json!({ "display_name": "Lead Z" }))
            .await
            .json();
        assert_eq!(renamed["display_name"], "Lead Z");
        // An edit moves `updated_at` past `created_at` (a database trigger).
        let at = |v: &Value, key: &str| {
            contact_relationship_management::time::Timestamp::parse_rfc3339(
                v[key].as_str().unwrap(),
            )
            .unwrap()
        };
        assert!(at(&renamed, "updated_at") > at(&renamed, "created_at"));
        request
            .put(&format!("/api/leads/{}/position", leads[2]))
            .json(&json!({ "position": 0 }))
            .await
            .assert_status_ok();
        let listed: Value = request.get("/api/leads").await.json();
        assert_eq!(pids(&listed)[0], leads[2]);

        let mut tickets = Vec::new();
        for title in ["First", "Second", "Third"] {
            let created: Value = request
                .post("/api/tickets")
                .json(&json!({ "title": title, "priority": "normal" }))
                .await
                .json();
            tickets.push(created["pid"].as_str().unwrap().to_string());
        }
        let retitled: Value = request
            .put(&format!("/api/tickets/{}", tickets[0]))
            .json(&json!({ "title": "First, clarified" }))
            .await
            .json();
        assert_eq!(retitled["title"], "First, clarified");
        request
            .put(&format!("/api/tickets/{}/position", tickets[0]))
            .json(&json!({ "position": 2 }))
            .await
            .assert_status_ok();
        let listed: Value = request.get("/api/tickets").await.json();
        assert_eq!(
            pids(&listed),
            vec![tickets[1].clone(), tickets[2].clone(), tickets[0].clone()]
        );
        let empty = request
            .put(&format!("/api/tickets/{}", tickets[0]))
            .json(&json!({}))
            .await;
        assert_eq!(empty.status_code(), 422);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
// A follow-up moves to another day (audited); an activity without a due day,
// or a finished one, cannot be rescheduled; the follow-ups view follows.
async fn a_follow_up_is_rescheduled() {
    request::<App, _, _>(|request, _ctx| async move {
        let contact = seed_contact!(&request, "Follow-up Contact").await;
        let created: Value = request
            .post("/api/activities")
            .json(&json!({
                "subject_kind": "contact", "subject_pid": contact,
                "kind": "task", "summary": "Call back", "due_on": "2030-01-10",
            }))
            .await
            .json();
        let pid = created["pid"].as_str().unwrap().to_string();
        let moved: Value = request
            .put(&format!("/api/activities/{pid}"))
            .json(&json!({ "due_on": "2030-01-17" }))
            .await
            .json();
        assert_eq!(moved["due_on"], "2030-01-17");
        let reworded: Value = request
            .put(&format!("/api/activities/{pid}"))
            .json(&json!({ "summary": "Call back about the renewal" }))
            .await
            .json();
        assert_eq!(reworded["summary"], "Call back about the renewal");
        // The trail records the move with both days, and no summary text.
        let audits: Value = request.get(&format!("/api/audits/{pid}")).await.json();
        let trail = audits.to_string();
        assert!(trail.contains("rescheduled"), "{trail}");
        assert!(
            trail.contains("2030-01-10") && trail.contains("2030-01-17"),
            "{trail}"
        );
        assert!(!trail.contains("renewal"), "no summary text in the trail");

        let no_due: Value = request
            .post("/api/activities")
            .json(&json!({
                "subject_kind": "contact", "subject_pid": contact,
                "kind": "note", "summary": "Met at the conference",
            }))
            .await
            .json();
        let refused = request
            .put(&format!(
                "/api/activities/{}",
                no_due["pid"].as_str().unwrap()
            ))
            .json(&json!({ "due_on": "2030-02-01" }))
            .await;
        assert_eq!(refused.status_code(), 422);
        // A task can be handed to someone; a note cannot; an edit that names nothing is refused.
        let someone = super::a_user();
        let assigned: Value = request
            .put(&format!("/api/activities/{pid}"))
            .json(&json!({ "assignee_ref": someone }))
            .await
            .json();
        assert_eq!(assigned["assignee_ref"], someone, "{assigned}");
        let note_assigned = request
            .put(&format!(
                "/api/activities/{}",
                no_due["pid"].as_str().unwrap()
            ))
            .json(&json!({ "assignee_ref": super::a_user() }))
            .await;
        assert_eq!(note_assigned.status_code(), 422);
        assert!(
            note_assigned.text().contains("only a task has an assignee"),
            "{}",
            note_assigned.text()
        );
        let nothing = request
            .put(&format!("/api/activities/{pid}"))
            .json(&json!({}))
            .await;
        assert_eq!(nothing.status_code(), 422);
        assert!(
            nothing.text().contains("nothing to change"),
            "{}",
            nothing.text()
        );

        request
            .put(&format!("/api/activities/{pid}/done"))
            .await
            .assert_status_ok();
        let finished = request
            .put(&format!("/api/activities/{pid}"))
            .json(&json!({ "due_on": "2030-03-01" }))
            .await;
        assert_eq!(finished.status_code(), 422);
    })
    .await;
}

/// CRM-T427: two cards of one column moved at once are moved one after the other: neither request
/// fails, and the column keeps one card in each place.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn two_cards_of_a_column_moved_at_once_both_move() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        let server = super::concurrent_server(&ctx).await;
        let (pipeline, _) = seed_pipeline!(&request).await;
        for (table, path, column) in [
            ("deals", "/api/deals", "kanban_position"),
            ("leads", "/api/leads", "board_position"),
            ("tickets", "/api/tickets", "board_position"),
        ] {
            let mut cards = Vec::new();
            for name in ["One", "Two", "Three"] {
                let body = match table {
                    "deals" => json!({ "name": name, "pipeline_pid": pipeline,
                                       "amount_minor": 1, "currency": "GBP" }),
                    "leads" => json!({ "display_name": name, "source": "referral" }),
                    _ => json!({ "title": name }),
                };
                let made: Value = request.post(path).json(&body).await.json();
                cards.push(made["pid"].as_str().unwrap().to_string());
            }
            let place = |card: &str, position: i32| {
                let put = server
                    .put(&format!("{path}/{card}/position"))
                    .json(&json!({ "position": position }));
                async {
                    let answer = put.await;
                    (answer.status_code().as_u16(), answer.text())
                }
            };
            // The first and the last card change places, so each request moves the other's card.
            let held = super::gate(&other, table, "UPDATE").await;
            let (down, up, ()) = tokio::join!(
                place(&cards[0], 2),
                place(&cards[2], 0),
                super::commit_once_n_blocked(&other, held, 2)
            );
            super::ungate(&other, table).await;
            assert_eq!((down.0, up.0), (200, 200), "{table}: {} {}", down.1, up.1);
            let places: Vec<i32> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT {column} FROM {table} WHERE pid::text = ANY($1) ORDER BY {column}"
            )))
            .bind(&cards)
            .fetch_all(pool)
            .await
            .unwrap();
            assert_eq!(places, [0, 1, 2], "{table}");
        }
    })
    .await;
}
