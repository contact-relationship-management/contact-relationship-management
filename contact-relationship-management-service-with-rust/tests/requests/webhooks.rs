//! Outbound webhooks (CRM-R28): registration, signing, retries, `410`, rotation and erasure.
//!
//! The network is a recording [`Sender`]; the address guard is unit-tested in
//! `rules::webhooks` and the real sender's refusal below.

use std::sync::Mutex;

use axa_test::prelude::*;
use axum::http::StatusCode;
use contact_relationship_management::app::App;
use contact_relationship_management::db;
use contact_relationship_management::rules::webhooks as rules;
use contact_relationship_management::time::Timestamp;
use contact_relationship_management::webhooks::{HttpSender, Outcome, Sender, run};
use jiff::SignedDuration;
use serde_json::{Value, json};
use serial_test::serial;
use uuid::Uuid;

use super::seed_contact;

/// One call the relay made.
struct Call {
    url: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Call {
    fn header(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map_or("", |(_, v)| v.as_str())
    }
}

/// Answers every call with `status` and keeps what it was sent.
struct Recorder {
    status: Mutex<u16>,
    calls: Mutex<Vec<Call>>,
}

impl Recorder {
    fn answering(status: u16) -> Self {
        Self {
            status: Mutex::new(status),
            calls: Mutex::new(Vec::new()),
        }
    }
    fn respond_with(&self, status: u16) {
        *self.status.lock().unwrap() = status;
    }
    fn calls(&self) -> std::sync::MutexGuard<'_, Vec<Call>> {
        self.calls.lock().unwrap()
    }
}

#[async_trait::async_trait]
impl Sender for Recorder {
    async fn post(&self, url: &str, headers: &[(&'static str, String)], body: String) -> Outcome {
        self.calls.lock().unwrap().push(Call {
            url: url.to_string(),
            headers: headers
                .iter()
                .map(|(n, v)| ((*n).to_string(), v.clone()))
                .collect(),
            body,
        });
        Outcome::Status(*self.status.lock().unwrap())
    }
}

/// Write an outbox row, as the `outbox` transport does with a mutation.
async fn emit(db: &sqlx::PgPool, entity: &str, kind: &str, pid: Uuid, at: Timestamp) -> Uuid {
    let event_id = Uuid::new_v4();
    sqlx::query("INSERT INTO event_outbox (event_id, entity, entity_pid, kind, occurred_at, schema_version, payload) \
         VALUES ($1, $2, $3, $4, $5, 1, $6)").bind(event_id).bind(entity).bind(pid).bind(kind).bind(at).bind(json!({ "name": "Private Person Name", "data": { "email": "private@example.test" } })).execute(db)
    .await
    .unwrap();
    event_id
}

macro_rules! subscribe {
    ($request:expr, $events:expr) => {
        async {
            let r = $request
                .post("/api/webhook-subscriptions")
                .json(&json!({ "url": "https://hooks.example.com/crm", "events": $events }))
                .await;
            r.assert_status_ok();
            r.json::<Value>()
        }
    };
}

macro_rules! log {
    ($request:expr, $pid:expr) => {
        async {
            let rows: Vec<Value> = $request
                .get(&format!("/api/webhook-subscriptions/{}/deliveries", $pid))
                .await
                .json();
            rows
        }
    };
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_subscription_is_registered_listed_without_its_secret_and_refused_when_unsafe() {
    request::<App, _, _>(|request, _ctx| async move {
        let made = subscribe!(request, ["contact.*", "deal.won"]).await;
        let secret = made["secret"].as_str().unwrap();
        assert!(secret.starts_with("whsec_"));
        let listed: Vec<Value> = request.get("/api/webhook-subscriptions").await.json();
        let ours = listed.iter().find(|s| s["pid"] == made["pid"]).unwrap();
        assert_eq!(ours["events"], json!(["contact.*", "deal.won"]));
        assert_eq!(ours["enabled"], true);
        assert!(
            !ours.to_string().contains(secret),
            "the secret is shown once"
        );

        for (url, events, pointer) in [
            ("http://hooks.example.com/", json!(["*"]), "/url"),
            ("https://127.0.0.1/", json!(["*"]), "/url"),
            ("https://169.254.169.254/latest", json!(["*"]), "/url"),
            ("https://localhost/", json!(["*"]), "/url"),
            ("https://user:pw@hooks.example.com/", json!(["*"]), "/url"),
            ("https://hooks.example.com/", json!([]), "/events"),
            (
                "https://hooks.example.com/",
                json!(["not a pattern"]),
                "/events",
            ),
        ] {
            let r = request
                .post("/api/webhook-subscriptions")
                .json(&json!({ "url": url, "events": events }))
                .await;
            r.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
            let body: Value = r.json();
            assert_eq!(
                body["errors"][0]["pointer"], pointer,
                "{url} {events}: {body}"
            );
        }
        request
            .post("/api/webhook-subscriptions")
            .json(&json!({ "url": "https://hooks.example.com/", "events": ["*"], "extra": 1 }))
            .await
            .assert_status(StatusCode::UNPROCESSABLE_ENTITY);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn unreadable_events_are_visible_and_repair_fans_out_once() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        let _ = subscribe!(request, ["contact.*"]).await;
        let now = contact_relationship_management::clock::now();
        emit(pool, "contact", "created", Uuid::new_v4(), now).await;
        assert!(
            contact_relationship_management::models::event_outbox::Model::recent(pool, 1)
                .await
                .is_err()
        );
        let sender = Recorder::answering(200);
        sqlx::query("UPDATE webhook_subscriptions SET events = '[1]'")
            .execute(pool)
            .await
            .unwrap();
        assert!(run(pool, &sender, now).await.is_err());
        sqlx::query("UPDATE webhook_subscriptions SET events = '[\"contact.*\"]'")
            .execute(pool)
            .await
            .unwrap();
        assert_eq!(run(pool, &sender, now).await.unwrap().delivered, 1);
        assert_eq!(run(pool, &sender, now).await.unwrap().deliveries_created, 0);
        assert_eq!(sender.calls().len(), 1);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn a_matching_event_is_sent_signed_once_with_ids_and_no_contact_values() {
    request::<App, _, _>(|request, ctx| async move {
        let made = subscribe!(request, ["contact.*"]).await;
        let (pid, secret) = (
            made["pid"].as_str().unwrap(),
            made["secret"].as_str().unwrap(),
        );
        let contact = Uuid::new_v4();
        let event = emit(
            contact_relationship_management::db::pool(&ctx),
            "contact",
            "created",
            contact,
            contact_relationship_management::clock::now(),
        )
        .await;
        emit(
            contact_relationship_management::db::pool(&ctx),
            "deal",
            "opened",
            Uuid::new_v4(),
            contact_relationship_management::clock::now(),
        )
        .await;

        let recorder = Recorder::answering(200);
        let now = contact_relationship_management::clock::now();
        let report = run(db::pool(&ctx), &recorder, now).await.unwrap();
        assert_eq!(
            (report.deliveries_created, report.delivered),
            (1, 1),
            "{report:?}"
        );

        {
            let calls = recorder.calls();
            assert_eq!(calls.len(), 1, "the deal event is not wanted");
            let call = &calls[0];
            assert_eq!(call.url, "https://hooks.example.com/crm");
            assert_eq!(call.header("webhook-id"), event.to_string());
            let timestamp: i64 = call.header("webhook-timestamp").parse().unwrap();
            assert!(
                (now.as_second()..=contact_relationship_management::clock::now().as_second())
                    .contains(&timestamp)
            );
            let expected = rules::sign(secret, &event.to_string(), timestamp, &call.body).unwrap();
            assert_eq!(call.header("webhook-signature"), expected);
            let body: Value = serde_json::from_str(&call.body).unwrap();
            assert_eq!(body["type"], "contact.created");
            assert_eq!(body["data"]["pid"], contact.to_string());
            assert!(
                !call.body.contains("Private Person Name")
                    && !call.body.contains("private@example"),
                "no contact value in the body: {}",
                call.body
            );
        }

        // Nothing is sent twice, however often the relay runs.
        let again = run(
            db::pool(&ctx),
            &recorder,
            now + SignedDuration::from_mins(10),
        )
        .await
        .unwrap();
        assert_eq!((again.deliveries_created, again.attempted), (0, 0));
        let rows = log!(request, pid).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["status"], "delivered");
        assert_eq!(rows[0]["attempts"], 1);
        assert_eq!(rows[0]["last_status"], 200);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_subscription_does_not_hear_what_happened_before_it_existed() {
    request::<App, _, _>(|request, ctx| async move {
        emit(
            contact_relationship_management::db::pool(&ctx),
            "contact",
            "created",
            Uuid::new_v4(),
            contact_relationship_management::clock::now() - SignedDuration::from_hours(1),
        )
        .await;
        let made = subscribe!(request, ["*"]).await;
        let recorder = Recorder::answering(200);
        let report = run(
            db::pool(&ctx),
            &recorder,
            contact_relationship_management::clock::now(),
        )
        .await
        .unwrap();
        assert_eq!(report.deliveries_created, 0);
        assert!(
            log!(request, made["pid"].as_str().unwrap())
                .await
                .is_empty()
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_failing_receiver_is_retried_with_backoff_and_then_the_delivery_is_dead() {
    request::<App, _, _>(|request, ctx| async move {
        let made = subscribe!(request, ["*"]).await;
        let pid = made["pid"].as_str().unwrap();
        emit(
            contact_relationship_management::db::pool(&ctx),
            "lead",
            "lead_captured",
            Uuid::new_v4(),
            contact_relationship_management::clock::now(),
        )
        .await;
        let recorder = Recorder::answering(500);
        let start = contact_relationship_management::clock::now();

        let first = run(db::pool(&ctx), &recorder, start).await.unwrap();
        assert_eq!((first.attempted, first.retrying), (1, 1));
        // Too soon: the first retry waits 30 seconds.
        let soon = run(
            db::pool(&ctx),
            &recorder,
            start + SignedDuration::from_secs(10),
        )
        .await
        .unwrap();
        assert_eq!(soon.attempted, 0);
        let rows = log!(request, pid).await;
        assert_eq!(rows[0]["status"], "pending");
        assert_eq!(rows[0]["last_status"], 500);
        assert_eq!(rows[0]["last_error"], "the receiver answered 500");

        // Seven more attempts, each after the previous wait, then dead.
        for n in 1..8 {
            let r = run(
                db::pool(&ctx),
                &recorder,
                start + contact_relationship_management::time::test_operators::test_days(2 * n),
            )
            .await
            .unwrap();
            assert_eq!(r.attempted, 1, "attempt {}", n + 1);
        }
        let rows = log!(request, pid).await;
        assert_eq!(rows[0]["status"], "dead");
        assert_eq!(rows[0]["attempts"], 8);
        let after = run(
            db::pool(&ctx),
            &recorder,
            start + contact_relationship_management::time::test_operators::test_days(30),
        )
        .await
        .unwrap();
        assert_eq!(after.attempted, 0, "a dead delivery is not tried again");
        assert_eq!(recorder.calls().len(), 8);

        // A receiver that recovers gets the next one.
        recorder.respond_with(200);
        emit(
            contact_relationship_management::db::pool(&ctx),
            "lead",
            "lead_captured",
            Uuid::new_v4(),
            contact_relationship_management::clock::now(),
        )
        .await;
        let ok = run(
            db::pool(&ctx),
            &recorder,
            contact_relationship_management::clock::now()
                + contact_relationship_management::time::test_operators::test_days(31),
        )
        .await
        .unwrap();
        assert_eq!(ok.delivered, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_410_disables_the_subscription_cancels_what_is_queued_and_is_audited() {
    request::<App, _, _>(|request, ctx| async move {
        let made = subscribe!(request, ["*"]).await;
        let pid = made["pid"].as_str().unwrap();
        for _ in 0..3 {
            emit(
                contact_relationship_management::db::pool(&ctx),
                "contact",
                "created",
                Uuid::new_v4(),
                contact_relationship_management::clock::now(),
            )
            .await;
        }
        let recorder = Recorder::answering(410);
        let report = run(
            db::pool(&ctx),
            &recorder,
            contact_relationship_management::clock::now(),
        )
        .await
        .unwrap();
        assert_eq!(
            (report.attempted, report.subscriptions_disabled),
            (1, 1),
            "{report:?}"
        );
        let listed: Vec<Value> = request.get("/api/webhook-subscriptions").await.json();
        let ours = listed.iter().find(|s| s["pid"] == pid).unwrap();
        assert_eq!(ours["enabled"], false);
        assert_eq!(ours["disabled_reason"], "the receiver answered 410 Gone");
        let rows = log!(request, pid).await;
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r["status"] == "cancelled"), "{rows:?}");
        let later = run(
            db::pool(&ctx),
            &recorder,
            contact_relationship_management::clock::now()
                + contact_relationship_management::time::test_operators::test_days(1),
        )
        .await
        .unwrap();
        assert_eq!(later.attempted, 0);
        let audits: Value = request.get(&format!("/api/audits/{pid}")).await.json();
        assert!(
            audits
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["action"] == "webhook_subscription_disabled"),
            "{audits}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_rotated_secret_signs_beside_the_old_one_for_a_day() {
    request::<App, _, _>(|request, ctx| async move {
        let made = subscribe!(request, ["*"]).await;
        let (pid, old) = (
            made["pid"].as_str().unwrap(),
            made["secret"].as_str().unwrap().to_string(),
        );
        let rotated: Value = {
            let r = request
                .post(&format!("/api/webhook-subscriptions/{pid}/rotate-secret"))
                .await;
            r.assert_status_ok();
            r.json()
        };
        let new = rotated["secret"].as_str().unwrap().to_string();
        assert_ne!(new, old);

        let recorder = Recorder::answering(200);
        let event = emit(
            contact_relationship_management::db::pool(&ctx),
            "contact",
            "created",
            Uuid::new_v4(),
            contact_relationship_management::clock::now(),
        )
        .await;
        run(
            db::pool(&ctx),
            &recorder,
            contact_relationship_management::clock::now(),
        )
        .await
        .unwrap();
        {
            let calls = recorder.calls();
            let header = calls[0].header("webhook-signature");
            let ts: i64 = calls[0].header("webhook-timestamp").parse().unwrap();
            let id = event.to_string();
            let signatures: Vec<&str> = header.split(' ').collect();
            assert_eq!(signatures.len(), 2, "{header}");
            assert!(
                signatures.contains(&rules::sign(&new, &id, ts, &calls[0].body).unwrap().as_str())
            );
            assert!(
                signatures.contains(&rules::sign(&old, &id, ts, &calls[0].body).unwrap().as_str())
            );
        }

        // Two days on, only the new secret signs.
        let event = emit(
            contact_relationship_management::db::pool(&ctx),
            "contact",
            "created",
            Uuid::new_v4(),
            contact_relationship_management::clock::now(),
        )
        .await;
        run(
            db::pool(&ctx),
            &recorder,
            contact_relationship_management::clock::now()
                + contact_relationship_management::time::test_operators::test_days(2),
        )
        .await
        .unwrap();
        {
            let calls = recorder.calls();
            let header = calls[1].header("webhook-signature");
            assert_eq!(header.split(' ').count(), 1, "{header}");
            let ts: i64 = calls[1].header("webhook-timestamp").parse().unwrap();
            assert_eq!(
                header,
                rules::sign(&new, &event.to_string(), ts, &calls[1].body).unwrap()
            );
        }

        request
            .post(&format!(
                "/api/webhook-subscriptions/{}/rotate-secret",
                Uuid::new_v4()
            ))
            .await
            .assert_status(StatusCode::NOT_FOUND);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn erasing_a_contact_cancels_its_queued_deliveries() {
    request::<App, _, _>(|request, ctx| async move {
        let made = subscribe!(request, ["*"]).await;
        let pid = made["pid"].as_str().unwrap();
        let contact = seed_contact!(&request, "Erase Hook").await;
        let other = Uuid::new_v4();
        emit(
            contact_relationship_management::db::pool(&ctx),
            "contact",
            "created",
            contact.parse().unwrap(),
            contact_relationship_management::clock::now(),
        )
        .await;
        emit(
            contact_relationship_management::db::pool(&ctx),
            "contact",
            "created",
            other,
            contact_relationship_management::clock::now(),
        )
        .await;
        let recorder = Recorder::answering(500);
        let start = contact_relationship_management::clock::now();
        let first = run(db::pool(&ctx), &recorder, start).await.unwrap();
        assert_eq!(first.retrying, 2);

        request
            .post(&format!("/api/contacts/{contact}/erase"))
            .await
            .assert_status_ok();

        let later = run(
            db::pool(&ctx),
            &recorder,
            start + contact_relationship_management::time::test_operators::test_days(1),
        )
        .await
        .unwrap();
        assert_eq!(
            later.attempted, 1,
            "only the other contact's delivery is still queued"
        );
        let rows = log!(request, pid).await;
        let erased = rows.iter().find(|r| r["entity_pid"] == contact).unwrap();
        assert_eq!(erased["status"], "cancelled");
        assert_eq!(erased["last_error"], "contact erased");
        let kept = rows
            .iter()
            .find(|r| r["entity_pid"] == other.to_string())
            .unwrap();
        assert_eq!(kept["status"], "pending");
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_removed_subscription_sends_nothing_more_and_keeps_its_log() {
    request::<App, _, _>(|request, ctx| async move {
        let made = subscribe!(request, ["*"]).await;
        let pid = made["pid"].as_str().unwrap();
        emit(
            contact_relationship_management::db::pool(&ctx),
            "contact",
            "created",
            Uuid::new_v4(),
            contact_relationship_management::clock::now(),
        )
        .await;
        let recorder = Recorder::answering(500);
        run(
            db::pool(&ctx),
            &recorder,
            contact_relationship_management::clock::now(),
        )
        .await
        .unwrap();

        let removed: Value = request
            .delete(&format!("/api/webhook-subscriptions/{pid}"))
            .await
            .json();
        assert_eq!(removed["deliveries_cancelled"], 1);
        emit(
            contact_relationship_management::db::pool(&ctx),
            "contact",
            "created",
            Uuid::new_v4(),
            contact_relationship_management::clock::now(),
        )
        .await;
        let report = run(
            db::pool(&ctx),
            &recorder,
            contact_relationship_management::clock::now()
                + contact_relationship_management::time::test_operators::test_days(1),
        )
        .await
        .unwrap();
        assert_eq!((report.deliveries_created, report.attempted), (0, 0));
        let rows = log!(request, pid).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["status"], "cancelled");
        request
            .delete(&format!("/api/webhook-subscriptions/{}", Uuid::new_v4()))
            .await
            .assert_status(StatusCode::NOT_FOUND);
        let audits: Value = request.get(&format!("/api/audits/{pid}")).await.json();
        let actions: Vec<&str> = audits
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["action"].as_str())
            .collect();
        assert!(
            actions.contains(&"webhook_subscription_created")
                && actions.contains(&"webhook_subscription_removed")
        );
        assert!(
            !audits.to_string().contains("hooks.example.com"),
            "the address is not audited"
        );
    })
    .await;
}

#[tokio::test]
async fn the_real_sender_refuses_an_address_inside_the_network_before_connecting() {
    for url in [
        "https://127.0.0.1/hook",
        "https://169.254.169.254/latest/meta-data",
        "https://[::1]/hook",
        "https://localhost/hook",
        "http://hooks.example.com/",
    ] {
        let outcome = HttpSender.post(url, &[], "{}".into()).await;
        assert!(matches!(outcome, Outcome::Failed(_)), "{url}: {outcome:?}");
    }
}

#[tokio::test]
async fn a_name_that_resolves_to_a_private_address_is_refused() {
    // `localhost` is refused by name; a name the resolver maps to loopback must be refused by
    // its answer. Use the system resolver's own mapping of a numeric host.
    let refused =
        contact_relationship_management::webhooks::public_addresses("127.0.0.1", 443).await;
    assert!(refused.is_err());
}

#[tokio::test]
async fn a_public_address_is_accepted_and_a_name_that_does_not_resolve_is_refused() {
    let found = contact_relationship_management::webhooks::public_addresses("8.8.8.8", 443)
        .await
        .expect("a public address");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].to_string(), "8.8.8.8:443");
    // `.invalid` never resolves (RFC 6761).
    let refused =
        contact_relationship_management::webhooks::public_addresses("hooks.example.invalid", 443)
            .await;
    assert_eq!(refused, Err("the name did not resolve".to_string()));
}

/// A subscription whose signing secret cannot be opened (its key is gone from the ring, or the
/// stored value is damaged) never sends an unsigned delivery: the delivery is dead, with why.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_subscription_whose_secret_cannot_be_opened_sends_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let made = subscribe!(request, ["contact.*"]).await;
        let pid = made["pid"].as_str().unwrap();
        sqlx::query(
            "UPDATE webhook_subscriptions SET secret = 'not a sealed value' WHERE pid = $1::uuid",
        )
        .bind(pid)
        .execute(db::pool(&ctx))
        .await
        .unwrap();
        emit(
            db::pool(&ctx),
            "contact",
            "created",
            Uuid::new_v4(),
            contact_relationship_management::clock::now(),
        )
        .await;
        let recorder = Recorder::answering(200);
        let report = run(
            db::pool(&ctx),
            &recorder,
            contact_relationship_management::clock::now(),
        )
        .await
        .unwrap();
        assert!(recorder.calls().is_empty(), "an unsigned delivery was sent");
        assert_eq!((report.delivered, report.dead), (0, 1), "{report:?}");
        let rows = log!(request, pid).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["status"], "dead", "{rows:?}");
        assert_eq!(
            rows[0]["last_error"], "no usable signing secret",
            "{rows:?}"
        );
    })
    .await;
}

/// A first run whose receiver is slow: while it waits, a second run, after the claim has lapsed,
/// delivers everything; then the first gets its failure.
struct Overtaken {
    db: sqlx::PgPool,
    later: Timestamp,
    second: Recorder,
    first_calls: Mutex<u32>,
}

#[async_trait::async_trait]
impl Sender for Overtaken {
    async fn post(
        &self,
        _url: &str,
        _headers: &[(&'static str, String)],
        _body: String,
    ) -> Outcome {
        *self.first_calls.lock().unwrap() += 1;
        run(&self.db, &self.second, self.later).await.unwrap();
        Outcome::Status(500)
    }
}

/// CRM-T343: a run that another has overtaken neither writes its failure over the delivery nor
/// sends what the other already sent.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_stale_relay_run_does_not_undo_or_repeat_a_newer_ones_delivery() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        let made = subscribe!(request, ["contact.*"]).await;
        let now = Timestamp::now()
            .checked_add(SignedDuration::from_secs(1))
            .unwrap();
        for _ in 0..2 {
            emit(pool, "contact", "created", Uuid::new_v4(), now).await;
        }
        let first = Overtaken {
            db: pool.clone(),
            later: now.checked_add(SignedDuration::from_secs(600)).unwrap(),
            second: Recorder::answering(204),
            first_calls: Mutex::new(0),
        };
        run(pool, &first, now).await.unwrap();

        assert_eq!(
            *first.first_calls.lock().unwrap(),
            1,
            "the other is not sent again"
        );
        assert_eq!(first.second.calls().len(), 2);
        let rows = log!(request, made["pid"].as_str().unwrap()).await;
        assert_eq!(rows.len(), 2);
        for row in rows {
            assert_eq!(row["status"], "delivered", "{row}");
            assert_eq!(row["last_status"], 204, "{row}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn publication_acknowledgement_and_pending_webhooks_control_retention() {
    use contact_relationship_management::audit_stream::Target;
    use contact_relationship_management::streaming::EventTransport;
    use contact_relationship_management::tasks::publish_events::publish;
    let _scope = crate::scoped_auth::scoped(|s| s.event_transport = EventTransport::Outbox);
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        let _ = subscribe!(request, ["contact.*"]).await;
        let contact = seed_contact!(&request, "Private Person Name").await;
        let pid = Uuid::parse_str(&contact).unwrap();
        let target = Target::new("https://events.example.org/stream", None).unwrap();
        let receiver = Recorder::answering(503);
        assert!(publish(pool, &receiver, &target).await.is_err());
        let count = |published: bool| async move {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM event_outbox WHERE entity_pid = $1 AND (published_at IS NOT NULL) = $2")
                .bind(pid).bind(published).fetch_one(pool).await.unwrap()
        };
        assert!(count(false).await > 0);
        receiver.respond_with(204);
        assert!(publish(pool, &receiver, &target).await.unwrap() > 0);
        assert_eq!(count(false).await, 0);
        assert_eq!(publish(pool, &receiver, &target).await.unwrap(), 0);
        {
            let calls = receiver.calls();
            assert_eq!(calls.len(), 2);
            assert_eq!(calls[0].body, calls[1].body);
            assert!(calls[0].body.contains(&contact));
            assert!(!calls[0].body.contains("Private Person Name"));
        }
        let hooks = Recorder::answering(500);
        let now = contact_relationship_management::clock::now();
        assert!(run(pool, &hooks, now).await.unwrap().retrying > 0);
        sqlx::query("UPDATE event_outbox SET published_at = now() - interval '800 days' WHERE entity_pid = $1")
            .bind(pid).execute(pool).await.unwrap();
        request.post("/api/retention/sweep").await.assert_status_ok();
        assert!(count(true).await > 0);
        hooks.respond_with(200);
        assert!(run(pool, &hooks, now + SignedDuration::from_hours(1)).await.unwrap().delivered > 0);
        request.post("/api/retention/sweep").await.assert_status_ok();
        assert_eq!(count(true).await, 0);
    }).await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn slow_receivers_get_fresh_signatures_and_the_full_retry_delay() {
    use contact_relationship_management::webhooks::run_with_clock;

    struct Slow {
        recorder: Recorder,
        time: Mutex<Timestamp>,
    }
    #[async_trait::async_trait]
    impl Sender for Slow {
        async fn post(
            &self,
            url: &str,
            headers: &[(&'static str, String)],
            body: String,
        ) -> Outcome {
            {
                let mut time = self.time.lock().unwrap();
                *time += SignedDuration::from_secs(2);
            }
            self.recorder.post(url, headers, body).await
        }
    }
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        let _ = subscribe!(request, ["contact.*"]).await;
        let now = contact_relationship_management::clock::now();
        for _ in 0..2 {
            emit(pool, "contact", "created", Uuid::new_v4(), now).await;
        }
        let sender = Slow {
            recorder: Recorder::answering(500),
            time: Mutex::new(now),
        };
        let clock = || *sender.time.lock().unwrap();
        let report = run_with_clock(pool, &sender, now, &clock).await.unwrap();
        assert_eq!(report.retrying, 2);
        {
            let calls = sender.recorder.calls();
            let stamp = |i: usize| calls[i].header("webhook-timestamp").parse::<i64>().unwrap();
            assert_eq!(stamp(0), now.as_second());
            assert_eq!(stamp(1), (now + SignedDuration::from_secs(2)).as_second());
        }
        let retries: Vec<Timestamp> = sqlx::query_scalar(
            "SELECT next_attempt_at FROM webhook_deliveries ORDER BY next_attempt_at",
        )
        .fetch_all(pool)
        .await
        .unwrap();
        assert_eq!(retries.len(), 2);
        for (retry, seconds) in retries.iter().zip([32, 34]) {
            assert_eq!(
                retry.as_second(),
                (now + SignedDuration::from_secs(seconds)).as_second()
            );
        }
    })
    .await;
}

/// A blocked subscription cannot reserve the whole batch or delay the first healthy send.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn a_slow_subscription_leaves_other_receivers_and_unstarted_deliveries_available() {
    struct Delayed {
        time: Mutex<Timestamp>,
        healthy: tokio::sync::Notify,
        waiting: std::sync::atomic::AtomicBool,
    }
    #[async_trait::async_trait]
    impl Sender for Delayed {
        async fn post(&self, url: &str, _: &[(&'static str, String)], _: String) -> Outcome {
            use std::sync::atomic::Ordering::SeqCst;
            if url.ends_with("/healthy") {
                self.healthy.notify_one();
                return Outcome::Status(204);
            }
            assert!(
                !self.waiting.swap(true, SeqCst),
                "concurrent sends to one subscription"
            );
            // The healthy receiver must run before this first wait ends.
            self.healthy.notified().await;
            self.healthy.notify_one();
            *self.time.lock().unwrap() += SignedDuration::from_secs(10);
            self.waiting.store(false, SeqCst);
            Outcome::Failed("timed out".into())
        }
    }
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        let _ = subscribe!(request, ["contact.*"]).await;
        request
            .post("/api/webhook-subscriptions")
            .json(&json!({"url":"https://hooks.example.com/healthy", "events":["deal.won"]}))
            .await
            .assert_status_ok();
        let now = contact_relationship_management::clock::now();
        for _ in 0..6 {
            emit(pool, "contact", "created", Uuid::new_v4(), now).await;
        }
        emit(pool, "deal", "won", Uuid::new_v4(), now).await;
        let sender = Delayed {
            time: Mutex::new(now),
            healthy: tokio::sync::Notify::new(),
            waiting: std::sync::atomic::AtomicBool::new(false),
        };
        let clock = || *sender.time.lock().unwrap();
        let report =
            contact_relationship_management::webhooks::run_with_clock(pool, &sender, now, &clock)
                .await
                .unwrap();
        assert_eq!((report.deliveries_created, report.attempted), (7, 5));
        assert_eq!((report.delivered, report.retrying), (1, 4));
        let next = run(pool, &Recorder::answering(204), now).await.unwrap();
        assert_eq!((next.attempted, next.delivered), (2, 2));
    })
    .await;
}

/// Removal has disabled the subscription but has not committed when the relay starts.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn fan_out_waits_for_subscription_removal_and_leaves_nothing_pending() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        let _ = subscribe!(request, ["contact.*"]).await;
        let now = contact_relationship_management::clock::now();
        emit(pool, "contact", "created", Uuid::new_v4(), now).await;
        let other = sqlx::PgPool::connect(
            &std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone()),
        ).await.unwrap();
        let mut txn = other.begin().await.unwrap();
        sqlx::query("UPDATE webhook_subscriptions SET enabled = FALSE, disabled_at = now(), disabled_reason = 'removed'")
            .execute(&mut *txn).await.unwrap();
        let recorder = Recorder::answering(204);
        let (result, ()) = tokio::join!(
            run(pool, &recorder, now),
            super::commit_once_blocked(&other, txn),
        );
        let report = result.unwrap();
        assert_eq!((report.events_fanned_out, report.deliveries_created), (1, 0));
        assert!(recorder.calls().is_empty());
        let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM webhook_deliveries WHERE status='pending'")
            .fetch_one(pool).await.unwrap();
        assert_eq!(pending, 0);
    }).await;
}

/// CRM-T510: a stored subscription that cannot be read stops new fan-out, not the deliveries
/// already queued for the others.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn queued_deliveries_are_sent_while_a_stored_subscription_cannot_be_read() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        subscribe!(request, ["contact.*"]).await;
        let now = contact_relationship_management::clock::now();
        emit(pool, "contact", "created", Uuid::new_v4(), now).await;
        // The first attempt fails, so the delivery is queued.
        let failing = Recorder::answering(500);
        assert_eq!(run(pool, &failing, now).await.unwrap().retrying, 1);
        subscribe!(request, ["deal.*"]).await;
        sqlx::query(
            "UPDATE webhook_subscriptions SET events = '[1]' \
             WHERE id = (SELECT max(id) FROM webhook_subscriptions)",
        )
        .execute(pool)
        .await
        .unwrap();
        emit(pool, "contact", "created", Uuid::new_v4(), now).await;
        let later = now
            .checked_add(jiff::SignedDuration::from_hours(48))
            .unwrap();
        let sender = Recorder::answering(200);
        assert!(run(pool, &sender, later).await.is_err(), "still reported");
        assert_eq!(sender.calls().len(), 1, "the queued delivery is sent");
    })
    .await;
}
