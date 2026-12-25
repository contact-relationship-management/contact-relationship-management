//! SLA clocks that pause while a ticket waits for the customer (CRM-R55): the clock stops on
//! `pending`, a paused ticket does not breach, and leaving `pending` moves each deadline by the
//! waiting that counted against it.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use serde_json::{Value, json};
use serial_test::serial;
use sqlx::Row as _;

async fn sql(db: &sqlx::PgPool, text: &str, pid: &str) {
    sqlx::query(sqlx::AssertSqlSafe(text))
        .bind(pid)
        .execute(db)
        .await
        .unwrap();
}

/// Put `pid`'s pause `minutes` back on the clock the service measures it with, `clock::now()`.
/// Before CRM-T221 that was the host's clock, and backdating with the database's `now()`
/// measured the gap between the two clocks too: a container nine minutes behind its host turned
/// 30 minutes into 39 (CRM-T220).
async fn paused_for(db: &sqlx::PgPool, pid: &str, minutes: i64) {
    let at =
        contact_relationship_management::clock::now() - jiff::SignedDuration::from_mins(minutes);
    sqlx::query("UPDATE tickets SET paused_at = $2 WHERE pid = $1::uuid")
        .bind(pid)
        .bind(at)
        .execute(db)
        .await
        .unwrap();
}

fn seconds_between(a: &Value, b: &Value) -> i64 {
    let parse = |v: &Value| {
        contact_relationship_management::time::Timestamp::parse_rfc3339(v.as_str().unwrap())
            .unwrap()
    };
    (parse(b) - parse(a)).as_secs()
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_ticket_waiting_for_the_customer_stops_its_clock_and_gets_the_time_back() {
    request::<App, _, _>(|request, ctx| async move {
        request
            .post("/api/sla-policies")
            .json(&json!({ "priority": "normal", "first_response_minutes": 60,
                           "resolution_minutes": 240 }))
            .await
            .assert_status_ok();
        let open = |title: &'static str| {
            let request = &request;
            async move {
                let made: Value = request
                    .post("/api/tickets")
                    .json(&json!({ "title": title, "priority": "normal" }))
                    .await
                    .json();
                made["pid"].as_str().unwrap().to_string()
            }
        };
        let get = |pid: String| {
            let request = &request;
            async move {
                let all: Value = request.get("/api/tickets").await.json();
                all["items"]
                    .as_array()
                    .or_else(|| all.as_array())
                    .unwrap()
                    .iter()
                    .find(|t| t["pid"] == pid.as_str())
                    .unwrap()
                    .clone()
            }
        };
        let status = |pid: String, to: &'static str| {
            let request = &request;
            async move {
                let r = request
                    .post(&format!("/api/tickets/{pid}/status"))
                    .json(&json!({ "to": to }))
                    .await;
                r.assert_status_ok();
                r.json::<Value>()
            }
        };

        // A ticket is paused, then its resolution deadline falls while it waits: no breach.
        let waiting = open("Waiting").await;
        let before = get(waiting.clone()).await;
        let paused = status(waiting.clone(), "pending").await;
        assert!(paused["paused_at"].is_string(), "{paused}");
        sql(
            contact_relationship_management::db::pool(&ctx),
            "UPDATE tickets SET resolution_due_at = now() - interval '1 hour', \
             paused_at = now() - interval '2 hours' WHERE pid = $1::uuid",
            &waiting,
        )
        .await;
        assert_eq!(
            get(waiting.clone()).await["live_resolution_breached"],
            false
        );
        // A ticket in the same position that is not paused is breached.
        let running = open("Running").await;
        sql(
            contact_relationship_management::db::pool(&ctx),
            "UPDATE tickets SET resolution_due_at = now() - interval '1 hour' \
             WHERE pid = $1::uuid",
            &running,
        )
        .await;
        assert_eq!(get(running.clone()).await["live_resolution_breached"], true);
        // The sweep flags the running one only.
        let swept: Value = request.post("/api/sla/sweep").await.json();
        assert_eq!(swept["new_breaches"], 1, "{swept}");

        // Resuming gives the waiting back: paused 30 minutes ago, 60 of the 240 had run.
        let ticket = open("Resumed").await;
        let opened = get(ticket.clone()).await;
        status(ticket.clone(), "pending").await;
        paused_for(contact_relationship_management::db::pool(&ctx), &ticket, 30).await;
        let resumed = status(ticket.clone(), "open").await;
        assert!(resumed["paused_at"].is_null(), "{resumed}");
        let moved = seconds_between(&opened["resolution_due_at"], &resumed["resolution_due_at"]);
        assert!(
            (1795..=1805).contains(&moved),
            "resolution moved {moved}s: {resumed}"
        );
        let moved = seconds_between(
            &opened["first_response_due_at"],
            &resumed["first_response_due_at"],
        );
        assert!(
            (1795..=1805).contains(&moved),
            "first response moved {moved}s: {resumed}"
        );
        assert!(resumed["resolution_paused_seconds"].as_i64().unwrap() >= 1795);

        // A priority change keeps the waiting: the new deadlines are the new targets from the
        // open time plus the same 30 minutes.
        request
            .post("/api/sla-policies")
            .json(&json!({ "priority": "high", "first_response_minutes": 30,
                           "resolution_minutes": 120 }))
            .await
            .assert_status_ok();
        request
            .put(&format!("/api/tickets/{ticket}/priority"))
            .json(&json!({ "priority": "high", "reason": "customer escalated" }))
            .await
            .assert_status_ok();
        let changed = get(ticket.clone()).await;
        let from_open = seconds_between(&opened["opened_at"], &changed["resolution_due_at"]);
        assert!(
            (120 * 60 + 1795..=120 * 60 + 1805).contains(&from_open),
            "{from_open}: {changed}"
        );

        // A pause that starts after the deadline has passed is not given back.
        let late = open("Late").await;
        sql(
            contact_relationship_management::db::pool(&ctx),
            "UPDATE tickets SET resolution_due_at = now() - interval '10 minutes' \
             WHERE pid = $1::uuid",
            &late,
        )
        .await;
        let late_before = get(late.clone()).await;
        status(late.clone(), "pending").await;
        sql(
            contact_relationship_management::db::pool(&ctx),
            "UPDATE tickets SET paused_at = now() - interval '5 minutes' WHERE pid = $1::uuid",
            &late,
        )
        .await;
        let late_after = status(late.clone(), "open").await;
        assert_eq!(late_after["resolution_paused_seconds"], 0, "{late_after}");
        // Re-derived from the open time with nothing added, so it is the original deadline.
        let original = seconds_between(&late_before["opened_at"], &late_after["resolution_due_at"]);
        assert_eq!(original, 240 * 60, "{late_after}");
        assert_eq!(before["status"], "open");
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_customer_reply_resumes_a_waiting_ticket_and_leaves_the_others_alone() {
    request::<App, _, _>(|request, ctx| async move {
        request
            .post("/api/sla-policies")
            .json(&json!({ "priority": "normal", "first_response_minutes": 60,
                           "resolution_minutes": 240 }))
            .await
            .assert_status_ok();
        let made: Value = request
            .post("/api/tickets")
            .json(&json!({ "title": "Answered", "priority": "normal" }))
            .await
            .json();
        let ticket = made["pid"].as_str().unwrap().to_string();
        let reply = format!("/api/tickets/{ticket}/customer-reply");
        let detail: Value = request.get(&format!("/api/tickets/{ticket}")).await.json();
        let made = detail["ticket"].clone();

        // Already open: returned as it is, nothing changes.
        let same: Value = request.post(&reply).await.json();
        assert_eq!(same["status"], "open", "{same}");
        assert_eq!(
            same["resolution_due_at"], made["resolution_due_at"],
            "{same}"
        );

        // Waiting for 30 minutes, then the customer answers: open again, the clock running,
        // the deadlines moved by the waiting.
        request
            .post(&format!("/api/tickets/{ticket}/status"))
            .json(&json!({ "to": "pending" }))
            .await
            .assert_status_ok();
        paused_for(contact_relationship_management::db::pool(&ctx), &ticket, 30).await;
        let answered: Value = request.post(&reply).await.json();
        assert_eq!(answered["status"], "open", "{answered}");
        assert!(answered["paused_at"].is_null(), "{answered}");
        let moved = seconds_between(&made["resolution_due_at"], &answered["resolution_due_at"]);
        assert!(
            (1795..=1805).contains(&moved),
            "resolution moved {moved}s: {answered}"
        );

        // The audit says the customer's reply did it.
        let via: i64 = sqlx::query(
            "SELECT count(*) AS n FROM audit_logs WHERE entity = 'ticket' \
                 AND snapshot->>'via' = 'customer_reply' AND entity_pid = $1::uuid",
        )
        .bind(ticket.clone())
        .fetch_optional(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap()
        .unwrap()
        .try_get("n")
        .unwrap();
        assert_eq!(via, 1);

        // A resolved ticket is not reopened by a reply.
        request
            .post(&format!("/api/tickets/{ticket}/status"))
            .json(&json!({ "to": "resolved" }))
            .await
            .assert_status_ok();
        request
            .post(&reply)
            .await
            .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_ticket_left_waiting_past_its_policy_limit_is_flagged_once_and_cleared_on_leaving() {
    request::<App, _, _>(|request, ctx| async move {
        // `normal` allows 60 minutes of waiting; `high` has no limit.
        for (priority, limit) in [("normal", json!(60)), ("high", Value::Null)] {
            request
                .post("/api/sla-policies")
                .json(&json!({ "priority": priority, "first_response_minutes": 60,
                               "resolution_minutes": 240, "max_wait_minutes": limit }))
                .await
                .assert_status_ok();
        }
        request
            .post("/api/sla-policies")
            .json(&json!({ "priority": "low", "first_response_minutes": 60,
                           "resolution_minutes": 240, "max_wait_minutes": 0 }))
            .await
            .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);

        let open = |priority: &'static str| {
            let request = &request;
            async move {
                let made: Value = request
                    .post("/api/tickets")
                    .json(&json!({ "title": priority, "priority": priority }))
                    .await
                    .json();
                let pid = made["pid"].as_str().unwrap().to_string();
                request
                    .post(&format!("/api/tickets/{pid}/status"))
                    .json(&json!({ "to": "pending" }))
                    .await
                    .assert_status_ok();
                pid
            }
        };
        let (limited, unlimited, recent) = (
            open("normal").await,
            open("high").await,
            open("normal").await,
        );
        for (pid, minutes) in [(&limited, 90), (&unlimited, 90), (&recent, 30)] {
            paused_for(
                contact_relationship_management::db::pool(&ctx),
                pid,
                minutes,
            )
            .await;
        }
        let exceeded = |pid: String| {
            let request = &request;
            async move {
                let detail: Value = request.get(&format!("/api/tickets/{pid}")).await.json();
                detail["ticket"]["wait_limit_exceeded_at"].clone()
            }
        };

        // Only the one past its limit is flagged, and it stays pending with its clock stopped.
        let swept: Value = request.post("/api/sla/sweep").await.json();
        assert_eq!(swept["new_wait_limits_exceeded"], 1, "{swept}");
        assert!(exceeded(limited.clone()).await.is_string());
        assert!(exceeded(unlimited.clone()).await.is_null());
        assert!(exceeded(recent.clone()).await.is_null());
        let detail: Value = request.get(&format!("/api/tickets/{limited}")).await.json();
        assert_eq!(detail["ticket"]["status"], "pending", "{detail}");
        assert!(detail["ticket"]["paused_at"].is_string(), "{detail}");

        // Once: a second sweep finds nothing new.
        let again: Value = request.post("/api/sla/sweep").await.json();
        assert_eq!(again["new_wait_limits_exceeded"], 0, "{again}");

        // The customer answers: the flag goes with the wait.
        request
            .post(&format!("/api/tickets/{limited}/customer-reply"))
            .await
            .assert_status_ok();
        assert!(exceeded(limited).await.is_null());
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_policy_can_resolve_or_escalate_a_ticket_left_waiting_past_its_limit() {
    request::<App, _, _>(|request, ctx| async move {
        let worker = format!("person:{}", uuid::Uuid::new_v4());
        let policy = |priority: &'static str, action: Value, to: Value| {
            let request = &request;
            async move {
                request
                    .post("/api/sla-policies")
                    .json(&json!({ "priority": priority, "first_response_minutes": 60,
                                   "resolution_minutes": 240, "max_wait_minutes": 60,
                                   "wait_limit_action": action, "escalate_to": to }))
                    .await
            }
        };
        policy("normal", json!("resolve"), Value::Null)
            .await
            .assert_status_ok();
        policy("high", json!("escalate"), json!(worker))
            .await
            .assert_status_ok();
        policy("low", json!("flag"), Value::Null)
            .await
            .assert_status_ok();

        // Refused: escalating without a worker, a worker without escalating, an unknown action,
        // an action with no limit to act on.
        for (action, to) in [
            (json!("escalate"), Value::Null),
            (json!("flag"), json!(worker)),
            (json!("delete"), Value::Null),
            (json!("escalate"), json!("contact:x")),
        ] {
            policy("urgent", action, to)
                .await
                .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        }
        request
            .post("/api/sla-policies")
            .json(&json!({ "priority": "urgent", "first_response_minutes": 15,
                           "resolution_minutes": 240, "wait_limit_action": "resolve" }))
            .await
            .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);

        let wait = |priority: &'static str| {
            let (request, ctx) = (&request, &ctx);
            async move {
                let made: Value = request
                    .post("/api/tickets")
                    .json(&json!({ "title": priority, "priority": priority }))
                    .await
                    .json();
                let pid = made["pid"].as_str().unwrap().to_string();
                request
                    .post(&format!("/api/tickets/{pid}/status"))
                    .json(&json!({ "to": "pending" }))
                    .await
                    .assert_status_ok();
                paused_for(contact_relationship_management::db::pool(ctx), &pid, 90).await;
                pid
            }
        };
        let (resolved, escalated, flagged) =
            (wait("normal").await, wait("high").await, wait("low").await);

        let swept: Value = request.post("/api/sla/sweep").await.json();
        assert_eq!(swept["new_wait_limits_exceeded"], 3, "{swept}");
        assert_eq!(swept["new_wait_limit_resolved"], 1, "{swept}");
        assert_eq!(swept["new_wait_limit_escalated"], 1, "{swept}");
        let ticket = |pid: String| {
            let request = &request;
            async move {
                let detail: Value = request.get(&format!("/api/tickets/{pid}")).await.json();
                detail["ticket"].clone()
            }
        };

        // Resolved: out of `pending`, the clock running again, nothing left flagged.
        let done = ticket(resolved).await;
        assert_eq!(done["status"], "resolved", "{done}");
        assert!(
            done["paused_at"].is_null() && done["resolved_at"].is_string(),
            "{done}"
        );
        // Escalated: still waiting, handed to the worker, flagged.
        let handed = ticket(escalated.clone()).await;
        assert_eq!(handed["status"], "pending", "{handed}");
        assert_eq!(handed["assignee_ref"], worker.as_str(), "{handed}");
        assert!(handed["wait_limit_exceeded_at"].is_string(), "{handed}");
        // The escalation is in the ticket's movement history, as the sweep's own move (CRM-T317).
        let history: Value = request
            .get(&format!("/api/tickets/{escalated}"))
            .await
            .json();
        let moves = history["movements"].as_array().unwrap();
        assert_eq!(moves.len(), 1, "{history}");
        assert_eq!(moves[0]["via"], "escalation");
        assert_eq!(moves[0]["to_ref"], worker.as_str());
        assert!(moves[0]["from_ref"].is_null());
        // Flagged only: as before.
        let only = ticket(flagged).await;
        assert_eq!(only["status"], "pending", "{only}");
        assert!(only["assignee_ref"].is_null(), "{only}");
        assert!(only["wait_limit_exceeded_at"].is_string(), "{only}");

        // Once: nothing more happens on the next sweep.
        let again: Value = request.post("/api/sla/sweep").await.json();
        assert_eq!(again["new_wait_limits_exceeded"], 0, "{again}");
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_policy_closes_a_ticket_left_resolved_for_its_days_and_no_other() {
    request::<App, _, _>(|request, ctx| async move {
        let policy = |priority: &'static str, days: Value| {
            let request = &request;
            async move {
                request
                    .post("/api/sla-policies")
                    .json(&json!({ "priority": priority, "first_response_minutes": 60,
                                   "resolution_minutes": 240, "auto_close_days": days }))
                    .await
            }
        };
        policy("normal", json!(7)).await.assert_status_ok();
        policy("low", Value::Null).await.assert_status_ok();
        for days in [json!(0), json!(366), json!(-1)] {
            policy("urgent", days)
                .await
                .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        }

        // A ticket resolved `ago` days ago, of the given priority.
        let resolved = |priority: &'static str, ago: i32| {
            let (request, ctx) = (&request, &ctx);
            async move {
                let made: Value = request
                    .post("/api/tickets")
                    .json(&json!({ "title": priority, "priority": priority }))
                    .await
                    .json();
                let pid = made["pid"].as_str().unwrap().to_string();
                request
                    .post(&format!("/api/tickets/{pid}/status"))
                    .json(&json!({ "to": "resolved" }))
                    .await
                    .assert_status_ok();
                sql(
                    contact_relationship_management::db::pool(ctx),
                    &format!(
                        "UPDATE tickets SET resolved_at = now() - interval '{ago} days' \
                         WHERE pid = $1::uuid"
                    ),
                    &pid,
                )
                .await;
                pid
            }
        };
        let (due, recent, no_days) = (
            resolved("normal", 8).await,
            resolved("normal", 6).await,
            resolved("low", 400).await,
        );
        // Reopened after the days passed: resolved again just now, so not due.
        let reopened = resolved("normal", 30).await;
        request
            .post(&format!("/api/tickets/{reopened}/status"))
            .json(&json!({ "to": "open" }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/tickets/{reopened}/status"))
            .json(&json!({ "to": "resolved" }))
            .await
            .assert_status_ok();

        let swept: Value = request.post("/api/sla/sweep").await.json();
        assert_eq!(swept["new_auto_closed"], 1, "{swept}");
        let status = |pid: String| {
            let request = &request;
            async move {
                let detail: Value = request.get(&format!("/api/tickets/{pid}")).await.json();
                detail["ticket"]["status"].clone()
            }
        };
        assert_eq!(status(due.clone()).await, "closed");
        assert_eq!(status(recent).await, "resolved", "six days is under seven");
        assert_eq!(status(no_days).await, "resolved", "no days, no closing");
        assert_eq!(
            status(reopened).await,
            "resolved",
            "the days count from the last resolve"
        );

        // The audit says it was the sweep, not a person.
        let audits: Value = request.get(&format!("/api/audits/{due}")).await.json();
        let closed = audits
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["action"] == "ticket_closed")
            .expect("closed audit row");
        assert_eq!(closed["snapshot"]["via"], "auto_close", "{closed}");

        // Once: a closed ticket is not closed again.
        let again: Value = request.post("/api/sla/sweep").await.json();
        assert_eq!(again["new_auto_closed"], 0, "{again}");
    })
    .await;
}

const INBOUND_SECRET: &str = "inbound-secret-0123456789abcdef-xyz";

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_reply_by_mail_resumes_the_ticket_it_names_when_it_comes_from_the_customer() {
    use contact_relationship_management::{clients, settings, webhook};
    settings::update(|s| s.webhook_secret = Some(INBOUND_SECRET.to_string()));
    request::<App, _, _>(|request, _ctx| async move {
        let person = super::a_person();
        clients::prime_email(&person, "ada@example.test");
        let contact: Value = request
            .post("/api/contacts")
            .json(&json!({ "person_ref": person, "display_name": "Ada" }))
            .await
            .json();
        let contact = contact["pid"].as_str().unwrap().to_string();
        let made = |with_contact: bool| {
            let (request, contact) = (&request, &contact);
            async move {
                let mut body = json!({ "title": "Printer", "priority": "normal" });
                if with_contact {
                    body["contact_pid"] = json!(contact);
                }
                let made: Value = request.post("/api/tickets").json(&body).await.json();
                let pid = made["pid"].as_str().unwrap().to_string();
                request
                    .post(&format!("/api/tickets/{pid}/status"))
                    .json(&json!({ "to": "pending" }))
                    .await
                    .assert_status_ok();
                let detail: Value = request.get(&format!("/api/tickets/{pid}")).await.json();
                (pid, detail["reference"].as_str().unwrap().to_string())
            }
        };
        let (pid, reference) = made(true).await;
        assert!(
            reference.starts_with("T-") && pid.starts_with(&reference[2..]),
            "{reference}"
        );

        let post = |from: &str, subject: &str, signed: bool| {
            let request = &request;
            let body = json!({ "from": from, "subject": subject, "text": "ignored" }).to_string();
            let timestamp = jiff::Timestamp::now().as_second().to_string();
            let signature = if signed {
                webhook::sign(INBOUND_SECRET, &timestamp, body.as_bytes())
            } else {
                "sha256=00".to_string()
            };
            async move {
                request
                    .post("/webhooks/inbound-email")
                    .add_header("x-crm-timestamp", timestamp)
                    .add_header("x-crm-signature", signature)
                    .add_header("content-type", "application/json")
                    .bytes(body.into())
                    .await
            }
        };
        let result = |from: &'static str, subject: String| {
            let post = &post;
            async move {
                let r = post(from, &subject, true).await;
                r.assert_status_ok();
                r.json::<Value>()["result"].as_str().unwrap().to_string()
            }
        };
        let status = |pid: String| {
            let request = &request;
            async move {
                let detail: Value = request.get(&format!("/api/tickets/{pid}")).await.json();
                detail["ticket"]["status"].as_str().unwrap().to_string()
            }
        };
        let subject = format!("Re: Printer [{reference}]");

        // Nothing resumes it: no reference, an unknown one, someone else's address.
        assert_eq!(
            result("ada@example.test", "Re: Printer".into()).await,
            "no_reference"
        );
        assert_eq!(
            result("ada@example.test", "Re: [T-ffffffff]".into()).await,
            "unknown_ticket"
        );
        assert_eq!(
            result("mallory@example.test", subject.clone()).await,
            "unverified_sender"
        );
        assert_eq!(status(pid.clone()).await, "pending");

        // The customer, with a display name and different case, resumes it once.
        assert_eq!(
            result("Ada Lovelace <ADA@example.test>", subject.clone()).await,
            "resumed"
        );
        assert_eq!(status(pid.clone()).await, "open");
        assert_eq!(
            result("ada@example.test", subject.clone()).await,
            "already_open"
        );
        let audits: Value = request.get(&format!("/api/audits/{pid}")).await.json();
        let via: Vec<&str> = audits
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["snapshot"]["via"].as_str())
            .collect();
        assert_eq!(via, ["inbound_mail"], "{audits}");

        // A reply does not reopen a resolved ticket.
        request
            .post(&format!("/api/tickets/{pid}/status"))
            .json(&json!({ "to": "resolved" }))
            .await
            .assert_status_ok();
        assert_eq!(result("ada@example.test", subject).await, "ignored");
        assert_eq!(status(pid).await, "resolved");

        // A ticket about nobody cannot be verified.
        let (other, other_reference) = made(false).await;
        assert_eq!(
            result("ada@example.test", format!("[{other_reference}]")).await,
            "unverified_sender"
        );
        assert_eq!(status(other).await, "pending");

        // Unsigned, badly signed, or with no secret configured: refused or hidden.
        post("ada@example.test", "x", false)
            .await
            .assert_status(axum::http::StatusCode::UNAUTHORIZED);
        request
            .post("/webhooks/inbound-email")
            .add_header("content-type", "application/json")
            .bytes("{}".into())
            .await
            .assert_status(axum::http::StatusCode::UNAUTHORIZED);
        settings::update(|s| s.webhook_secret = None);
        post("ada@example.test", "x", true)
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
    })
    .await;
}

/// CRM-T427: the sweep acts on a ticket as it is when its turn comes. One that stopped waiting while
/// the sweep ran (the customer answered, or another sweep resolved it) is left as it is, and the sweep
/// goes on to the next.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_sweep_leaves_a_ticket_that_stopped_waiting_meanwhile() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        request
            .post("/api/sla-policies")
            .json(&json!({ "priority": "normal", "first_response_minutes": 60,
                           "resolution_minutes": 240, "max_wait_minutes": 60,
                           "wait_limit_action": "resolve" }))
            .await
            .assert_status_ok();
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        for now_is in ["open", "resolved"] {
            let mut pids = Vec::new();
            for title in ["First", "Second"] {
                let made: Value = request
                    .post("/api/tickets")
                    .json(&json!({ "title": title, "priority": "normal" }))
                    .await
                    .json();
                let pid = made["pid"].as_str().unwrap().to_string();
                request
                    .post(&format!("/api/tickets/{pid}/status"))
                    .json(&json!({ "to": "pending" }))
                    .await
                    .assert_status_ok();
                paused_for(pool, &pid, 90).await;
                pids.push(pid);
            }
            let mut change = other.begin().await.unwrap();
            sqlx::query("UPDATE tickets SET status = $2, paused_at = NULL WHERE pid = $1::uuid")
                .bind(&pids[0])
                .bind(now_is)
                .execute(&mut *change)
                .await
                .unwrap();
            let sweep = async { request.post("/api/sla/sweep").await };
            let (swept, ()) = tokio::join!(sweep, super::commit_once_blocked(&other, change));
            assert_eq!(swept.status_code(), 200, "{now_is}: {}", swept.text());
            let swept: Value = swept.json();
            assert_eq!(swept["new_wait_limits_exceeded"], 1, "{now_is}: {swept}");
            assert_eq!(swept["new_wait_limit_resolved"], 1, "{now_is}: {swept}");
            let first: Value = request
                .get(&format!("/api/tickets/{}", pids[0]))
                .await
                .json();
            assert_eq!(first["ticket"]["status"], now_is, "{first}");
            let second: Value = request
                .get(&format!("/api/tickets/{}", pids[1]))
                .await
                .json();
            assert_eq!(second["ticket"]["status"], "resolved", "{second}");
        }
    })
    .await;
}

/// CRM-T427: one live policy per priority, so a deadline and the sweeps always read the same one.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_priority_has_one_policy() {
    request::<App, _, _>(|request, _ctx| async move {
        let policy = |minutes: i32| {
            request.post("/api/sla-policies").json(
                &json!({ "priority": "normal", "first_response_minutes": minutes,
                               "resolution_minutes": 240 }),
            )
        };
        policy(60).await.assert_status_ok();
        let second = policy(30).await;
        assert_eq!(second.status_code(), 422, "{}", second.text());
        assert!(second.text().contains("/priority"), "{}", second.text());
        let all: Value = request.get("/api/sla-policies").await.json();
        assert_eq!(all.as_array().unwrap().len(), 1, "{all}");
    })
    .await;
}

/// CRM-T438: a policy made with a wrong number is corrected in place, and can be removed. Only what
/// is sent changes, the result must still be a policy that could be made, and a ticket already
/// open keeps the deadline it was promised.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_policy_is_changed_or_removed_and_open_tickets_keep_their_deadlines() {
    request::<App, _, _>(|request, _ctx| async move {
        let made: Value = request
            .post("/api/sla-policies")
            .json(
                &json!({ "priority": "high", "first_response_minutes": 60, "resolution_minutes": 240,
                         "max_wait_minutes": 30, "wait_limit_action": "escalate",
                         "escalate_to": "worker:3f2c6b7e-0000-4000-8000-000000000001",
                         "auto_close_days": 7 }),
            )
            .await
            .json();
        let path = format!("/api/sla-policies/{}", made["pid"].as_str().unwrap());
        let open = || async {
            let made: Value = request
                .post("/api/tickets")
                .json(&json!({ "title": "Late", "priority": "high" }))
                .await
                .json();
            let read: Value = request
                .get(&format!("/api/tickets/{}", made["pid"].as_str().unwrap()))
                .await
                .json();
            read["ticket"].clone()
        };
        let minutes = |ticket: &Value| {
            let at = |name: &str| ticket[name].as_str().unwrap().parse::<jiff::Timestamp>().unwrap();
            at("resolution_due_at").duration_since(at("opened_at")).as_mins()
        };
        let before = open().await;
        assert_eq!(minutes(&before), 240, "{before}");

        // Only the members sent change.
        let changed = request
            .put(&path)
            .json(&json!({ "resolution_minutes": 480 }))
            .await;
        changed.assert_status_ok();
        let changed: Value = changed.json();
        assert_eq!(changed["resolution_minutes"], 480, "{changed}");
        assert_eq!(changed["first_response_minutes"], 60);
        assert_eq!(changed["auto_close_days"], 7);
        assert_eq!(changed["wait_limit_action"], "escalate");
        let kept: Value = request
            .get(&format!("/api/tickets/{}", before["pid"].as_str().unwrap()))
            .await
            .json();
        assert_eq!(minutes(&kept["ticket"]), 240, "an open ticket's deadline moved");
        assert_eq!(minutes(&open().await), 480);

        // Leaving `escalate` lets go of the person; `null` clears an optional member.
        let changed: Value = request
            .put(&path)
            .json(&json!({ "wait_limit_action": "flag", "auto_close_days": null }))
            .await
            .json();
        assert!(changed["escalate_to"].is_null(), "{changed}");
        assert!(changed["auto_close_days"].is_null(), "{changed}");
        assert_eq!(changed["max_wait_minutes"], 30);

        // What the change would leave must be a policy that could be made.
        for (body, names) in [
            (json!({ "first_response_minutes": 481 }), "first response"),
            (json!({ "resolution_minutes": 0 }), "positive"),
            (json!({ "wait_limit_action": "escalate" }), "/escalate_to"),
            (
                json!({ "wait_limit_action": "resolve", "max_wait_minutes": null }),
                "/wait_limit_action",
            ),
            (json!({ "auto_close_days": 366 }), "/auto_close_days"),
            (json!({ "priority": "low" }), ""),
            (json!({}), "nothing to change"),
        ] {
            let refused = request.put(&path).json(&body).await;
            assert_eq!(refused.status_code(), 422, "{body}: {}", refused.text());
            assert!(refused.text().contains(names), "{body}: {}", refused.text());
        }
        let all: Value = request.get("/api/sla-policies").await.json();
        assert_eq!(all[0]["first_response_minutes"], 60, "a refused change was kept");

        // The trail holds the numbers before and after, and not who it escalated to.
        let audits: Value = request
            .get(&format!("/api/audits/{}", made["pid"].as_str().unwrap()))
            .await
            .json();
        let text = audits.to_string();
        assert!(text.contains("\"resolution_minutes\":480"), "{audits}");
        assert!(!text.contains("3f2c6b7e"), "{audits}");

        // Removed, it promises nothing more, and the priority can have another policy.
        request.delete(&path).await.assert_status_ok();
        assert_eq!(request.delete(&path).await.status_code(), 404);
        let gone = request.put(&path).json(&json!({ "resolution_minutes": 9 }));
        assert_eq!(gone.await.status_code(), 404);
        assert!(open().await["resolution_due_at"].is_null());
        request
            .post("/api/sla-policies")
            .json(
                &json!({ "priority": "high", "first_response_minutes": 5, "resolution_minutes": 10 }),
            )
            .await
            .assert_status_ok();
    })
    .await;
}

/// CRM-T427: a database that already has two policies for one priority keeps the older, which its
/// tickets' deadlines came from, and soft-deletes the other.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_migration_keeps_the_oldest_policy_of_a_priority() {
    request::<App, _, _>(|_request, ctx| async move {
        let mut txn = contact_relationship_management::db::pool(&ctx)
            .begin()
            .await
            .unwrap();
        sqlx::raw_sql(
            "DROP INDEX sla_policies_live_priority_idx; \
             INSERT INTO sla_policies (pid, priority, first_response_minutes, resolution_minutes) \
             VALUES (gen_random_uuid(), 'normal', 1, 10), (gen_random_uuid(), 'normal', 2, 20), \
                    (gen_random_uuid(), 'high', 3, 30), (gen_random_uuid(), 'normal', 4, 40)",
        )
        .execute(&mut *txn)
        .await
        .unwrap();
        sqlx::raw_sql(include_str!(
            "../../migrations/20261222042701_one_policy_per_priority.sql"
        ))
        .execute(&mut *txn)
        .await
        .unwrap();
        let live: Vec<i32> = sqlx::query_scalar(
            "SELECT first_response_minutes FROM sla_policies WHERE deleted_at IS NULL \
             ORDER BY first_response_minutes",
        )
        .fetch_all(&mut *txn)
        .await
        .unwrap();
        assert_eq!(live, [1, 3]);
        txn.rollback().await.unwrap();
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn audit_450_resume_keeps_the_original_terms() {
    request::<App, _, _>(|request, ctx| async move {
        let db = contact_relationship_management::db::pool(&ctx);
        let new_ticket = || async {
            let row: Value = request
                .post("/api/tickets")
                .json(&json!({"title":"Waiting"}))
                .await
                .json();
            let id = row["pid"].as_str().unwrap();
            request
                .post(&format!("/api/tickets/{id}/status"))
                .json(&json!({"to":"pending"}))
                .await
                .assert_status_ok();
            paused_for(db, id, 10).await;
            id.to_owned()
        };
        let no_policy = new_ticket().await;
        let day = json!([{"start":"00:00","end":"24:00"}]);
        let cal:Value=request.post("/api/business-calendars").json(&json!({
            "name":"Open","timezone":"UTC","week":{"mon":day,"tue":day,"wed":day,"thu":day,"fri":day,"sat":day,"sun":day}
        })).await.json();
        let policy:Value=request.post("/api/sla-policies").json(&json!({
            "priority":"normal","first_response_minutes":30,"resolution_minutes":120,"calendar_pid":cal["pid"]
        })).await.json();
        let path = format!("/api/sla-policies/{}", policy["pid"].as_str().unwrap());
        let a = new_ticket().await;
        let b = new_ticket().await;
        let legacy = new_ticket().await;
        sql(
            db,
            "UPDATE tickets SET sla_terms=NULL WHERE pid=$1::uuid",
            &legacy,
        )
        .await;
        sql(
            db,
            "UPDATE tickets SET first_responded_at=opened_at WHERE pid=$1::uuid",
            &a,
        )
        .await;
        request.put(&format!("/api/business-calendars/{}",cal["pid"].as_str().unwrap()))
            .json(&json!({"name":"Open","timezone":"UTC","week":{"mon":[{"start":"09:00","end":"09:30"}]}}))
            .await.assert_status_ok();
        request
            .put(&path)
            .json(&json!({"resolution_minutes":45}))
            .await
            .assert_status_ok();
        for id in [&a, &b, &legacy, &no_policy] {
            if id == &b {
                request.delete(&path).await.assert_status_ok();
            }
            if id == &no_policy {
                request.post("/api/sla-policies").json(&json!({"priority":"normal","first_response_minutes":5,"resolution_minutes":10}))
                    .await.assert_status_ok();
            }
            let row: Value = request
                .post(&format!("/api/tickets/{id}/customer-reply"))
                .await
                .json();
            assert_eq!(row["status"], "open", "{row}");
            if id == &no_policy {
                assert!(row["resolution_due_at"].is_null());
            } else {
                let paused = row["resolution_paused_seconds"].as_i64().unwrap();
                assert!(paused >= 600, "{row}");
                assert_eq!(
                    seconds_between(&row["opened_at"], &row["resolution_due_at"]),
                    7200 + paused,
                    "{row}"
                );
                if id == &a {
                    assert_eq!(row["first_response_paused_seconds"], 0);
                    assert_eq!(
                        seconds_between(&row["opened_at"], &row["first_response_due_at"]),
                        1800
                    );
                }
            }
        }
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn audit_450_a_sweep_checks_priority_after_waiting() {
    request::<App, _, _>(|request, ctx| async move {
        let db = contact_relationship_management::db::pool(&ctx);
        let other = sqlx::PgPool::connect(
            &std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone()),
        )
        .await
        .unwrap();
        request
            .post("/api/sla-policies")
            .json(&json!({
                "priority":"normal","first_response_minutes":30,"resolution_minutes":120,
                "auto_close_days":1,"max_wait_minutes":1,"wait_limit_action":"resolve"
            }))
            .await
            .assert_status_ok();
        for status in ["pending", "resolved"] {
            let made: Value = request
                .post("/api/tickets")
                .json(&json!({"title":"Priority"}))
                .await
                .json();
            let pid = made["pid"].as_str().unwrap();
            request
                .post(&format!("/api/tickets/{pid}/status"))
                .json(&json!({"to":status}))
                .await
                .assert_status_ok();
            if status == "pending" {
                paused_for(db, pid, 10).await;
            } else {
                sql(
                    db,
                    "UPDATE tickets SET resolved_at=now()-interval '3 days' WHERE pid=$1::uuid",
                    pid,
                )
                .await;
            }
            let mut txn = other.begin().await.unwrap();
            sqlx::query("UPDATE tickets SET priority='high' WHERE pid=$1::uuid")
                .bind(pid)
                .execute(&mut *txn)
                .await
                .unwrap();
            let (response, ()) = tokio::join!(
                request.post("/api/sla/sweep"),
                super::commit_once_blocked(&other, txn)
            );
            let sweep: Value = response.json();
            assert_eq!(sweep["new_wait_limits_exceeded"], 0, "{sweep}");
            assert_eq!(sweep["new_auto_closed"], 0, "{sweep}");
            let ticket: Value = request.get(&format!("/api/tickets/{pid}")).await.json();
            assert_eq!(ticket["ticket"]["status"], status);
            assert!(ticket["ticket"]["wait_limit_exceeded_at"].is_null());
        }
    })
    .await;
}
