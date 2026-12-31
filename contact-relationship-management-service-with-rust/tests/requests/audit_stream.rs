//! The audit trail sent to a SIEM (CRM-R104, CRM-T281), with a receiver that records.

use std::sync::{Arc, Mutex};

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use contact_relationship_management::audit_stream::{BATCH, SCHEMA, Target, run};
use contact_relationship_management::db;
use contact_relationship_management::models::audit_logs::Model as Audit;
use contact_relationship_management::webhooks::{Outcome, Sender};
use serde_json::{Value, json};
use serial_test::serial;
use uuid::Uuid;

/// Keeps each body and answers with `status`.
#[derive(Clone)]
struct Receiver {
    status: u16,
    bodies: Arc<Mutex<Vec<String>>>,
    headers: Arc<Mutex<Vec<(&'static str, String)>>>,
}

impl Receiver {
    fn answering(status: u16) -> Self {
        Self {
            status,
            bodies: Arc::default(),
            headers: Arc::default(),
        }
    }

    fn lines(&self) -> Vec<Value> {
        let bodies = self.bodies.lock().unwrap();
        bodies
            .iter()
            .flat_map(|body| body.lines())
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

#[async_trait::async_trait]
impl Sender for Receiver {
    async fn post(&self, _url: &str, headers: &[(&'static str, String)], body: String) -> Outcome {
        self.bodies.lock().unwrap().push(body);
        *self.headers.lock().unwrap() = headers.to_vec();
        Outcome::Status(self.status)
    }
}

/// A receiver that is down loses nothing: the same rows go again, each row once accepted is not
/// sent again, and no snapshot leaves.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_trail_is_sent_in_order_and_again_until_it_is_accepted() {
    request::<App, _, _>(|_request, ctx| async move {
        let pool = db::pool(&ctx);
        let target = Target::new("https://siem.example/in", Some("receiver-token".into())).unwrap();
        // Whatever the start of the app audited is out of the way.
        run(pool, &Receiver::answering(204), &target).await.unwrap();

        let mut expected = Vec::new();
        let mut txn = pool.begin().await.unwrap();
        for n in 0..=BATCH {
            let row = Audit::record_on(
                &mut txn,
                "contact",
                Uuid::new_v4(),
                "contact_updated",
                Some("person-1"),
                (n == 0).then(|| json!({ "reason": "typed by a person" })),
            )
            .await
            .unwrap();
            expected.push(row);
        }
        txn.commit().await.unwrap();

        let down = Receiver::answering(503);
        let refused = run(pool, &down, &target).await.unwrap_err();
        assert!(refused.contains("503"), "{refused}");
        assert!(!refused.contains("siem.example"), "{refused}");
        let first_try = down.lines();
        assert_eq!(first_try.len(), 500);

        let up = Receiver::answering(200);
        assert_eq!(run(pool, &up, &target).await.unwrap(), 501);
        assert_eq!(up.bodies.lock().unwrap().len(), 2, "two batches");
        let lines = up.lines();
        assert_eq!(lines[..500], first_try[..], "the refused batch goes again");
        assert_eq!(lines.len(), expected.len());
        for (line, row) in lines.iter().zip(&expected) {
            assert_eq!(line["schema"], SCHEMA);
            assert_eq!(line["id"], row.id);
            assert_eq!(line["entity_pid"], row.entity_pid.to_string());
            assert_eq!(line["action"], "contact_updated");
            assert_eq!(line["actor"], "person-1");
            assert_eq!(line["hash"].as_str(), row.hash.as_deref());
            assert_eq!(line["has_details"], row.snapshot.is_some());
        }
        assert!(
            !up.bodies
                .lock()
                .unwrap()
                .concat()
                .contains("typed by a person")
        );
        assert!(
            up.headers
                .lock()
                .unwrap()
                .contains(&("authorization", "Bearer receiver-token".to_string()))
        );

        let idle = Receiver::answering(200);
        assert_eq!(run(pool, &idle, &target).await.unwrap(), 0);
        assert!(idle.bodies.lock().unwrap().is_empty(), "nothing waits");
    })
    .await;
}

/// A receiver that signals when it has entered `post` (while `send_batch` holds `SELECT ... FOR
/// UPDATE` on `audit_stream`) and pauses until `release` is notified (no fixed sleep).
#[derive(Clone)]
struct BlockingReceiver {
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
    bodies: Arc<Mutex<Vec<String>>>,
}

#[async_trait::async_trait]
impl Sender for BlockingReceiver {
    async fn post(&self, _url: &str, _headers: &[(&'static str, String)], body: String) -> Outcome {
        self.bodies.lock().unwrap().push(body);
        self.entered.notify_one();
        self.release.notified().await;
        Outcome::Status(200)
    }
}

/// Two concurrent `stream_audit` runs take turns under the PostgreSQL `FOR UPDATE` row lock on
/// `audit_stream`: the second waits for the first to commit its cursor and sends zero duplicates
/// (CRM-T281, CRM-R104).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn two_concurrent_runs_take_turns_under_the_row_lock_without_duplicates() {
    request::<App, _, _>(|_request, ctx| async move {
        let pool = db::pool(&ctx).clone();
        // Separate 2-connection pool so Run 2 and the `pg_stat_activity` observer never starve on
        // the test harness's pool limit while Run 1 holds its transaction open.
        let extra = sqlx::postgres::PgPoolOptions::new()
            .max_connections(2)
            .connect_with((*pool.connect_options()).clone())
            .await
            .unwrap();
        let target = Target::new("https://siem.example/in", Some("receiver-token".into())).unwrap();
        run(&pool, &Receiver::answering(204), &target)
            .await
            .unwrap();

        let mut expected_ids = Vec::new();
        let mut txn = pool.begin().await.unwrap();
        for _ in 0..3 {
            let row = Audit::record_on(
                &mut txn,
                "contact",
                Uuid::new_v4(),
                "contact_updated",
                Some("person-concurrent"),
                None,
            )
            .await
            .unwrap();
            expected_ids.push(row.id);
        }
        txn.commit().await.unwrap();

        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let first_receiver = BlockingReceiver {
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
            bodies: Arc::default(),
        };
        let second_receiver = Receiver::answering(200);

        let pool1 = pool.clone();
        let receiver1 = first_receiver.clone();
        let run1 = tokio::spawn(async move {
            let target =
                Target::new("https://siem.example/in", Some("receiver-token".into())).unwrap();
            run(&pool1, &receiver1, &target).await
        });

        // Wait until Run 1 is inside `post()` holding `SELECT last_id FROM audit_stream FOR UPDATE`.
        entered.notified().await;

        let pool2 = extra.clone();
        let receiver2 = second_receiver.clone();
        let run2 = tokio::spawn(async move {
            let target =
                Target::new("https://siem.example/in", Some("receiver-token".into())).unwrap();
            run(&pool2, &receiver2, &target).await
        });

        // Confirm Run 2 is genuinely blocked waiting on PostgreSQL's row lock before releasing Run 1.
        let mut observed_lock_wait = false;
        for _ in 0..2_000 {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS ( \
                   SELECT 1 FROM pg_stat_activity \
                   WHERE datname = current_database() \
                     AND state = 'active' \
                     AND wait_event_type = 'Lock' \
                     AND query LIKE '%audit_stream%' \
                 )",
            )
            .fetch_one(&extra)
            .await
            .unwrap();
            if waiting {
                observed_lock_wait = true;
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(
            observed_lock_wait,
            "second concurrent run should block on audit_stream FOR UPDATE lock"
        );

        release.notify_one();

        let count1 = run1.await.unwrap().unwrap();
        let count2 = run2.await.unwrap().unwrap();
        assert_eq!(count1, 3, "first run sends all 3 rows");
        assert_eq!(
            count2, 0,
            "second run sees advanced cursor after lock release and sends zero duplicates"
        );
        assert!(second_receiver.bodies.lock().unwrap().is_empty());

        let sent_ids: Vec<i64> = first_receiver
            .bodies
            .lock()
            .unwrap()
            .iter()
            .flat_map(|b| b.lines())
            .map(|line| {
                serde_json::from_str::<Value>(line).unwrap()["id"]
                    .as_i64()
                    .unwrap()
            })
            .collect();
        assert_eq!(sent_ids, expected_ids);
    })
    .await;
}

/// CRM-T281: `/metrics.prom` exposes `audit_stream_backlog_read`, `audit_stream_backlog_rows`,
/// and `audit_stream_lag_seconds` so monitoring alerts when SIEM delivery falls behind.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn metrics_report_audit_stream_backlog_and_clear_it_after_run() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        let target = Target::new("https://siem.example/in", Some("receiver-token".into())).unwrap();

        // Initialize the cursor and drain any startup rows.
        run(pool, &Receiver::answering(204), &target).await.unwrap();

        let clean = request.get("/metrics.prom").await.text();
        assert!(
            clean.lines().any(|l| l == "audit_stream_backlog_read 1"),
            "{clean}"
        );
        assert!(
            clean.lines().any(|l| l == "audit_stream_backlog_rows 0"),
            "{clean}"
        );

        // Append 3 unsent audit rows; backlog gauge must report 3 waiting rows.
        let mut txn = pool.begin().await.unwrap();
        for _ in 0..3 {
            Audit::record_on(
                &mut txn,
                "contact",
                Uuid::new_v4(),
                "contact_updated",
                Some("person-lag"),
                None,
            )
            .await
            .unwrap();
        }
        txn.commit().await.unwrap();

        let waiting = request.get("/metrics.prom").await.text();
        assert!(
            waiting.lines().any(|l| l == "audit_stream_backlog_rows 3"),
            "{waiting}"
        );

        // Running the stream drains the backlog back to zero.
        assert_eq!(
            run(pool, &Receiver::answering(200), &target).await.unwrap(),
            3
        );
        let drained = request.get("/metrics.prom").await.text();
        assert!(
            drained.lines().any(|l| l == "audit_stream_backlog_rows 0"),
            "{drained}"
        );
    })
    .await;
}

/// A receiver that has refused every batch so far still shows a backlog: before, nothing was
/// recorded until one batch had been accepted.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_backlog_is_reported_before_any_batch_is_accepted() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        let mut txn = pool.begin().await.unwrap();
        Audit::record_on(
            &mut txn,
            "contact",
            Uuid::new_v4(),
            "contact_updated",
            None,
            None,
        )
        .await
        .unwrap();
        txn.commit().await.unwrap();
        let target = Target::new("https://siem.example/in", Some("wrong".into())).unwrap();
        run(pool, &Receiver::answering(401), &target)
            .await
            .unwrap_err();
        let scrape = request.get("/metrics.prom").await.text();
        assert!(
            scrape.lines().any(|l| l == "audit_stream_backlog_read 1"),
            "{scrape}"
        );
        assert!(
            !scrape.lines().any(|l| l == "audit_stream_backlog_rows 0"),
            "{scrape}"
        );
    })
    .await;
}

/// With a receiver configured and the task never run, the whole trail is the backlog.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_configured_receiver_that_was_never_sent_to_has_a_backlog() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        let mut txn = pool.begin().await.unwrap();
        Audit::record_on(
            &mut txn,
            "contact",
            Uuid::new_v4(),
            "contact_updated",
            None,
            None,
        )
        .await
        .unwrap();
        txn.commit().await.unwrap();
        // With no receiver configured there is nothing to fall behind.
        let unset = request.get("/metrics.prom").await.text();
        assert!(
            unset.lines().any(|l| l == "audit_stream_backlog_read 0"),
            "{unset}"
        );
        let mut env = crate::scoped_env::ScopedEnv::default();
        env.set(
            "CONTACT_RELATIONSHIP_MANAGEMENT_AUDIT_STREAM_URL",
            "https://siem.example/in",
        );
        let set = request.get("/metrics.prom").await.text();
        assert!(
            set.lines().any(|l| l == "audit_stream_backlog_read 1"),
            "{set}"
        );
        assert!(
            !set.lines().any(|l| l == "audit_stream_backlog_rows 0"),
            "{set}"
        );
    })
    .await;
}
