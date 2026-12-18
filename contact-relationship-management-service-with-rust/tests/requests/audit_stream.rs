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
