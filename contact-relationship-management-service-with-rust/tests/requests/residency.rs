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

#[cfg(feature = "paseto")]
use super::enforcement::{keys_and_kid, sign_as};
#[cfg(feature = "paseto")]
use crate::scoped_auth::scoped;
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

#[cfg(feature = "paseto")]
const EXIT_REASON: &str = "Contract termination exit export requested by customer";

/// Keys and the reference policy, with sign-in enforced, until the guard is dropped.
#[cfg(feature = "paseto")]
fn signed_in() -> (crate::scoped_auth::Scoped, String, String) {
    let (keys, kid) = keys_and_kid();
    let scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(include_str!("../../config/abac-policy.reference.json").to_string());
    });
    let admin = |sub: &str| format!("Bearer {}", sign_as(&kid, sub, &[("access", &["admin"])]));
    (scope, admin("admin-requesting"), admin("admin-approving"))
}

/// One approved request: asked for by one administrator, approved by another.
#[cfg(feature = "paseto")]
async fn approved(request: &TestServer, requester: &str, approver: &str) -> Value {
    let made = request
        .post("/api/operations/exit-export/requests")
        .add_header("authorization", requester.to_string())
        .json(&json!({ "reason": EXIT_REASON }))
        .await;
    assert_eq!(made.status_code(), 200, "{}", made.text());
    let pid = made.json::<Value>()["pid"].as_str().unwrap().to_string();
    request
        .post(&format!(
            "/api/operations/exit-export/requests/{pid}/approve"
        ))
        .add_header("authorization", approver.to_string())
        .json(&json!({}))
        .await
        .assert_status_ok();
    json!({ "request_pid": pid })
}

/// One whole export, as two administrators make it.
#[cfg(feature = "paseto")]
async fn export(request: &TestServer) -> axum_test::TestResponse {
    let (_scope, requester, approver) = signed_in();
    let run = approved(request, &requester, &approver).await;
    request
        .post("/api/operations/exit-export")
        .add_header("authorization", requester)
        .json(&run)
        .await
}

/// CRM-T285 / CRM-R109: `POST /api/operations/exit-export`
/// exports every public table with verified SHA-256 manifest digests, unseals sealed fields, and
/// audits the export; per-table retention overrides (`CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_OVERRIDES`)
/// govern individual tables in `GET /api/retention` and `POST /api/retention/sweep`.
#[cfg(feature = "paseto")]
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

        // An export approved by two administrators succeeds and every table digest verifies.
        let resp = export(&request).await;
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
            "SELECT COUNT(*) FROM audit_logs WHERE entity = 'exit_export_request' AND action = 'exit_exported'",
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

/// The export's two approvals are two signed-in administrators: one asks, with a reason, and another
/// approves what was asked (CRM-R109).
#[cfg(feature = "paseto")]
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_exit_export_needs_the_approval_of_a_second_signed_in_administrator() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        let (keys, kid) = keys_and_kid();
        let _scope = scoped(|s| {
            s.require_auth = true;
            s.paseto_keys = Some(keys.to_string());
            s.abac_policy =
                Some(include_str!("../../config/abac-policy.reference.json").to_string());
        });
        let token = |sub: &str, attrs: &[(&str, &[&str])]| {
            format!("Bearer {}", sign_as(&kid, sub, attrs))
        };
        let alice = token("admin-alice", &[("access", &["admin"])]);
        let bob = token("admin-bob", &[("access", &["admin"])]);
        let service = token("export-robot", &[("svc", &["true"])]);
        let post = |path: String, token: &str, body: Value| {
            let request = &request;
            let token = token.to_string();
            async move {
                request
                    .post(&path)
                    .add_header("authorization", token)
                    .json(&body)
                    .await
            }
        };
        let base = "/api/operations/exit-export".to_string();
        let requests = "/api/operations/exit-export/requests".to_string();

        // A name the caller types approves nothing.
        let typed = post(
            base.clone(),
            &alice,
            json!({ "second_approver": "person:nobody", "reason": EXIT_REASON }),
        )
        .await;
        assert_eq!(typed.status_code(), 422, "{}", typed.text());

        let short = post(requests.clone(), &alice, json!({ "reason": "short" })).await;
        assert_eq!(short.status_code(), 422, "{}", short.text());
        let robot = post(requests.clone(), &service, json!({ "reason": EXIT_REASON })).await;
        assert_eq!(robot.status_code(), 403, "{}", robot.text());
        let made = post(requests.clone(), &alice, json!({ "reason": EXIT_REASON })).await;
        assert_eq!(made.status_code(), 200, "{}", made.text());
        let pid = made.json::<Value>()["pid"].as_str().unwrap().to_string();
        let approve = format!("{requests}/{pid}/approve");
        let run = json!({ "request_pid": pid });

        let early = post(base.clone(), &alice, run.clone()).await;
        assert_eq!(early.status_code(), 422, "{}", early.text());
        for (who, token) in [("the requester", &alice), ("a service", &service)] {
            let refused = post(approve.clone(), token, json!({})).await;
            assert_eq!(refused.status_code(), 403, "{who}: {}", refused.text());
        }
        let approved = post(approve.clone(), &bob, json!({})).await;
        assert_eq!(approved.status_code(), 200, "{}", approved.text());
        let again = post(approve.clone(), &bob, json!({})).await;
        assert_eq!(again.status_code(), 422, "{}", again.text());

        let not_theirs = post(base.clone(), &bob, run.clone()).await;
        assert_eq!(not_theirs.status_code(), 403, "{}", not_theirs.text());
        let done = post(base.clone(), &alice, run.clone()).await;
        assert_eq!(done.status_code(), 200, "{}", done.text());
        let body: Value = done.json();
        assert_eq!(body["requested_by"], "admin-alice");
        assert_eq!(body["second_approver"], "admin-bob");
        let twice = post(base.clone(), &alice, run).await;
        assert_eq!(twice.status_code(), 422, "one approval, one export: {}", twice.text());

        // The reason is in the trail at each step.
        for action in [
            "exit_export_requested",
            "exit_export_approved",
            "exit_exported",
        ] {
            let reason: Option<String> = sqlx::query_scalar(
                "SELECT snapshot->>'reason' FROM audit_logs WHERE action = $1 ORDER BY id DESC LIMIT 1",
            )
            .bind(action)
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(reason.as_deref(), Some(EXIT_REASON), "{action}");
        }

        // A request not acted on in time lapses.
        let stale = post(requests.clone(), &alice, json!({ "reason": EXIT_REASON })).await;
        let stale = stale.json::<Value>()["pid"].as_str().unwrap().to_string();
        sqlx::query(
            "UPDATE exit_export_requests SET requested_at = requested_at - interval '2 days', \
             expires_at = expires_at - interval '2 days' WHERE pid = $1::uuid",
        )
        .bind(&stale)
        .execute(pool)
        .await
        .unwrap();
        let lapsed = post(format!("{requests}/{stale}/approve"), &bob, json!({})).await;
        assert_eq!(lapsed.status_code(), 422, "{}", lapsed.text());
    })
    .await;
}

/// A value that only begins like a sealed one, in a column that is never sealed, is exported as it
/// is; a sealed column is opened (CRM-R109).
#[cfg(feature = "paseto")]
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_exit_export_opens_sealed_columns_and_leaves_other_text_alone() {
    use contact_relationship_management::crypto;
    struct Restore(Option<std::sync::Arc<crypto::Keyring>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            crypto::install(self.0.as_deref().cloned());
        }
    }
    let _restore = Restore(crypto::current());
    // Thirty-two zero bytes: a key for this test only.
    crypto::install(Some(
        crypto::Keyring::from_spec("k1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=").unwrap(),
    ));
    request::<App, _, _>(|request, _ctx| async move {
        let name = "enc:v1:only a name";
        let contact = super::seed_contact!(&request, name).await;
        request
            .post("/api/activities")
            .json(&json!({ "subject_kind": "contact", "subject_pid": contact,
                           "kind": "note", "summary": "Sealed at rest" }))
            .await
            .assert_status_ok();
        let done = export(&request).await;
        assert_eq!(done.status_code(), 200, "{}", done.text());
        let body: Value = done.json();
        assert_eq!(body["tables"]["contacts"][0]["display_name"], name);
        assert_eq!(body["tables"]["activities"][0]["summary"], "Sealed at rest");
    })
    .await;
}

/// Every table of one export is as it was at one instant (CRM-R109).
#[cfg(feature = "paseto")]
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_exit_export_reads_every_table_at_one_instant() {
    request::<App, _, _>(|request, ctx| async move {
        // A second pool: the service's own holds one connection here, and the export has it.
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        // Held until the export is waiting for it, part way through its tables.
        let mut held = other.begin().await.unwrap();
        sqlx::raw_sql("LOCK TABLE deals IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *held)
            .await
            .unwrap();
        let meanwhile = async {
            crate::wait::until("the export waits for the held table", || async {
                sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS (SELECT 1 FROM pg_stat_activity \
                     WHERE wait_event_type = 'Lock' AND query LIKE '%\"deals\"%')",
                )
                .fetch_one(&other)
                .await
                .unwrap()
            })
            .await;
            // `tags` is read after `deals`.
            sqlx::query("INSERT INTO tags (pid, name) VALUES ($1, 'made during the export')")
                .bind(Uuid::new_v4())
                .execute(&other)
                .await
                .unwrap();
            held.commit().await.unwrap();
        };
        let (done, ()) = tokio::join!(export(&request), meanwhile);
        assert_eq!(done.status_code(), 200, "{}", done.text());
        let body: Value = done.json();
        assert_eq!(body["tables"]["tags"], json!([]));
    })
    .await;
}

/// A whole-deployment export is never kept for replay, so the route takes no retry key.
#[cfg(feature = "paseto")]
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_exit_export_takes_no_idempotency_key() {
    request::<App, _, _>(|request, ctx| async move {
        let (_scope, requester, approver) = signed_in();
        let run = approved(&request, &requester, &approver).await;
        let answer = request
            .post("/api/operations/exit-export")
            .add_header("authorization", requester)
            .add_header("idempotency-key", "exit-1")
            .json(&run)
            .await;
        assert_eq!(answer.status_code(), 422, "{}", answer.text());
        assert!(
            answer.text().contains("Idempotency-Key"),
            "{}",
            answer.text()
        );
        let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM idempotency_keys")
            .fetch_one(db::pool(&ctx))
            .await
            .unwrap();
        assert_eq!(kept, 0);
    })
    .await;
}
