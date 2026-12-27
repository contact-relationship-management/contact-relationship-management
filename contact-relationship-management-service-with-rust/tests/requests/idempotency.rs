//! Idempotency keys (CRM-T52): a retried `POST` with the same
//! `Idempotency-Key` replays the first response instead of creating a second
//! record; a reused key with different content, a bad key, and a failed first
//! attempt each behave as documented.

use axa_test::prelude::*;
use contact_relationship_management::{app::App, db, idempotency_store};
use serde_json::{Value, json};
use serial_test::serial;

use super::a_person;

fn contact(name: &str, person: &str) -> Value {
    json!({ "person_ref": person, "display_name": name })
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_retry_replays_the_first_response() {
    request::<App, _, _>(|request, _ctx| async move {
        let person = a_person();
        let key = format!("retry-{}", uuid::Uuid::new_v4());
        let first = request
            .post("/api/contacts")
            .add_header("idempotency-key", key.clone())
            .json(&contact("Idem One", &person))
            .await;
        first.assert_status_ok();
        assert!(first.headers().get("idempotent-replayed").is_none());
        let first: Value = first.json();

        let second = request
            .post("/api/contacts")
            .add_header("idempotency-key", key.clone())
            .json(&contact("Idem One", &person))
            .await;
        second.assert_status_ok();
        assert_eq!(second.headers().get("idempotent-replayed").unwrap(), "true");
        let second: Value = second.json();
        assert_eq!(first["pid"], second["pid"], "same record, not a new one");

        let all: Value = request.get("/api/contacts").await.json();
        let named = all
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["display_name"] == "Idem One")
            .count();
        assert_eq!(named, 1, "the retry must not create a second contact");
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn without_a_key_nothing_changes() {
    request::<App, _, _>(|request, _ctx| async move {
        for _ in 0..2 {
            request
                .post("/api/contacts")
                .json(&contact("No Key", &a_person()))
                .await
                .assert_status_ok();
        }
        let all: Value = request.get("/api/contacts").await.json();
        let named = all
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["display_name"] == "No Key")
            .count();
        assert_eq!(named, 2);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_reused_key_with_different_content_and_bad_keys_are_refused() {
    request::<App, _, _>(|request, _ctx| async move {
        let key = format!("reuse-{}", uuid::Uuid::new_v4());
        request
            .post("/api/contacts")
            .add_header("idempotency-key", key.clone())
            .json(&contact("Original", &a_person()))
            .await
            .assert_status_ok();
        let clash = request
            .post("/api/contacts")
            .add_header("idempotency-key", key)
            .json(&contact("Different", &a_person()))
            .await;
        assert_eq!(clash.status_code(), 422);

        for bad in ["has space", &"x".repeat(256)] {
            let refused = request
                .post("/api/contacts")
                .add_header("idempotency-key", bad.to_string())
                .json(&contact("Bad Key", &a_person()))
                .await;
            assert_eq!(refused.status_code(), 422, "{bad}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_failed_first_attempt_is_forgotten_so_the_retry_runs() {
    request::<App, _, _>(|request, _ctx| async move {
        let key = format!("failed-{}", uuid::Uuid::new_v4());
        // Invalid (no display name): refused, and the key must not stick.
        let bad = request
            .post("/api/contacts")
            .add_header("idempotency-key", key.clone())
            .json(&json!({ "person_ref": a_person(), "display_name": "" }))
            .await;
        assert_ne!(bad.status_code(), 200);
        let good = request
            .post("/api/contacts")
            .add_header("idempotency-key", key)
            .json(&contact("Second Try", &a_person()))
            .await;
        good.assert_status_ok();
        assert!(good.headers().get("idempotent-replayed").is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn two_simultaneous_identical_requests_create_one_record() {
    request::<App, _, _>(|request, _ctx| async move {
        let person = a_person();
        let key = format!("race-{}", uuid::Uuid::new_v4());
        let send = || {
            request
                .post("/api/contacts")
                .add_header("idempotency-key", key.clone())
                .json(&contact("Race", &person))
        };
        let (a, b) = tokio::join!(send(), send());
        for status in [a.status_code().as_u16(), b.status_code().as_u16()] {
            assert!(status == 200 || status == 409, "unexpected {status}");
        }
        assert!(
            a.status_code() == 200 || b.status_code() == 200,
            "one of them must win"
        );
        let all: Value = request.get("/api/contacts").await.json();
        let named = all
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["display_name"] == "Race")
            .count();
        assert_eq!(named, 1);
    })
    .await;
}

/// CRM-T203: the store's errors are sqlx's now, and a caller who asked for idempotency is still
/// refused rather than served unprotected.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_failed_store_refuses_the_request_and_writes_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        sqlx::query("ALTER TABLE idempotency_keys RENAME TO idempotency_keys_away")
            .execute(pool)
            .await
            .unwrap();
        let refused = request
            .post("/api/contacts")
            .add_header("idempotency-key", "store-is-away")
            .json(&contact("Idem Away", &a_person()))
            .await;
        sqlx::query("ALTER TABLE idempotency_keys_away RENAME TO idempotency_keys")
            .execute(pool)
            .await
            .unwrap();
        refused.assert_status(axum::http::StatusCode::SERVICE_UNAVAILABLE);
        let body: Value = refused.json();
        assert_eq!(body["error"], "idempotency");
        assert_eq!(body["description"], "idempotency store unavailable");
        let all: Value = request.get("/api/contacts").await.json();
        assert!(
            all.as_array()
                .unwrap()
                .iter()
                .all(|c| c["display_name"] != "Idem Away"),
            "the request must not have run"
        );
    })
    .await;
}

/// CRM-T203: `lookup` carries over what the columns' `NULL`s meant before the move, and `claim`,
/// `record` and `forget` keep their answers.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_store_keeps_its_answers() {
    request::<App, _, _>(|_request, ctx| async move {
        let pool = db::pool(&ctx);
        let (scope, key) = ("store-test", "key");
        let claim = idempotency_store::claim(pool, scope, key, "one")
            .await
            .unwrap()
            .expect("a new key is claimed");
        assert!(
            idempotency_store::claim(pool, scope, key, "two")
                .await
                .unwrap()
                .is_none()
        );

        let running = idempotency_store::lookup(pool, scope, key)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            running.fingerprint, "one",
            "a refused claim changes nothing"
        );
        assert_eq!(running.state, "in_progress");
        assert_eq!(running.status, 200, "no status yet reads as 200");
        assert_eq!(running.content_type, None);
        assert_eq!(running.body, "", "no body yet reads as empty");

        idempotency_store::record(pool, &claim, 201, Some("text/plain".into()), "made")
            .await
            .unwrap();
        let done = idempotency_store::lookup(pool, scope, key)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(done.state, "done");
        assert_eq!(done.status, 201);
        assert_eq!(done.content_type.as_deref(), Some("text/plain"));
        assert_eq!(done.body, "made");

        idempotency_store::forget(pool, &claim, false)
            .await
            .unwrap();
        assert!(
            idempotency_store::lookup(pool, scope, key)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            idempotency_store::claim(pool, scope, key, "three")
                .await
                .unwrap()
                .is_some()
        );
    })
    .await;
}

/// Make a key look as if it was claimed three minutes ago.
async fn age(pool: &sqlx::PgPool, key: &str) {
    sqlx::query(
        "UPDATE idempotency_keys SET created_at = now() - interval '3 minutes' WHERE key = $1",
    )
    .bind(key)
    .execute(pool)
    .await
    .unwrap();
}

/// CRM-T343: the process stops after the change commits and before the response is stored (here:
/// storing it fails). The retry, however late, must not make the change again.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_change_whose_response_was_lost_is_not_made_again() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        for statement in [
            "CREATE OR REPLACE FUNCTION lose_the_response() RETURNS trigger LANGUAGE plpgsql
             AS $$ BEGIN RAISE EXCEPTION 'lost'; END $$",
            "CREATE TRIGGER lose_the_response BEFORE UPDATE ON idempotency_keys
             FOR EACH ROW WHEN (NEW.state = 'done') EXECUTE FUNCTION lose_the_response()",
        ] {
            sqlx::query(statement).execute(pool).await.unwrap();
        }
        let key = format!("lost-{}", uuid::Uuid::new_v4());
        let person = a_person();
        let send = || {
            request
                .post("/api/contacts")
                .add_header("idempotency-key", key.clone())
                .json(&contact("Lost Answer", &person))
        };
        let first = send().await;
        let soon = send().await;
        age(pool, &key).await;
        let late = send().await;
        for statement in [
            "DROP TRIGGER lose_the_response ON idempotency_keys",
            "DROP FUNCTION lose_the_response()",
        ] {
            sqlx::query(statement).execute(pool).await.unwrap();
        }

        first.assert_status_ok();
        assert_eq!(soon.status_code(), 409);
        assert!(soon.headers().get("retry-after").is_some());
        assert_eq!(late.status_code(), 409);
        assert!(late.headers().get("retry-after").is_none());
        let all: Value = request.get("/api/contacts").await.json();
        let named = all
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["display_name"] == "Lost Answer")
            .count();
        assert_eq!(named, 1);
    })
    .await;
}

/// CRM-T343: the same as above, on other kinds of change. Each is made once with a key, its
/// response is lost, and a late retry is refused without making it again.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn other_changes_whose_response_was_lost_are_not_made_again() {
    use contact_relationship_management::unsubscribe::{self, Unsubscriber};
    /// Takes the link signer away again when the test ends, even by panic.
    struct Unsigned;
    impl Drop for Unsigned {
        fn drop(&mut self) {
            unsubscribe::install(None);
        }
    }
    request::<App, _, _>(|request, ctx| async move {
        // Installed once the app has started, which sets the signer from its own settings.
        unsubscribe::install(Some(
            Unsubscriber::new(
                "0123456789abcdef0123456789abcdef",
                "https://crm.example.org",
                true,
            )
            .unwrap(),
        ));
        let _unsigned = Unsigned;
        let pool = db::pool(&ctx);
        let contact = super::seed_contact!(&request, "Lost Link").await;
        let cases: Vec<(String, Value, &'static str)> = vec![
            (
                "/api/leads".into(),
                json!({ "display_name": "Lost Lead", "source": "web" }),
                "SELECT count(*) FROM leads WHERE deleted_at IS NULL",
            ),
            (
                "/api/tickets".into(),
                json!({ "title": "Lost ticket", "priority": "normal" }),
                "SELECT count(*) FROM tickets WHERE deleted_at IS NULL",
            ),
            (
                "/api/accounts".into(),
                json!({
                    "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                    "display_name": "Lost Account",
                }),
                "SELECT count(*) FROM accounts WHERE deleted_at IS NULL",
            ),
            (
                "/api/segments".into(),
                json!({ "name": "Lost segment", "filter": {} }),
                "SELECT count(*) FROM segments WHERE deleted_at IS NULL",
            ),
            (
                format!("/api/contacts/{contact}/preferences-link"),
                Value::Null,
                "SELECT count(*) FROM link_tokens",
            ),
        ];
        for statement in [
            "CREATE OR REPLACE FUNCTION lose_the_response() RETURNS trigger LANGUAGE plpgsql
             AS $$ BEGIN RAISE EXCEPTION 'lost'; END $$",
            "CREATE TRIGGER lose_the_response BEFORE UPDATE ON idempotency_keys
             FOR EACH ROW WHEN (NEW.state = 'done') EXECUTE FUNCTION lose_the_response()",
        ] {
            sqlx::query(statement).execute(pool).await.unwrap();
        }
        let mut wrong = Vec::new();
        for (path, body, count) in &cases {
            let key = format!("lost-{}", uuid::Uuid::new_v4());
            let rows = || async {
                sqlx::query_scalar::<_, i64>(*count)
                    .fetch_one(pool)
                    .await
                    .unwrap()
            };
            let send = || {
                let call = request
                    .post(path)
                    .add_header("idempotency-key", key.clone());
                if body.is_null() {
                    call
                } else {
                    call.json(body)
                }
            };
            let before = rows().await;
            let first = send().await.status_code();
            age(pool, &key).await;
            let late = send().await.status_code();
            let made = rows().await - before;
            if first != 200 || late != 409 || made != 1 {
                wrong.push(format!(
                    "{path}: first {first}, late retry {late}, made {made}"
                ));
            }
        }
        for statement in [
            "DROP TRIGGER lose_the_response ON idempotency_keys",
            "DROP FUNCTION lose_the_response()",
        ] {
            sqlx::query(statement).execute(pool).await.unwrap();
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    })
    .await;
}

/// CRM-T343: a request whose key was taken over (it ran past two minutes) cannot commit its change;
/// the request holding the key can.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_request_whose_key_was_taken_over_cannot_commit() {
    request::<App, _, _>(|_request, ctx| async move {
        let pool = db::pool(&ctx);
        let key = format!("taken-{}", uuid::Uuid::new_v4());
        let claim = || idempotency_store::claim(pool, "store-test", &key, "same");
        let slow = claim().await.unwrap().unwrap();
        age(pool, &key).await;
        let newer = claim().await.unwrap().unwrap();

        let mark = |held| async move {
            let mut txn = pool.begin().await.unwrap();
            let marked =
                idempotency_store::holding(held, idempotency_store::mark_committed(&mut txn)).await;
            if marked.is_ok() {
                txn.commit().await.unwrap();
            }
            marked
        };
        assert!(mark(slow.clone()).await.is_err());
        mark(newer).await.unwrap();
        idempotency_store::forget(pool, &slow, false).await.unwrap();
        let row = idempotency_store::lookup(pool, "store-test", &key)
            .await
            .unwrap()
            .expect("the older request cannot forget the newer one's key");
        assert_eq!(row.state, "committed");
        age(pool, &key).await;
        assert!(claim().await.unwrap().is_none(), "a committed key stays");
    })
    .await;
}

/// MOB-7: both native clients decode the ID, then fetch the activity on the contact.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn mobile_activity_replay_returns_only_the_created_id() {
    request::<App, _, _>(|request, _ctx| async move {
        let pid = super::seed_contact!(&request, "Mobile").await;
        let key = uuid::Uuid::new_v4().to_string();
        let payload =
            json!({"kind":"call","summary":"Rang","subject_kind":"contact","subject_pid":pid});
        let send = || {
            request
                .post("/api/activities")
                .add_header("idempotency-key", key.clone())
                .json(&payload)
        };
        let first = send().await;
        first.assert_status_ok();
        let body: Value = first.json();
        let id = uuid::Uuid::parse_str(body["pid"].as_str().unwrap()).unwrap();
        assert_eq!(body, json!({"pid": id}));
        let replay = send().await;
        replay.assert_status_ok();
        assert_eq!(replay.headers().get("idempotent-replayed").unwrap(), "true");
        assert_eq!(replay.json::<Value>(), body);
        let detail: Value = request.get(&format!("/api/contacts/{pid}")).await.json();
        let activities = detail["activities"].as_array().unwrap();
        assert_eq!(activities.len(), 1);
        assert_eq!(activities[0]["pid"], body["pid"]);
    })
    .await;
}
