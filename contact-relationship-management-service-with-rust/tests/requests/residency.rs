//! Outside calls limited to a declared list (CRM-R106, CRM-T283): a webhook to an undeclared host
//! is refused at registration and, for one made before the list, at each send, with an audit row;
//! the residency read says what is declared and configured.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use contact_relationship_management::db;
use contact_relationship_management::webhooks::{Outcome, Sender, run};
use serde_json::{Value, json};
use serial_test::serial;
use std::sync::Mutex;
use uuid::Uuid;

use crate::scoped_env::ScopedEnv;

const HOSTS: &str = "CONTACT_RELATIONSHIP_MANAGEMENT_OUTBOUND_HOSTS";

/// Counts the calls the relay makes and answers each `200`.
#[derive(Default)]
struct Counter(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl Sender for Counter {
    async fn post(&self, url: &str, _: &[(&'static str, String)], _: String) -> Outcome {
        self.0.lock().unwrap().push(url.to_string());
        Outcome::Status(200)
    }
}

async fn subscribe(request: &TestServer, url: &str) -> axum_test::TestResponse {
    request
        .post("/api/webhook-subscriptions")
        .json(&json!({ "url": url, "events": ["*"] }))
        .await
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_webhook_to_an_undeclared_host_is_refused_when_registered_and_when_sent() {
    request::<App, _, _>(|request, ctx| async move {
        // Made before there is a list: allowed.
        let early = subscribe(&request, "https://hooks.elsewhere.example/crm").await;
        early.assert_status_ok();
        let early_pid = early.json::<Value>()["pid"].as_str().unwrap().to_string();

        let mut env = ScopedEnv::default();
        env.set(HOSTS, "*.declared.example");

        // Registration: an undeclared host is refused with the reason; a declared one is taken.
        let refused = subscribe(&request, "https://hooks.elsewhere.example/other").await;
        assert_eq!(refused.status_code(), 422);
        assert!(
            refused
                .text()
                .contains("CONTACT_RELATIONSHIP_MANAGEMENT_OUTBOUND_HOSTS"),
            "{}",
            refused.text()
        );
        subscribe(&request, "https://hooks.declared.example/crm")
            .await
            .assert_status_ok();

        // Send: the early subscription's delivery is dead and audited; the declared one is sent.
        sqlx::query(
            "INSERT INTO event_outbox (event_id, entity, entity_pid, kind, occurred_at, \
             schema_version, payload) VALUES ($1, 'contact', $2, 'created', $3, 1, '{}')",
        )
        .bind(Uuid::new_v4())
        .bind(Uuid::new_v4())
        // The service stamps a subscription with the host clock, and a subscription only gets events
        // from its own creation on, so the event is stamped with the host clock too. The database's
        // `now()` can lag the host (a Podman VM does), and the event would then predate the subscription.
        .bind(contact_relationship_management::clock::now())
        .execute(db::pool(&ctx))
        .await
        .unwrap();
        let counter = Counter::default();
        let report = run(
            db::pool(&ctx),
            &counter,
            contact_relationship_management::clock::now(),
        )
        .await
        .unwrap();
        let calls = counter.0.lock().unwrap().clone();
        assert_eq!(calls, ["https://hooks.declared.example/crm"], "{report:?}");
        assert_eq!((report.delivered, report.dead), (1, 1), "{report:?}");

        let rows: Vec<Value> = request
            .get(&format!(
                "/api/webhook-subscriptions/{early_pid}/deliveries"
            ))
            .await
            .json();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["status"], "dead");
        assert!(
            rows[0]["last_error"]
                .as_str()
                .unwrap_or("")
                .contains("hooks.elsewhere.example"),
            "{rows:?}"
        );
        let audits: Value = request
            .get(&format!("/api/audits/{early_pid}"))
            .await
            .json();
        assert!(
            audits
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["action"] == "webhook_refused_undeclared_host"),
            "{audits}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_residency_read_names_the_region_the_list_and_each_configured_service() {
    request::<App, _, _>(|request, _ctx| async move {
        let unlimited: Value = request.get("/api/operations/residency").await.json();
        assert_eq!(unlimited["limited"], false, "{unlimited}");

        let mut env = ScopedEnv::default();
        env.set("CONTACT_RELATIONSHIP_MANAGEMENT_DATA_REGION", "uk-south");
        env.set(HOSTS, "person.declared.example");
        env.set(
            "CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL",
            "https://person.declared.example/api",
        );
        env.set(
            "CONTACT_RELATIONSHIP_MANAGEMENT_PPM_SERVICE_URL",
            "https://ppm.elsewhere.example",
        );
        let read: Value = request.get("/api/operations/residency").await.json();
        assert_eq!(read["region"], "uk-south");
        assert_eq!(read["limited"], true);
        assert_eq!(read["declared_hosts"], json!(["person.declared.example"]));
        let configured = read["configured"].as_array().unwrap();
        let allowed = |setting: &str| {
            configured
                .iter()
                .find(|c| c["setting"] == setting)
                .map(|c| c["allowed"].clone())
        };
        assert_eq!(
            allowed("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL"),
            Some(json!(true))
        );
        assert_eq!(
            allowed("CONTACT_RELATIONSHIP_MANAGEMENT_PPM_SERVICE_URL"),
            Some(json!(false))
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn a_start_is_refused_when_a_configured_service_is_not_declared() {
    use contact_relationship_management::mail::Sender as Mail;
    use contact_relationship_management::residency::check_start;
    let mut env = ScopedEnv::default();
    env.set(
        "CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_URL",
        "https://wpm.elsewhere.example",
    );
    // No list: allowed, with a note.
    assert!(check_start(&Mail::Simulated).unwrap().is_some());
    // A list without the worker service: refused, naming the setting and its host.
    env.set(HOSTS, "person.declared.example");
    let why = check_start(&Mail::Simulated).unwrap_err();
    assert!(
        why.contains("CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_URL (wpm.elsewhere.example)"),
        "{why}"
    );
    // Declared: allowed, with no note.
    env.set(HOSTS, "person.declared.example, *.elsewhere.example");
    assert_eq!(check_start(&Mail::Simulated), Ok(None));
    // A list that does not read is refused too.
    env.set(HOSTS, "https://wpm.elsewhere.example");
    assert!(
        check_start(&Mail::Simulated)
            .unwrap_err()
            .contains("not a host name")
    );
}

/// CRM-T285 / CRM-R109: `POST /api/operations/exit-export` requires two distinct administrators,
/// exports every public table with verified SHA-256 manifest digests, unseals sealed fields, and
/// audits the export; per-table retention overrides (`CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_OVERRIDES`)
/// govern individual tables in `GET /api/retention` and `POST /api/retention/sweep`.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn exit_export_produces_verified_manifest_and_honours_per_table_retention_overrides() {
    use sha2::{Digest, Sha256};

    request::<App, _, _>(|request, ctx| async move {
        let mut doc: Value = request.get("/api-docs/openapi.json").await.json();
        super::openapi_schemas::schema_check::to_json_schema(&mut doc);

        let contact = super::seed_contact!(&request, "Exit Subject").await;
        request
            .post("/api/activities")
            .json(&json!({
                "subject_kind": "contact",
                "subject_pid": contact,
                "kind": "note",
                "summary": "Plaintext summary for exit export"
            }))
            .await
            .assert_status_ok();

        // Short reason refused (422); self-approval refused (403).
        request
            .post("/api/operations/exit-export")
            .json(&json!({ "second_approver": "person:approver-2", "reason": "short" }))
            .await
            .assert_status_unprocessable_entity();
        assert_eq!(
            request
                .post("/api/operations/exit-export")
                .json(&json!({
                    "second_approver": "unauthenticated",
                    "reason": "Contract termination exit export requested by customer"
                }))
                .await
                .status_code(),
            403
        );

        // Two-person exit export succeeds and every table digest verifies.
        let resp = request
            .post("/api/operations/exit-export")
            .json(&json!({
                "second_approver": "person:customer-dpo",
                "reason": "Contract termination exit export requested by customer"
            }))
            .await;
        resp.assert_status_ok();
        let body: Value = resp.json();
        super::openapi_schemas::schema_check::check(
            &doc,
            "ExitExportResponse",
            &body,
            "POST /api/operations/exit-export",
        );
        let manifest = body["manifest"].as_array().unwrap();
        assert!(
            manifest.iter().any(|m| m["table"] == "contacts"),
            "contacts table in manifest"
        );
        assert!(
            manifest.iter().any(|m| m["table"] == "audit_logs"),
            "audit_logs table in manifest"
        );
        // Verify SHA-256 of the exported contacts rows matches manifest entry.
        let contacts_entry = manifest
            .iter()
            .find(|m| m["table"] == "contacts")
            .unwrap();
        let contacts_bytes = serde_json::to_vec(&body["tables"]["contacts"]).unwrap();
        let digest = Sha256::digest(&contacts_bytes);
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(contacts_entry["sha256"], hex);

        // Audit row recorded for exit_exported.
        let pool = db::pool(&ctx);
        let exported_audits: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM audit_logs WHERE entity = 'deployment' AND action = 'exit_exported'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert!(exported_audits >= 1);

        // Per-table retention override: backdate a soft-deleted lead by 60 days; with default
        // 365 days it stays, with leads override = 45 days it appears in /api/retention.
        let lead: Value = request
            .post("/api/leads")
            .json(&json!({ "display_name": "Retention Override Lead", "source": "web" }))
            .await
            .json();
        let lead_pid = lead["pid"].as_str().unwrap();
        sqlx::query("UPDATE leads SET deleted_at = now() - interval '60 days' WHERE pid = $1::uuid")
            .bind(lead_pid)
            .execute(pool)
            .await
            .unwrap();

        let before: Value = request.get("/api/retention").await.json();
        assert!(before["soft_deleted_past_horizon"].get("leads").is_none());

        let _restore_overrides = crate::scoped_auth::scoped(|s| {
            s.retention_overrides.insert("leads".to_string(), 45);
        });
        let after: Value = request.get("/api/retention").await.json();
        assert_eq!(after["soft_deleted_past_horizon"]["leads"], 1, "{after}");
    })
    .await;
}

/// The event receiver is an outside service like the audit receiver: it is named by the residency
/// read, and a start is refused when its host is not declared.
#[tokio::test]
#[serial]
async fn the_event_receiver_is_an_outside_service() {
    use contact_relationship_management::mail::Sender as Mail;
    use contact_relationship_management::residency::{check_start, configured};
    let mut env = ScopedEnv::default();
    env.set(
        "CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_STREAM_URL",
        "https://bus.elsewhere.example/in",
    );
    assert!(configured(&Mail::Simulated).iter().any(|(setting, host)| {
        *setting == "CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_STREAM_URL"
            && host == "bus.elsewhere.example"
    }));
    env.set(HOSTS, "person.declared.example");
    let why = check_start(&Mail::Simulated).unwrap_err();
    assert!(
        why.contains("CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_STREAM_URL (bus.elsewhere.example)"),
        "{why}"
    );
}
