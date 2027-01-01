//! Auth-activation persona matrix over the live routes (CRM-R15).
//!
//! Each test changes the settings (`require_auth`, the key set, the policy) for its own length
//! with [`scoped`], which puts them back, so these share a process with the other request tests.
//! A throwaway Ed25519 key mints PASETO tokens + the matching key set in-process (no auth service
//! needed).
//!
//! `#[ignore]`d: boots the app (needs PostgreSQL via `config/test.yaml` / `DB_URL`).
#![cfg(feature = "paseto")]

use axa_test::prelude::*;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use contact_relationship_management::app::App;
use contact_relationship_management::rules;
use ed25519_dalek::SigningKey;
use rusty_paseto::core::{Footer, Key, Paseto, PasetoAsymmetricPrivateKey, Payload, Public, V4};
use serde_json::{Value, json};
use serial_test::serial;
use sha2::{Digest, Sha256};

use super::openapi_schemas::schema_check;
use crate::scoped_auth::scoped;

const ISSUER: &str = "authentication-service";
const AUDIENCE: &str = "main-x-service";
/// Throwaway Ed25519 seed — mints test tokens only, never a secret.
const SEED: [u8; 32] = [5; 32];

/// The published-key-set JSON + `kid` for the test key.
pub(super) fn keys_and_kid() -> (Value, String) {
    let public = SigningKey::from_bytes(&SEED).verifying_key().to_bytes();
    let kid = URL_SAFE_NO_PAD.encode(Sha256::digest(public));
    let keys = json!({
        "keys": [{ "kty": "OKP", "crv": "Ed25519", "use": "sig",
                   "kid": kid, "x": URL_SAFE_NO_PAD.encode(public) }]
    });
    (keys, kid)
}

/// Mint a PASETO `v4.public` with a given `sub` and ABAC attributes.
pub(super) fn sign_as(kid: &str, sub: &str, attrs: &[(&str, &[&str])]) -> String {
    let attrs_map: serde_json::Map<String, Value> = attrs
        .iter()
        .map(|(key, values)| ((*key).to_string(), json!(values)))
        .collect();
    let iat: i64 = 1_700_000_000;
    let payload = json!({
        "sub": sub,
        "email": "rep@example.com", "name": "Test Rep",
        "iss": ISSUER, "aud": AUDIENCE,
        "exp": iat + 10_000_000_000_i64, "iat": iat,
        "sid": "test-sid", "attrs": attrs_map,
    })
    .to_string();
    let keypair = SigningKey::from_bytes(&SEED).to_keypair_bytes();
    let key = Key::<64>::from(keypair);
    let private = PasetoAsymmetricPrivateKey::<V4, Public>::from(&key);
    let footer = format!(r#"{{"kid":"{kid}"}}"#);
    let mut builder = Paseto::<V4, Public>::builder();
    builder.set_payload(Payload::from(payload.as_str()));
    builder.set_footer(Footer::from(footer.as_str()));
    builder.try_sign(&private).expect("sign")
}

/// The deployment policy (spec `auth.md` personas): machine peers do
/// everything; `access=write` writes; the record's own owner (`$sub`
/// matching `resource.owner`, CRM-T24) reads unmasked; any other
/// authenticated read is allowed but carries the `mask` obligation —
/// first-match-wins, so an unowned record (no `resource.owner` at
/// all) falls through the owner rule to this masked catch-all.
/// A quota period that covers today: standings count only the quotas that do.
fn this_year() -> (String, String) {
    let year = contact_relationship_management::clock::now()
        .date_utc()
        .0
        .year();
    (format!("{year}-01-01"), format!("{year}-12-31"))
}

fn test_policy() -> String {
    json!({ "rules": [
        { "effect": "allow",
          "actions": ["read", "write", "delete", "destructive"],
          "when": { "svc": ["true"] } },
        { "effect": "deny", "actions": ["read"], "when": { "resource.status": ["inactive"] } },
        { "effect": "allow", "actions": ["read"], "when": { "resource.owner": ["$sub"] } },
        { "effect": "deny", "actions": ["write"], "when": { "resource.priority": ["urgent"] } },
        { "effect": "allow", "actions": ["write"], "when": { "access": ["write"] } },
        { "effect": "allow", "actions": ["read"], "when": { "env.break_glass": ["true"] } },
        { "effect": "allow", "actions": ["read"], "when": {}, "obligations": ["mask"] }
    ] })
    .to_string()
}

/// The activation matrix in one boot: public paths stay open, missing
/// tokens are 401, ABAC gates mutations, and the writer persona runs
/// a real consent-gated flow end-to-end under enforcement.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test --test enforcement -- --ignored`"]
async fn enforcement_gates_the_real_stack() {
    let (keys, kid) = keys_and_kid();
    // Settings, not the environment: the verifier and the policy are built from
    // them on first use, so this runs before anything touches either.
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let reader = sign_as(&kid, "reader-user", &[]);
    let writer = sign_as(&kid, "writer-user", &[("access", &["write"])]);
    let service = sign_as(&kid, "svc-user", &[("svc", &["true"])]);

    // Break-glass grants outlive a run when Redis is configured (they last 30
    // minutes there); a leftover grant would lift this test's masks.
    if let Ok(url) = std::env::var("CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL")
        && !url.is_empty()
    {
        let client = redis::Client::open(url).expect("CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL");
        let mut conn = client
            .get_multiplexed_async_connection()
            .await
            .expect("redis connection");
        let _: () = redis::cmd("DEL")
            .arg("crm:bg:reader-user")
            .arg("crm:bg:svc-user")
            .arg("crm:bg:writer-user")
            .query_async(&mut conn)
            .await
            .expect("clear leftover grants");
    }

    request::<App, _, _>(|request, ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        let mut doc: Value = request.get("/api-docs/openapi.json").await.json();
        schema_check::to_json_schema(&mut doc);

        // A refusal is a problem document and names the accepted scheme.
        let refused = request.get("/api/contacts").await;
        assert_eq!(refused.status_code(), 401);
        assert_eq!(
            refused.headers().get("www-authenticate").map(|v| v.to_str().unwrap()),
            Some("Bearer")
        );
        let problem: Value = refused.json();
        schema_check::check(&doc, "Error", &problem, "401 without a token");
        assert_eq!(problem["status"], 401);

        // Public allow-list stays open without a token: the three probes too (axa 0.11).
        for probe in ["/_health/live", "/_health/ready", "/_health/startup"] {
            assert_eq!(request.get(probe).await.status_code(), 200, "{probe}");
        }
        // The probes before axa 0.11 are gone, so they are ordinary paths: refused without a
        // token, as an unknown path is, and a probe still pointed at one fails.
        for gone in ["/_ping", "/_health", "/_readiness"] {
            assert_eq!(request.get(gone).await.status_code(), 401, "{gone}");
        }
        assert_eq!(request.get("/metrics.prom").await.status_code(), 200);

        // Protected: no token ⇒ 401; junk ⇒ 401.
        assert_eq!(request.get("/api/contacts").await.status_code(), 401);
        assert_eq!(
            request
                .get("/api/contacts")
                .add_header("authorization", "Bearer v4.public.junk")
                .await
                .status_code(),
            401
        );

        // Census (CRM-T348): every route in the OpenAPI document, by every method it declares, is
        // refused without a token unless it is on this list of public prefixes. A new public route
        // has to be added here on purpose; a new protected route is covered without a change.
        let public_prefixes = [
            "/_health", "/api-docs/", "/swagger-ui", "/metrics.prom", "/unsubscribe/", "/confirm/",
            "/preferences/", "/forms/", "/kb/", "/webhooks/email", "/webhooks/inbound-email",
            "/api/bridges/wpm/events",
        ];
        let paths: Vec<(String, Vec<String>)> = doc["paths"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(path, item)| {
                let methods = item
                    .as_object()
                    .unwrap()
                    .keys()
                    .filter(|m| ["get", "post", "put", "patch", "delete"].contains(&m.as_str()))
                    .cloned()
                    .collect();
                (path.clone(), methods)
            })
            .collect();
        assert!(paths.len() > 50, "the census found the routes: {}", paths.len());
        let mut open = Vec::new();
        for (path, methods) in &paths {
            if public_prefixes.iter().any(|p| path.starts_with(p)) {
                continue;
            }
            // Path parameters take a placeholder: auth runs before the handler reads it.
            let mut filled = String::new();
            let mut rest = path.as_str();
            while let Some(i) = rest.find('{') {
                filled.push_str(&rest[..i]);
                filled.push_str("00000000-0000-0000-0000-000000000000");
                rest = &rest[rest.find('}').unwrap() + 1..];
            }
            filled.push_str(rest);
            for method in methods {
                let method = axum::http::Method::from_bytes(method.to_uppercase().as_bytes()).unwrap();
                let status = request.method(method.clone(), &filled).await.status_code();
                if status != 401 {
                    open.push(format!("{method} {path} -> {status}"));
                }
            }
        }
        assert!(open.is_empty(), "routes that answer without a token: {open:#?}");

        // CRM-T350: an identifier that is not one, one with a NUL byte and one nobody has are
        // answered alike, so the answer does not tell a probe which is which.
        let mut answers = Vec::new();
        for id in ["not-a-uuid", "%00", "00000000-0000-0000-0000-000000000000"] {
            let answer = request
                .get(&format!("/api/contacts/{id}"))
                .add_header("authorization", bearer(&reader))
                .await;
            answers.push((id, answer.status_code().as_u16()));
        }
        assert!(
            answers.iter().all(|(_, status)| *status == answers[2].1),
            "malformed and unknown identifiers differ: {answers:?}"
        );

        // Reader: GET allowed, POST 403.
        assert_eq!(
            request
                .get("/api/contacts")
                .add_header("authorization", bearer(&reader))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post("/api/contacts")
                .add_header("authorization", bearer(&reader))
                .json(&json!({ "person_ref": "person:x" }))
                .await
                .status_code(),
            403
        );

        // Writer: creates a contact, grants consent, reads history.
        let contact = request
            .post("/api/contacts")
            .add_header("authorization", bearer(&writer))
            .json(&json!({
                "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                "display_name": "Enforced Contact",
            }))
            .await;
        assert_eq!(contact.status_code(), 200);
        let contact_pid = contact.json::<Value>()["pid"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/contacts/{contact_pid}/consent"))
                .add_header("authorization", bearer(&writer))
                .json(&json!({ "action": "granted", "source": "form" }))
                .await
                .status_code(),
            200
        );
        let history = request
            .get(&format!("/api/contacts/{contact_pid}/consent"))
            .add_header("authorization", bearer(&reader))
            .await;
        assert_eq!(history.status_code(), 200);
        assert_eq!(history.json::<Value>().as_array().unwrap().len(), 1);

        // CRM-T24: record-level ABAC on the contact/deal read paths.
        // The deal/contact's own owner reads unmasked; a stranger
        // (the `reader` persona above, whose `sub` matches no
        // `resource.owner`) reads the same records masked — `reader`
        // itself proves the "GET allowed" case is unaffected, and the
        // sub-below (`owner-user`) proves ownership actually changes
        // the outcome, not just the default policy shape.
        let owner_sub = uuid::Uuid::new_v4();
        let owner = sign_as(&kid, &owner_sub.to_string(), &[]);
        let owner_ref = format!("person:{owner_sub}");

        // A contact owned by `owner_sub`: the owner sees the real
        // `preferred_channel`; the stranger sees it masked.
        let owned_contact = request
            .post("/api/contacts")
            .add_header("authorization", bearer(&writer))
            .json(&json!({
                "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                "display_name": "Owned Contact",
                "owner_ref": owner_ref,
                "preferred_channel": "phone",
            }))
            .await;
        assert_eq!(owned_contact.status_code(), 200);
        let owned_contact_pid = owned_contact.json::<Value>()["pid"]
            .as_str()
            .unwrap()
            .to_string();

        let as_owner = request
            .get(&format!("/api/contacts/{owned_contact_pid}"))
            .add_header("authorization", bearer(&owner))
            .await;
        assert_eq!(as_owner.status_code(), 200);
        assert_eq!(
            as_owner.json::<Value>()["contact"]["preferred_channel"],
            "phone"
        );

        let as_stranger = request
            .get(&format!("/api/contacts/{owned_contact_pid}"))
            .add_header("authorization", bearer(&reader))
            .await;
        assert_eq!(as_stranger.status_code(), 200);
        assert_eq!(
            as_stranger.json::<Value>()["contact"]["preferred_channel"],
            contact_relationship_management::auth::MASKED
        );

        // A deal owned by `owner_sub`: the owner's list view sees the
        // real `amount_minor`; the stranger's sees it nulled.
        let pipeline = request
            .post("/api/pipelines")
            .add_header("authorization", bearer(&writer))
            .json(&json!({
                "name": "Enforced Pipeline",
                "stages": [
                    { "name": "Open", "probability_percent": 50 },
                    { "name": "Won", "probability_percent": 100, "is_won": true },
                ],
            }))
            .await;
        assert_eq!(pipeline.status_code(), 200);
        let pipeline_pid = pipeline.json::<Value>()["pid"]
            .as_str()
            .unwrap()
            .to_string();

        let owned_deal = request
            .post("/api/deals")
            .add_header("authorization", bearer(&writer))
            .json(&json!({
                "name": "Owned Deal",
                "pipeline_pid": pipeline_pid,
                "amount_minor": 500_000,
                "currency": "GBP",
                "owner_ref": owner_ref,
            }))
            .await;
        assert_eq!(owned_deal.status_code(), 200);
        let owned_deal_pid = owned_deal.json::<Value>()["pid"]
            .as_str()
            .unwrap()
            .to_string();

        let find_amount = |rows: &Value| -> Value {
            rows.as_array()
                .unwrap()
                .iter()
                .find(|row| row["pid"] == owned_deal_pid)
                .expect("the owned deal is in the list")["amount_minor"]
                .clone()
        };

        let deals_as_owner = request
            .get(&format!("/api/deals?pipeline={pipeline_pid}"))
            .add_header("authorization", bearer(&owner))
            .await;
        assert_eq!(deals_as_owner.status_code(), 200);
        assert_eq!(find_amount(&deals_as_owner.json::<Value>()), json!(500_000));

        let deals_as_stranger = request
            .get(&format!("/api/deals?pipeline={pipeline_pid}"))
            .add_header("authorization", bearer(&reader))
            .await;
        assert_eq!(deals_as_stranger.status_code(), 200);
        assert!(find_amount(&deals_as_stranger.json::<Value>()).is_null());

        // CRM-T321: record-level ABAC on tickets. The assignee reads the title; another
        // reader gets it masked, in the detail, its activities and the list.
        let assigned = request
            .post("/api/tickets")
            .add_header("authorization", bearer(&writer))
            .json(&json!({ "title": "Private concern", "assignee_ref": owner_ref,
                           "contact_pid": owned_contact_pid }))
            .await;
        assert_eq!(assigned.status_code(), 200);
        let ticket_pid = assigned.json::<Value>()["pid"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post("/api/activities")
                .add_header("authorization", bearer(&writer))
                .json(&json!({ "subject_kind": "ticket", "subject_pid": ticket_pid,
                               "kind": "note", "summary": "Called back about the concern" }))
                .await
                .status_code(),
            200
        );
        let as_assignee = request
            .get(&format!("/api/tickets/{ticket_pid}"))
            .add_header("authorization", bearer(&owner))
            .await;
        assert_eq!(as_assignee.status_code(), 200);
        let as_assignee = as_assignee.json::<Value>();
        assert_eq!(as_assignee["ticket"]["title"], "Private concern");
        assert_eq!(
            as_assignee["activities"][0]["summary"],
            "Called back about the concern"
        );
        let as_other = request
            .get(&format!("/api/tickets/{ticket_pid}"))
            .add_header("authorization", bearer(&reader))
            .await;
        assert_eq!(as_other.status_code(), 200);
        let as_other = as_other.json::<Value>();
        assert_eq!(
            as_other["ticket"]["title"],
            contact_relationship_management::auth::MASKED
        );
        assert_eq!(
            as_other["activities"][0]["summary"],
            contact_relationship_management::auth::MASKED,
            "the ticket's activities are masked with it"
        );
        let listed = request
            .get("/api/tickets")
            .add_header("authorization", bearer(&reader))
            .await
            .json::<Value>();
        assert!(
            !listed.to_string().contains("Private concern"),
            "the list masks the title: {listed}"
        );

        // The activity feed follows the subject's decision: masked for another reader, plain for
        // the assignee.
        let feed = format!("/api/activities?subject_kind=ticket&subject_pid={ticket_pid}");
        let feed_as_assignee = request
            .get(&feed)
            .add_header("authorization", bearer(&owner))
            .await
            .json::<Value>();
        assert_eq!(feed_as_assignee[0]["summary"], "Called back about the concern");
        let feed_as_other = request
            .get(&feed)
            .add_header("authorization", bearer(&reader))
            .await
            .json::<Value>();
        assert_eq!(
            feed_as_other[0]["summary"],
            contact_relationship_management::auth::MASKED,
            "the feed masks what the ticket's own read masks"
        );
        // The SLA register follows the ticket's decision too: a late restricted ticket is listed
        // masked for another reader and in full for its assignee.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "UPDATE tickets SET resolution_due_at = now() - interval '2 hours' \
             WHERE pid = '{ticket_pid}'"
        )))
        .execute(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();
        let register_title = |register: &Value| -> Value {
            register["breaches"]
                .as_array()
                .unwrap()
                .iter()
                .find(|b| b["pid"] == ticket_pid)
                .expect("the late ticket is in the register")["title"]
                .clone()
        };
        let register_as_assignee = request
            .get("/api/insights/sla")
            .add_header("authorization", bearer(&owner))
            .await
            .json::<Value>();
        assert_eq!(register_title(&register_as_assignee), "Private concern");
        let register_as_other = request
            .get("/api/insights/sla")
            .add_header("authorization", bearer(&reader))
            .await
            .json::<Value>();
        assert_eq!(
            register_title(&register_as_other),
            contact_relationship_management::auth::MASKED
        );
        // Each bundled ticket keeps its own decision: the contact's owner reads the contact in
        // full, but a ticket on it that is not theirs is masked.
        let unassigned = request
            .post("/api/tickets")
            .add_header("authorization", bearer(&writer))
            .json(&json!({ "title": "Someone else's concern", "contact_pid": owned_contact_pid }))
            .await;
        assert_eq!(unassigned.status_code(), 200);
        let unassigned_pid = unassigned.json::<Value>()["pid"].as_str().unwrap().to_string();
        let contact_as_owner = request
            .get(&format!("/api/contacts/{owned_contact_pid}"))
            .add_header("authorization", bearer(&owner))
            .await
            .json::<Value>();
        let bundled_title = |pid: &str| -> Value {
            contact_as_owner["tickets"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["pid"] == pid)
                .expect("the ticket is bundled")["title"]
                .clone()
        };
        assert_eq!(bundled_title(&ticket_pid), "Private concern");
        assert_eq!(
            bundled_title(&unassigned_pid),
            contact_relationship_management::auth::MASKED
        );
        // Search shows a ticket read masked without its title.
        let found = request
            .get("/api/search?q=Private%20concern")
            .add_header("authorization", bearer(&reader))
            .await
            .json::<Value>();
        let hit = found
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["pid"] == ticket_pid)
            .unwrap_or_else(|| panic!("the ticket is found: {found}"))
            .clone();
        assert_eq!(hit["title"], contact_relationship_management::auth::MASKED);
        // Handing the ticket on moves the access with it (CRM-T326): the former assignee now reads it
        // as anyone else does, masked, and its movement reason is masked for them too.
        let next_sub = uuid::Uuid::new_v4();
        let next = sign_as(&kid, &next_sub.to_string(), &[]);
        request
            .post(&format!("/api/tickets/{ticket_pid}/assign"))
            .add_header("authorization", bearer(&writer))
            .json(&json!({ "assignee_ref": format!("person:{next_sub}"), "reason": "shift change" }))
            .await
            .assert_status_ok();
        let former = request
            .get(&format!("/api/tickets/{ticket_pid}"))
            .add_header("authorization", bearer(&owner))
            .await
            .json::<Value>();
        assert_eq!(former["ticket"]["title"], contact_relationship_management::auth::MASKED);
        assert_eq!(
            former["movements"][0]["reason"],
            contact_relationship_management::auth::MASKED
        );
        let current = request
            .get(&format!("/api/tickets/{ticket_pid}"))
            .add_header("authorization", bearer(&next))
            .await
            .json::<Value>();
        assert_eq!(current["ticket"]["title"], "Private concern");
        assert_eq!(current["movements"][0]["reason"], "shift change");
        // Saving back the placeholder a masked read showed is refused, so the real title stays.
        let saved = request
            .put(&format!("/api/tickets/{unassigned_pid}"))
            .add_header("authorization", bearer(&writer))
            .json(&json!({ "title": contact_relationship_management::auth::MASKED }))
            .await;
        assert_eq!(saved.status_code(), 422, "{}", saved.text());
        // A contact read masked masks the titles of its tickets too.
        let contact_as_stranger = request
            .get(&format!("/api/contacts/{owned_contact_pid}"))
            .add_header("authorization", bearer(&reader))
            .await
            .json::<Value>();
        assert!(
            !contact_as_stranger.to_string().contains("Private concern"),
            "{contact_as_stranger}"
        );

        // A record-level deny on writes reaches every ticket change: the policy above refuses
        // writes to urgent tickets, even to a writer.
        let urgent = request
            .post("/api/tickets")
            .add_header("authorization", bearer(&writer))
            .json(&json!({ "title": "Urgent concern", "priority": "urgent" }))
            .await;
        assert_eq!(urgent.status_code(), 200);
        let urgent_pid = urgent.json::<Value>()["pid"].as_str().unwrap().to_string();
        for (path, body) in [
            (format!("/api/tickets/{urgent_pid}"), json!({ "title": "Renamed" })),
            (format!("/api/tickets/{urgent_pid}/position"), json!({ "position": 0 })),
            (
                format!("/api/tickets/{urgent_pid}/priority"),
                json!({ "priority": "low", "reason": "test" }),
            ),
        ] {
            let refused = request
                .put(&path)
                .add_header("authorization", bearer(&writer))
                .json(&body)
                .await;
            assert_eq!(refused.status_code(), 403, "{path}");
        }
        let refused = request
            .post(&format!("/api/tickets/{urgent_pid}/status"))
            .add_header("authorization", bearer(&writer))
            .json(&json!({ "to": "pending" }))
            .await;
        assert_eq!(refused.status_code(), 403, "status change");
        let refused = request
            .post("/api/activities")
            .add_header("authorization", bearer(&writer))
            .json(&json!({ "subject_kind": "ticket", "subject_pid": urgent_pid,
                           "kind": "note", "summary": "Not allowed" }))
            .await;
        assert_eq!(refused.status_code(), 403, "an activity on the ticket");
        // The service may log one (its rule comes first); the writer may not change or tick it.
        let task = request
            .post("/api/activities")
            .add_header("authorization", bearer(&service))
            .json(&json!({ "subject_kind": "ticket", "subject_pid": urgent_pid, "kind": "task",
                           "summary": "Call back", "due_on": "2026-12-01" }))
            .await;
        assert_eq!(task.status_code(), 200);
        let task_pid = task.json::<Value>()["pid"].as_str().unwrap().to_string();
        let refused = request
            .put(&format!("/api/activities/{task_pid}"))
            .add_header("authorization", bearer(&writer))
            .json(&json!({ "summary": "Changed" }))
            .await;
        assert_eq!(refused.status_code(), 403, "editing the ticket's activity");
        let refused = request
            .put(&format!("/api/activities/{task_pid}/done"))
            .add_header("authorization", bearer(&writer))
            .await;
        assert_eq!(refused.status_code(), 403, "ticking the ticket's task");
        // Read back as the service, which sees it unmasked.
        let unchanged = request
            .get(&format!("/api/tickets/{urgent_pid}"))
            .add_header("authorization", bearer(&service))
            .await
            .json::<Value>();
        assert_eq!(unchanged["ticket"]["title"], "Urgent concern");
        assert_eq!(unchanged["ticket"]["status"], "open");

        // CRM-T32: an account's detail bundles its deals and contacts; they
        // follow the same masking as their own endpoints.
        let account = request
            .post("/api/accounts")
            .add_header("authorization", bearer(&writer))
            .json(&json!({ "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                           "display_name": "Bundled Account" }))
            .await;
        assert_eq!(account.status_code(), 200);
        let account_pid = account.json::<Value>()["pid"].as_str().unwrap().to_string();
        let bundled = request
            .post("/api/deals")
            .add_header("authorization", bearer(&writer))
            .json(&json!({ "name": "Bundled Deal", "pipeline_pid": pipeline_pid,
                           "amount_minor": 700_000, "currency": "GBP",
                           "account_pid": account_pid }))
            .await;
        assert_eq!(bundled.status_code(), 200);
        let masked_account: Value = request
            .get(&format!("/api/accounts/{account_pid}"))
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        assert_eq!(masked_account["deals"].as_array().unwrap().len(), 1);
        schema_check::check(&doc, "AccountDetail", &masked_account, "masked account");
        assert!(
            masked_account["deals"][0]["amount_minor"].is_null(),
            "{masked_account}"
        );
        let full_account: Value = request
            .get(&format!("/api/accounts/{account_pid}"))
            .add_header("authorization", bearer(&service))
            .await
            .json();
        assert_eq!(full_account["deals"][0]["amount_minor"], 700_000);

        // CRM-T38: the audit trail, event stream, and retention report are
        // admin/service-tier reads. An ordinary reader or writer is refused;
        // a service credential is not.
        for path in [
            "/api/audits/recent",
            "/api/audits/verify",
            "/api/events/recent",
            "/api/retention",
        ] {
            for token in [&reader, &writer] {
                assert_eq!(
                    request
                        .get(path)
                        .add_header("authorization", bearer(token))
                        .await
                        .status_code(),
                    403,
                    "{path} must be refused to a non-admin caller"
                );
            }
            assert_eq!(
                request
                    .get(path)
                    .add_header("authorization", bearer(&service))
                    .await
                    .status_code(),
                200,
                "{path} must be open to a service credential"
            );
        }

        // CRM-T32: aggregate money is masked for a masked reader (absent,
        // never zero) and visible to a service credential.
        let forecast_masked: Value = request
            .get("/api/forecast")
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        assert!(
            forecast_masked["totals_minor"].is_null(),
            "{forecast_masked}"
        );
        assert!(forecast_masked["open_deals"].is_number());
        let forecast_full: Value = request
            .get("/api/forecast")
            .add_header("authorization", bearer(&service))
            .await
            .json();
        assert!(forecast_full["totals_minor"].is_object(), "{forecast_full}");
        schema_check::check(&doc, "Forecast", &forecast_full, "service forecast");
        let dash_masked: Value = request
            .get("/api/dashboards/sales")
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        for stage in dash_masked["pipeline_by_stage"]
            .as_object()
            .unwrap()
            .values()
        {
            assert!(stage["totals_minor"].is_null(), "{stage}");
            assert!(stage["count"].is_number());
        }
        schema_check::check(&doc, "SalesDashboard", &dash_masked, "masked sales dashboard");

        // CRM-T32: the insights views follow the same masking.
        let exec_masked: Value = request
            .get("/api/insights/executive")
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        assert!(
            exec_masked["won_value_by_currency_minor"].is_null(),
            "{exec_masked}"
        );
        assert!(exec_masked["deals_won"].is_number());
        schema_check::check(&doc, "ExecutivePack", &exec_masked, "masked executive pack");
        let exec_full: Value = request
            .get("/api/insights/executive")
            .add_header("authorization", bearer(&service))
            .await
            .json();
        assert!(
            exec_full["won_value_by_currency_minor"].is_object(),
            "{exec_full}"
        );
        assert_eq!(
            request
                .get("/api/insights/forecast-trends")
                .add_header("authorization", bearer(&reader))
                .await
                .status_code(),
            200
        );

        // CRM-T44: break-glass. A reasoned, time-limited grant lifts the mask
        // for reads; the grant is listed and reviewed by someone else.
        let short = request
            .post("/api/break-glass")
            .add_header("authorization", bearer(&reader))
            .json(&json!({ "reason": "because" }))
            .await;
        assert_eq!(short.status_code(), 422, "a thin reason is refused");
        let too_long = request
            .post("/api/break-glass")
            .add_header("authorization", bearer(&reader))
            .json(&json!({ "reason": "Patient collapsed, covering colleague absent", "minutes": 600 }))
            .await;
        assert_eq!(too_long.status_code(), 422, "the duration is capped");
        let before: Value = request
            .get("/api/forecast")
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        assert!(before["totals_minor"].is_null(), "masked before the grant");
        // A masked response still satisfies the documented schema.
        schema_check::check(&doc, "Forecast", &before, "masked /api/forecast");
        let granted = request
            .post("/api/break-glass")
            .add_header("authorization", bearer(&reader))
            .json(&json!({ "reason": "Patient collapsed, covering colleague absent" }))
            .await;
        assert_eq!(granted.status_code(), 200, "a plain reader may take break-glass");
        let grant: Value = granted.json();
        schema_check::check(&doc, "Grant", &grant, "POST /api/break-glass");
        let unmasked: Value = request
            .get("/api/forecast")
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        assert!(unmasked["totals_minor"].is_object(), "elevated read is unmasked: {unmasked}");
        schema_check::check(&doc, "Forecast", &unmasked, "unmasked /api/forecast");
        // Elevation is read-only: a reader still cannot write.
        assert_eq!(
            request
                .post("/api/contacts")
                .add_header("authorization", bearer(&reader))
                .json(&json!({ "person_ref": "person:x" }))
                .await
                .status_code(),
            403
        );
        // CRM-R24: a merge is destructive-classified, so a writer is refused
        // and a service credential is not.
        let mut pids = Vec::new();
        for name in ["Merge One", "Merge Two"] {
            let created: Value = request
                .post("/api/contacts")
                .add_header("authorization", bearer(&service))
                .json(&json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                                "display_name": name }))
                .await
                .json();
            pids.push(created["pid"].as_str().unwrap().to_string());
        }
        let merge_body = json!({ "into_pid": pids[1], "reason": "same person" });
        assert_eq!(
            request
                .post(&format!("/api/contacts/{}/merge", pids[0]))
                .add_header("authorization", bearer(&writer))
                .json(&merge_body)
                .await
                .status_code(),
            403,
            "a writer cannot merge"
        );
        let merged: Value = request
            .post(&format!("/api/contacts/{}/merge", pids[0]))
            .add_header("authorization", bearer(&service))
            .json(&merge_body)
            .await
            .json();
        assert_eq!(merged["survivor_pid"], pids[1], "{merged}");
        let unmerge_body = json!({ "reason": "wrong person" });
        assert_eq!(
            request
                .post(&format!("/api/contacts/{}/unmerge", pids[0]))
                .add_header("authorization", bearer(&writer))
                .json(&unmerge_body)
                .await
                .status_code(),
            403,
            "a writer cannot unmerge"
        );
        let undone: Value = request
            .post(&format!("/api/contacts/{}/unmerge", pids[0]))
            .add_header("authorization", bearer(&service))
            .json(&unmerge_body)
            .await
            .json();
        assert_eq!(undone["merged_pid"], pids[0], "{undone}");
        // The review surface is admin/service tier.
        assert_eq!(
            request
                .get("/api/break-glass")
                .add_header("authorization", bearer(&reader))
                .await
                .status_code(),
            403
        );
        let listing: Value = request
            .get("/api/break-glass")
            .add_header("authorization", bearer(&service))
            .await
            .json();
        assert!(listing["unreviewed"].as_u64().unwrap() >= 1, "{listing}");
        schema_check::check(&doc, "Grants", &listing, "GET /api/break-glass");
        let pid = grant["pid"].as_str().unwrap();
        // The grantee cannot review their own grant.
        let own = request
            .post("/api/break-glass")
            .add_header("authorization", bearer(&service))
            .json(&json!({ "reason": "Service account incident drill, supervised" }))
            .await
            .json::<Value>();
        assert_eq!(
            request
                .post(&format!("/api/break-glass/{}/review", own["pid"].as_str().unwrap()))
                .add_header("authorization", bearer(&service))
                .json(&json!({ "note": "reviewing my own grant" }))
                .await
                .status_code(),
            403
        );
        // Someone else reviews it, once.
        let review_path = format!("/api/break-glass/{pid}/review");
        let reviewed = request
            .post(&review_path)
            .add_header("authorization", bearer(&service))
            .json(&json!({ "note": "Confirmed against the incident log" }))
            .await;
        assert_eq!(reviewed.status_code(), 200);
        schema_check::check(&doc, "Reviewed", &reviewed.json::<Value>(), "review");
        assert_eq!(
            request
                .post(&review_path)
                .add_header("authorization", bearer(&service))
                .json(&json!({ "note": "Confirmed against the incident log" }))
                .await
                .status_code(),
            422
        );
    })
    .await;
}

/// MCP (CRM-R30): a tool call is decided as the caller, because it is the same REST request through
/// the same stack. A reader cannot write, a stranger sees masked values, nobody without a token
/// gets data, and every call is audited with the agent marker.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn mcp_tool_calls_are_decided_as_the_caller() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
        s.mcp_writes = true;
    });
    let reader = sign_as(&kid, "mcp-reader", &[]);
    let writer = sign_as(&kid, "mcp-writer", &[("access", &["write"])]);
    let owner_sub = uuid::Uuid::new_v4();
    let owner = sign_as(&kid, &owner_sub.to_string(), &[]);

    request::<App, _, _>(|request, _ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        let call = |token: Option<String>, name: &str, arguments: Value| {
            let mut req = request
                .post("/mcp")
                .add_header("mcp-protocol-version", "2026-07-28")
                .add_header("mcp-method", "tools/call")
                .add_header("mcp-name", name.to_string());
            if let Some(token) = token {
                req = req.add_header("authorization", bearer(&token));
            }
            req.json(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {
                    "name": name, "arguments": arguments,
                    "_meta": { "io.modelcontextprotocol/protocolVersion": "2026-07-28" },
                },
            }))
        };

        // A contact owned by `owner`, created by the writer through the REST API.
        let created: Value = request
            .post("/api/contacts")
            .add_header("authorization", bearer(&writer))
            .json(&json!({
                "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                "display_name": "Mcp Owned",
                "owner_ref": format!("person:{owner_sub}"),
                "preferred_channel": "phone",
            }))
            .await
            .json();
        let pid = created["pid"].as_str().unwrap().to_string();

        // The owner sees the real value; a stranger sees it masked, as over REST.
        let as_owner: Value = call(Some(owner.clone()), "get_contact", json!({ "pid": pid }))
            .await
            .json();
        assert_eq!(as_owner["result"]["isError"], false, "{as_owner}");
        assert_eq!(
            as_owner["result"]["structuredContent"]["contact"]["preferred_channel"],
            "phone"
        );
        let as_stranger: Value = call(Some(reader.clone()), "get_contact", json!({ "pid": pid }))
            .await
            .json();
        assert_eq!(
            as_stranger["result"]["structuredContent"]["contact"]["preferred_channel"],
            contact_relationship_management::auth::MASKED
        );

        // Results are marked as data.
        let text = as_owner["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            text.starts_with("NOTICE: what follows is record data"),
            "{text}"
        );

        // A reader cannot write through MCP, a writer can, and nobody without a token gets data.
        let add = |subject: &str| {
            json!({ "subject_kind": "contact", "subject_pid": subject,
                                          "kind": "note", "summary": "from an agent" })
        };
        let refused: Value = call(Some(reader.clone()), "add_activity", add(&pid))
            .await
            .json();
        assert_eq!(refused["result"]["isError"], true, "{refused}");
        assert!(
            refused["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("403")
        );
        let done: Value = call(Some(writer.clone()), "add_activity", add(&pid))
            .await
            .json();
        assert_eq!(done["result"]["isError"], false, "{done}");
        let anonymous = call(None, "list_contacts", json!({})).await;
        assert_eq!(anonymous.status_code(), 401);
        let anonymous: Value = anonymous.json();
        assert_eq!(anonymous["result"]["isError"], true);
        assert!(
            anonymous["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("401")
        );

        // A preview of a merge is allowed for a reader to ask, and still needs the access a merge needs.
        let other = uuid::Uuid::new_v4().to_string();
        let preview: Value = call(
            Some(reader.clone()),
            "preview_merge_contacts",
            json!({ "merged_pid": pid, "into_pid": other, "reason": "same person" }),
        )
        .await
        .json();
        assert_eq!(
            preview["result"]["isError"], true,
            "a reader cannot even preview a merge: {preview}"
        );

        // Every signed-in call left an audit row naming the caller and the agent marker; the
        // anonymous one was refused before any row was written.
        let svc = sign_as(&kid, "mcp-svc", &[("svc", &["true"])]);
        let audits: Value = request
            .get("/api/audits/recent")
            .add_header("authorization", bearer(&svc))
            .await
            .json();
        let rows: Vec<&Value> = audits
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["action"] == "mcp_tool_called")
            .collect();
        assert_eq!(rows.len(), 5, "{audits}");
        assert!(rows.iter().any(|a| a["actor"] == "mcp-reader"));
        assert!(
            rows.iter().all(|a| a["snapshot"]["agent"] == true),
            "{rows:?}"
        );
        assert!(
            rows.iter().any(
                |a| a["snapshot"]["tool"] == "add_activity" && a["snapshot"]["kind"] == "write"
            )
        );
        assert!(
            !audits.to_string().contains("from an agent"),
            "the free text an agent passed is not audited"
        );
    })
    .await;
}

/// CRM-R32: a reminder is made only if the assignee may read the record, the inbox is the caller's
/// own, and a record that becomes unreadable drops out of the inbox. The policy denies reading an
/// inactive contact to everyone but machine peers.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn notifications_are_made_and_shown_only_for_records_the_recipient_may_read() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let assignee_sub = uuid::Uuid::new_v4();
    let assignee = sign_as(&kid, &assignee_sub.to_string(), &[]);
    let reader = sign_as(&kid, "inbox-reader", &[]);
    let writer = sign_as(&kid, "inbox-writer", &[("access", &["write"])]);
    let service = sign_as(&kid, "inbox-svc", &[("svc", &["true"])]);

    request::<App, _, _>(|request, ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        let mut contacts = Vec::new();
        for name in ["Readable", "Hidden"] {
            let created: Value = request
                .post("/api/contacts")
                .add_header("authorization", bearer(&writer))
                .json(&json!({
                    "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                    "display_name": name,
                }))
                .await
                .json();
            let pid = created["pid"].as_str().unwrap().to_string();
            let remind = (contact_relationship_management::clock::now()
                - jiff::SignedDuration::from_hours(1))
            .to_rfc3339();
            request
                .post("/api/activities")
                .add_header("authorization", bearer(&writer))
                .json(&json!({
                    "subject_kind": "contact", "subject_pid": pid, "kind": "task",
                    "summary": "Follow up", "assignee_ref": format!("person:{assignee_sub}"),
                    "remind_at": remind,
                }))
                .await
                .assert_status_ok();
            contacts.push(pid);
        }
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "UPDATE contacts SET status = 'inactive' WHERE pid = '{}'",
            contacts[1]
        )))
        .execute(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();

        // Sweeping is an admin action; the assignee, with no attributes, may not read the
        // inactive contact, so only the readable one is notified.
        assert_eq!(
            request
                .post("/api/notifications/sweep")
                .add_header("authorization", bearer(&writer))
                .await
                .status_code(),
            403
        );
        let swept: Value = request
            .post("/api/notifications/sweep")
            .add_header("authorization", bearer(&service))
            .await
            .json();
        assert_eq!(swept, json!({ "created": 1, "suppressed": 1 }));

        assert_eq!(request.get("/api/notifications").await.status_code(), 401);
        let mine: Vec<Value> = request
            .get("/api/notifications")
            .add_header("authorization", bearer(&assignee))
            .await
            .json();
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0]["subject_pid"], contacts[0]);
        // A reader may read their own (empty) inbox and mark things read, but sees nothing of
        // the assignee's, and cannot mark theirs read.
        let theirs: Vec<Value> = request
            .get("/api/notifications")
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        assert!(theirs.is_empty());
        let pid = mine[0]["pid"].as_str().unwrap();
        assert_eq!(
            request
                .put(&format!("/api/notifications/{pid}/read"))
                .add_header("authorization", bearer(&reader))
                .await
                .status_code(),
            404
        );

        // The policy is asked again at read time: once the record becomes unreadable the
        // notification is gone from the list and the count.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "UPDATE contacts SET status = 'inactive' WHERE pid = '{}'",
            contacts[0]
        )))
        .execute(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();
        let after: Vec<Value> = request
            .get("/api/notifications")
            .add_header("authorization", bearer(&assignee))
            .await
            .json();
        assert!(after.is_empty());
        let unread: Value = request
            .get("/api/notifications/unread-count")
            .add_header("authorization", bearer(&assignee))
            .await
            .json();
        assert_eq!(unread["unread"], 0);
        // Reading marks it read for the one who owns it, and is allowed to a reader-tier caller.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "UPDATE contacts SET status = 'active' WHERE pid = '{}'",
            contacts[0]
        )))
        .execute(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();
        request
            .put(&format!("/api/notifications/{pid}/read"))
            .add_header("authorization", bearer(&assignee))
            .await
            .assert_status_ok();
    })
    .await;
}

/// CRM-R33: search leaves out a contact the policy denies the caller, shows a masked caller only
/// names (never the masked field), and needs a token.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn search_leaves_out_what_the_caller_may_not_read() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let reader = sign_as(&kid, "search-reader", &[]);
    let writer = sign_as(&kid, "search-writer", &[("access", &["write"])]);
    let service = sign_as(&kid, "search-svc", &[("svc", &["true"])]);

    request::<App, _, _>(|request, ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        let mut pids = Vec::new();
        for name in ["Wexford Open", "Wexford Hidden"] {
            let created: Value = request
                .post("/api/contacts")
                .add_header("authorization", bearer(&writer))
                .json(
                    &json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                               "display_name": name, "preferred_channel": "phone" }),
                )
                .await
                .json();
            pids.push(created["pid"].as_str().unwrap().to_string());
        }
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "UPDATE contacts SET status = 'inactive' WHERE pid = '{}'",
            pids[1]
        )))
        .execute(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();
        assert_eq!(
            request.get("/api/search?q=wexford").await.status_code(),
            401
        );
        let as_reader: Vec<Value> = request
            .get("/api/search?q=wexford")
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        let found: Vec<&str> = as_reader
            .iter()
            .map(|h| h["pid"].as_str().unwrap())
            .collect();
        assert_eq!(found, [pids[0].as_str()], "the denied contact is left out");
        assert!(
            !as_reader[0].to_string().contains("phone"),
            "no masked field is returned"
        );
        // A machine peer may read both.
        let as_service: Vec<Value> = request
            .get("/api/search?q=wexford")
            .add_header("authorization", bearer(&service))
            .await
            .json();
        assert_eq!(as_service.len(), 2);
        // Searching for the masked field's value finds nothing: it is not indexed.
        let by_channel: Vec<Value> = request
            .get("/api/search?q=phone")
            .add_header("authorization", bearer(&service))
            .await
            .json();
        assert!(by_channel.is_empty());
    })
    .await;
}

/// CRM-R34: importing needs write access, and duplicate advice never names a contact the caller
/// may not read.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn lead_import_needs_write_and_advice_hides_unreadable_contacts() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let reader = sign_as(&kid, "import-reader", &[]);
    let writer = sign_as(&kid, "import-writer", &[("access", &["write"])]);
    let service = sign_as(&kid, "import-svc", &[("svc", &["true"])]);

    request::<App, _, _>(|request, ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        let created: Value = request
            .post("/api/contacts")
            .add_header("authorization", bearer(&writer))
            .json(
                &json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                           "display_name": "Quentin Vanderbilt" }),
            )
            .await
            .json();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "UPDATE contacts SET status = 'inactive' WHERE pid = '{}'",
            created["pid"].as_str().unwrap()
        )))
        .execute(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();
        let body =
            json!({ "csv": "Name\nQuentin Vanderbilt\n", "mapping": { "display_name": "Name" } });
        assert_eq!(
            request
                .post("/api/lead-imports/preview")
                .add_header("authorization", bearer(&reader))
                .json(&body)
                .await
                .status_code(),
            403,
            "a reader cannot import"
        );
        let as_writer: Value = request
            .post("/api/lead-imports/preview")
            .add_header("authorization", bearer(&writer))
            .json(&body)
            .await
            .json();
        assert!(
            as_writer["report"][0]["likely_duplicates"]
                .as_array()
                .unwrap()
                .is_empty(),
            "the writer may not read that contact: {as_writer}"
        );
        let as_service: Value = request
            .post("/api/lead-imports/preview")
            .add_header("authorization", bearer(&service))
            .json(&body)
            .await
            .json();
        assert_eq!(
            as_service["report"][0]["likely_duplicates"][0]["kind"], "contact",
            "{as_service}"
        );
    })
    .await;
}

/// CRM-R35: a shared view is read by another user, a private one is not, only the owner changes
/// a view, a reader may keep views of their own, and applying a shared view gives a masked reader
/// nothing the list would not.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn views_are_shared_without_sharing_access() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let writer = sign_as(&kid, "views-writer", &[("access", &["write"])]);
    let reader = sign_as(&kid, "views-reader", &[]);

    request::<App, _, _>(|request, _ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        let view = |name: &str, shared: bool| {
            json!({ "kind": "contact", "name": name, "filter": { "status": ["active"] },
                    "columns": ["display_name", "status"], "shared": shared })
        };
        assert_eq!(request.get("/api/views").await.status_code(), 401);
        let shared: Value = request
            .post("/api/views")
            .add_header("authorization", bearer(&writer))
            .json(&view("Team contacts", true))
            .await
            .json();
        let private: Value = request
            .post("/api/views")
            .add_header("authorization", bearer(&writer))
            .json(&view("Mine only", false))
            .await
            .json();
        let (shared, private) = (
            shared["pid"].as_str().unwrap().to_string(),
            private["pid"].as_str().unwrap().to_string(),
        );

        // The reader sees the shared view, marked as not theirs, and not the private one.
        let seen: Vec<Value> = request
            .get("/api/views?kind=contact")
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        let pids: Vec<&str> = seen.iter().map(|v| v["pid"].as_str().unwrap()).collect();
        assert!(pids.contains(&shared.as_str()) && !pids.contains(&private.as_str()));
        assert_eq!(
            seen.iter().find(|v| v["pid"] == shared.as_str()).unwrap()["mine"],
            false
        );

        // Not theirs to change: 403 for the shared one, 404 for the private one.
        let attempt = view("Hijacked", true);
        assert_eq!(
            request
                .put(&format!("/api/views/{shared}"))
                .add_header("authorization", bearer(&reader))
                .json(&attempt)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .delete(&format!("/api/views/{private}"))
                .add_header("authorization", bearer(&reader))
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .delete(&format!("/api/views/{shared}"))
                .add_header("authorization", bearer(&reader))
                .await
                .status_code(),
            403
        );

        // A reader may keep views of their own, even though they cannot write data.
        request
            .post("/api/views")
            .add_header("authorization", bearer(&reader))
            .json(&view("Mine only", false))
            .await
            .assert_status_ok();
        assert_eq!(
            request
                .post("/api/contacts")
                .add_header("authorization", bearer(&reader))
                .json(
                    &json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                               "display_name": "Nope" })
                )
                .await
                .status_code(),
            403
        );

        // The view carries no record data, and the list the reader applies it to is still masked.
        assert!(!seen.iter().any(|v| v.to_string().contains("phone")));
        let created: Value = request
            .post("/api/contacts")
            .add_header("authorization", bearer(&writer))
            .json(
                &json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                           "display_name": "View Subject", "preferred_channel": "phone" }),
            )
            .await
            .json();
        let listed: Vec<Value> = request
            .get("/api/contacts")
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        let row = listed
            .iter()
            .find(|c| c["pid"] == created["pid"])
            .expect("the reader lists the contact");
        assert_ne!(row["preferred_channel"], "phone", "still masked: {row}");

        // The owner changes and deletes their own.
        request
            .put(&format!("/api/views/{shared}"))
            .add_header("authorization", bearer(&writer))
            .json(&view("Team contacts", false))
            .await
            .assert_status_ok();
        request
            .delete(&format!("/api/views/{shared}"))
            .add_header("authorization", bearer(&writer))
            .await
            .assert_status_ok();
    })
    .await;
}

/// Ordinary preview must not turn into a lookup of registered consent codes.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn contact_import_jurisdiction_preview_requires_privilege() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let writer = sign_as(&kid, "writer", &[("access", &["write"])]);
    let service = sign_as(&kid, "service", &[("svc", &["true"])]);
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        sqlx::query("INSERT INTO consent_jurisdictions (code, layer) VALUES ('XA', 'national')")
            .execute(pool)
            .await
            .unwrap();
        let csv = "Name,Email,Code\nAda,a@example.test,XA";
        let preview = "/api/contact-imports/preview";
        let commit = "/api/contact-imports";
        let mapping = json!({"display_name":"Name","email":"Email"});
        let plain = json!({"csv":csv,"mapping":mapping});
        let mut mapped = plain.clone();
        mapped["mapping"]["consent_jurisdiction"] = json!("Code");
        let mut save = mapped.clone();
        save["source_note"] = json!("List");
        save["obtained_on"] = json!("2026-01-01");
        for (token, path, body, expected) in [
            (&writer, preview, &plain, 200),
            (&writer, preview, &mapped, 403),
            (&writer, commit, &save, 403),
            (&service, preview, &mapped, 200),
            (&service, commit, &save, 200),
        ] {
            let reply = request
                .post(path)
                .add_header("authorization", format!("Bearer {token}"))
                .json(body)
                .await;
            assert_eq!(reply.status_code(), expected, "{path} {}", reply.text());
        }
        let saved: Vec<String> = sqlx::query_scalar("SELECT consent_jurisdiction FROM contacts")
            .fetch_all(pool)
            .await
            .unwrap();
        assert_eq!(saved, ["XA"]);
    })
    .await;
}

/// CRM-D21: changing a contact's profile needs the privileged decision, including
/// a removal that would switch the contact to the campaign's fallback.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn contact_jurisdiction_requires_privilege_even_to_clear() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let writer = sign_as(&kid, "contact-writer", &[("access", &["write"])]);
    let service = sign_as(&kid, "contact-service", &[("svc", &["true"])]);
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        sqlx::query("INSERT INTO consent_jurisdictions (code, layer) VALUES ('XA', 'national'), ('XB', 'national')")
            .execute(pool).await.unwrap();
        let body = json!({"person_ref":super::a_person(), "display_name":"Profile subject",
                          "consent_jurisdiction":"XA"});
        let denied = request.post("/api/contacts")
            .add_header("authorization", format!("Bearer {writer}"))
            .json(&body).await;
        assert_eq!(denied.status_code(), 403);
        let created: Value = request.post("/api/contacts")
            .add_header("authorization", format!("Bearer {service}"))
            .json(&body).await.json();
        let pid = created["pid"].as_str().unwrap();
        let path = format!("/api/contacts/{pid}");
        for code in [Some("XB"), Some("ZZ"), None] {
            let refused = request.put(&path)
                .add_header("authorization", format!("Bearer {writer}"))
                .json(&json!({"consent_jurisdiction":code,"job_title":"Refused"})).await;
            assert_eq!(refused.status_code(), 403);
        }
        let updated: Value = request.put(&path)
            .add_header("authorization", format!("Bearer {writer}"))
            .json(&json!({"given_name":"Ada"})).await.json();
        assert_eq!(updated["consent_jurisdiction"], "XA");
        assert_eq!(updated["marketing_consent"], "never");
        assert_eq!(updated["job_title"], Value::Null);
        for code in ["", "xa", "ZZ", " XB "] {
            let refused = request.put(&path)
                .add_header("authorization", format!("Bearer {service}"))
                .json(&json!({"consent_jurisdiction":code, "job_title":"Refused"})).await;
            refused.assert_status_unprocessable_entity();
            assert_eq!(refused.json::<Value>()["errors"][0]["pointer"], "/consent_jurisdiction");
        }
        for code in [Some("XB"), None] {
            request.put(&path)
                .add_header("authorization", format!("Bearer {service}"))
                .json(&json!({"consent_jurisdiction":code})).await.assert_status_ok();
            let fetched: Value = request.get(&path)
                .add_header("authorization", format!("Bearer {service}")).await.json();
            let row = &fetched["contact"];
            assert_eq!(row["consent_jurisdiction"], json!(code));
            assert_eq!(row["marketing_consent"], "never");
            assert_eq!(row["job_title"], Value::Null);
            assert_eq!(row["given_name"], "Ada");
        }
        let snapshots: Vec<Value> = sqlx::query_scalar(
            "SELECT snapshot FROM audit_logs WHERE entity = 'contact' AND entity_pid = $1::uuid \
             AND action IN ('created','updated') ORDER BY id"
        ).bind(pid).fetch_all(pool).await.unwrap();
        assert_eq!(snapshots.len(), 4);
        for (index, snapshot) in snapshots.iter().enumerate() {
            let field = if index == 1 { "given_name" } else { "consent_jurisdiction" };
            assert_eq!(snapshot["fields"], json!([field]));
            let audit = snapshot.to_string();
            assert!(!audit.contains("XA") && !audit.contains("XB"));
        }
    }).await;
}

/// CRM-D21: a writer may create a send. Choosing its fallback code needs the
/// administrator or service permission, even when the code does not exist.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn consent_jurisdiction_on_a_send_requires_privilege_and_an_audit() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let writer = sign_as(&kid, "send-writer", &[("access", &["write"])]);
    let service = sign_as(&kid, "send-service", &[("svc", &["true"])]);
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        sqlx::query(
            "INSERT INTO consent_jurisdictions (code, layer, parent) VALUES \
             ('XB', 'national', NULL), ('XB-01', 'subnational', 'XB')",
        )
        .execute(pool)
        .await
        .unwrap();
        let step = json!({"delay_hours":0,"template_ref":"welcome","body":"Hello"});
        for (path, mut body, pointer) in [
            (
                "/api/campaigns",
                json!({"name":"News","currency":"GBP"}),
                "/consent_jurisdiction",
            ),
            (
                "/api/nurture-sequences",
                json!({"name":"Welcome","steps":[step]}),
                "/sequence/consent_jurisdiction",
            ),
        ] {
            for (token, code, status) in [
                (&writer, None, 200),
                (&writer, Some("XB-01"), 403),
                (&writer, Some("ZZ"), 403),
                (&service, Some(""), 422),
                (&service, Some("xb-01"), 422),
                (&service, Some(" XB-01 "), 422),
                (&service, Some("ZZ"), 422),
                (&service, Some("XB-01"), 200),
            ] {
                body["consent_jurisdiction"] = json!(code);
                let response = request
                    .post(path)
                    .add_header("authorization", format!("Bearer {token}"))
                    .json(&body)
                    .await;
                assert_eq!(
                    response.status_code(),
                    status,
                    "{path} {code:?} {}",
                    response.text()
                );
            }
            let listed: Vec<Value> = request
                .get(path)
                .add_header("authorization", format!("Bearer {service}"))
                .await
                .json();
            assert_eq!(listed.len(), 2, "{listed:?}");
            assert!(
                listed
                    .iter()
                    .any(|v| v.pointer(pointer) == Some(&Value::Null))
            );
            assert!(
                listed
                    .iter()
                    .any(|v| v.pointer(pointer) == Some(&json!("XB-01")))
            );
        }
        let audits: Vec<String> = sqlx::query_scalar(
            "SELECT entity FROM audit_logs WHERE actor = 'send-service' AND action = 'created' \
             AND snapshot->>'consent_jurisdiction' = 'XB-01' ORDER BY entity",
        )
        .fetch_all(pool)
        .await
        .unwrap();
        assert_eq!(audits, ["campaign", "nurture_sequence"]);
    })
    .await;
}

/// CRM-R36: writing a template is a write; previewing a draft stores nothing, so a reader may.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_reader_may_preview_a_template_but_not_save_one() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let writer = sign_as(&kid, "templates-writer", &[("access", &["write"])]);
    let reader = sign_as(&kid, "templates-reader", &[]);

    request::<App, _, _>(|request, _ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        let draft = json!({ "name": "Autumn", "subject": "Hi {{given_name}}",
                            "body": "Hello\n{{unsubscribe_url}}" });
        assert_eq!(request.get("/api/email-templates").await.status_code(), 401);
        assert_eq!(
            request
                .post("/api/email-templates")
                .add_header("authorization", bearer(&reader))
                .json(&draft)
                .await
                .status_code(),
            403
        );
        let preview = request
            .post("/api/email-templates/preview")
            .add_header("authorization", bearer(&reader))
            .json(&draft_without_name(&draft))
            .await;
        preview.assert_status_ok();
        assert_eq!(preview.json::<Value>()["subject"], "Hi Alex");
        request
            .post("/api/email-templates")
            .add_header("authorization", bearer(&writer))
            .json(&draft)
            .await
            .assert_status_ok();
        // A reader can read what the writer saved.
        let listed: Vec<Value> = request
            .get("/api/email-templates")
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        assert_eq!(listed.len(), 1);
    })
    .await;
}

fn draft_without_name(draft: &Value) -> Value {
    json!({ "subject": draft["subject"], "body": draft["body"] })
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn only_admins_or_services_may_manage_or_run_workflows() {
    let (keys, kid) = keys_and_kid();
    // The built-in policy: it is the one that gives `access=admin` the admin-only routes.
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
    });
    let admin = sign_as(&kid, "workflows-admin", &[("access", &["admin"])]);
    let writer = sign_as(&kid, "workflows-writer", &[("access", &["write"])]);
    let reader = sign_as(&kid, "workflows-reader", &[]);

    request::<App, _, _>(|request, _ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        let draft = json!({ "name": "Greet", "trigger": "contact_created",
                            "actions": [{ "type": "create_task", "summary": "Say hello" }] });
        assert_eq!(request.get("/api/workflows").await.status_code(), 401);
        for token in [&reader, &writer] {
            assert_eq!(
                request
                    .post("/api/workflows")
                    .add_header("authorization", bearer(token))
                    .json(&draft)
                    .await
                    .status_code(),
                403
            );
            assert_eq!(
                request
                    .get("/api/workflows")
                    .add_header("authorization", bearer(token))
                    .await
                    .status_code(),
                403
            );
        }
        let made: Value = request
            .post("/api/workflows")
            .add_header("authorization", bearer(&admin))
            .json(&draft)
            .await
            .json();
        let pid = made["pid"].as_str().unwrap();
        request
            .get("/api/workflows")
            .add_header("authorization", bearer(&admin))
            .await
            .assert_status_ok();
        assert_eq!(
            request
                .post(&format!("/api/workflows/{pid}/dry-run"))
                .add_header("authorization", bearer(&writer))
                .await
                .status_code(),
            403
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_masked_read_hides_personal_custom_fields_and_a_reader_cannot_set_any() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let service = sign_as(&kid, "fields-svc", &[("svc", &["true"])]);
    let reader = sign_as(&kid, "fields-reader", &[]);

    request::<App, _, _>(|request, _ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        for (key, sensitivity) in [("plan", "business"), ("hobby", "personal")] {
            request
                .post("/api/custom-fields")
                .add_header("authorization", bearer(&service))
                .json(
                    &json!({ "entity": "contact", "key": key, "label": key, "kind": "text",
                               "sensitivity": sensitivity }),
                )
                .await
                .assert_status_ok();
        }
        let made: Value = request
            .post("/api/contacts")
            .add_header("authorization", bearer(&service))
            .json(
                &json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                           "display_name": "Masked Fields" }),
            )
            .await
            .json();
        let url = format!(
            "/api/contacts/{}/custom-fields",
            made["pid"].as_str().unwrap()
        );
        request
            .put(&url)
            .add_header("authorization", bearer(&service))
            .json(&json!({ "values": { "plan": "Pro", "hobby": "sailing" } }))
            .await
            .assert_status_ok();

        let seen = |token: String| {
            let request = &request;
            let url = url.clone();
            async move {
                request
                    .get(&url)
                    .add_header("authorization", bearer(&token))
                    .await
                    .json::<Vec<Value>>()
            }
        };
        let masked = seen(reader.clone()).await;
        let by = |rows: &[Value], key: &str| rows.iter().find(|v| v["key"] == key).unwrap().clone();
        assert_eq!(by(&masked, "plan")["value"], "Pro");
        assert_eq!(by(&masked, "hobby")["value"], Value::Null);
        assert_eq!(by(&masked, "hobby")["masked"], true);
        let full = seen(service.clone()).await;
        assert_eq!(by(&full, "hobby")["value"], "sailing");
        assert_eq!(by(&full, "hobby")["masked"], false);

        // A reader sets nothing, declares nothing.
        assert_eq!(
            request
                .put(&url)
                .add_header("authorization", bearer(&reader))
                .json(&json!({ "values": { "plan": "Free" } }))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .post("/api/custom-fields")
                .add_header("authorization", bearer(&reader))
                .json(
                    &json!({ "entity": "contact", "key": "x", "label": "x", "kind": "text",
                               "sensitivity": "business" })
                )
                .await
                .status_code(),
            403
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_masked_reader_cannot_list_or_fetch_files_and_cannot_attach_any() {
    let dir = std::env::temp_dir().join(format!("crm-attach-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir_text = dir.to_string_lossy().to_string();
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
        s.attachment_dir = Some(dir_text);
    });
    let service = sign_as(&kid, "files-svc", &[("svc", &["true"])]);
    let reader = sign_as(&kid, "files-reader", &[]);

    request::<App, _, _>(|request, _ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        let made: Value = request
            .post("/api/contacts")
            .add_header("authorization", bearer(&service))
            .json(
                &json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                           "display_name": "Files Behind Mask" }),
            )
            .await
            .json();
        let contact = made["pid"].as_str().unwrap().to_string();
        let url = format!("/api/contacts/{contact}/attachments?name=note.txt");
        let stored: Value = request
            .post(&url)
            .add_header("authorization", bearer(&service))
            .content_type("application/octet-stream")
            .bytes(axum::body::Bytes::from_static(b"private words"))
            .await
            .json();
        let pid = stored["pid"].as_str().unwrap().to_string();

        for (method, target) in [
            ("get", format!("/api/contacts/{contact}/attachments")),
            ("get", format!("/api/attachments/{pid}/content")),
        ] {
            let r = request
                .get(&target)
                .add_header("authorization", bearer(&reader))
                .await;
            assert_eq!(r.status_code(), 403, "{method} {target}");
        }
        assert_eq!(
            request
                .post(&url)
                .add_header("authorization", bearer(&reader))
                .content_type("application/octet-stream")
                .bytes(axum::body::Bytes::from_static(b"nope"))
                .await
                .status_code(),
            403
        );
        let own = request
            .get(&format!("/api/attachments/{pid}/content"))
            .add_header("authorization", bearer(&service))
            .await;
        own.assert_status_ok();
        assert_eq!(own.as_bytes().as_ref(), b"private words");
    })
    .await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_masked_reader_cannot_see_tags_and_a_tag_filter_does_not_show_masked_records() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let service = sign_as(&kid, "tags-svc", &[("svc", &["true"])]);
    let reader = sign_as(&kid, "tags-reader", &[]);

    request::<App, _, _>(|request, _ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        let made: Value = request
            .post("/api/contacts")
            .add_header("authorization", bearer(&service))
            .json(
                &json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                           "display_name": "Tagged Behind Mask" }),
            )
            .await
            .json();
        let contact = made["pid"].as_str().unwrap().to_string();
        request
            .put(&format!("/api/contacts/{contact}/tags"))
            .add_header("authorization", bearer(&service))
            .json(&json!({ "tags": ["sensitive-label"] }))
            .await
            .assert_status_ok();

        // The unmasked caller sees the tag and finds the record by it.
        let own: Vec<Value> = request
            .get("/api/contacts?tag=sensitive-label")
            .add_header("authorization", bearer(&service))
            .await
            .json();
        assert_eq!(own.len(), 1);

        // The masked reader sees neither the tag nor, by filtering, which records carry it.
        let segment: Value = request
            .post("/api/segments")
            .add_header("authorization", bearer(&service))
            .json(&json!({"name":"Tagged","filter":{"tags":["sensitive-label"]}}))
            .await
            .json();
        let campaign: Value = request
            .post("/api/campaigns")
            .add_header("authorization", bearer(&service))
            .json(&json!({"name":"Private","currency":"JPY","segment_pid":segment["pid"]}))
            .await
            .json();
        let path = format!(
            "/api/campaigns/{}/preview",
            campaign["pid"].as_str().unwrap()
        );
        request
            .get(&path)
            .add_header("authorization", bearer(&service))
            .await
            .assert_status_ok();
        assert_eq!(
            request
                .get(&path)
                .add_header("authorization", bearer(&reader))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get(&format!("/api/contacts/{contact}/tags"))
                .add_header("authorization", bearer(&reader))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .put(&format!("/api/contacts/{contact}/tags"))
                .add_header("authorization", bearer(&reader))
                .json(&json!({ "tags": ["x"] }))
                .await
                .status_code(),
            403
        );
        let hidden: Vec<Value> = request
            .get("/api/contacts?tag=sensitive-label")
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        assert!(hidden.is_empty(), "{hidden:?}");
        // Unfiltered, the reader still gets the masked list as before.
        let masked: Vec<Value> = request
            .get("/api/contacts")
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        assert!(!masked.is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_masked_reader_may_count_but_not_sum_or_use_tags_and_shared_reports_stay_the_owners() {
    let _plain = super::no_suppression();
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let service = sign_as(&kid, "reports-svc", &[("svc", &["true"])]);
    let reader = sign_as(&kid, "reports-reader", &[]);

    request::<App, _, _>(|request, _ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        let run = |token: String, spec: Value| {
            let request = &request;
            async move {
                request
                    .post("/api/reports/run")
                    .add_header("authorization", bearer(&token))
                    .json(&spec)
                    .await
                    .status_code()
            }
        };
        let count = json!({ "kind": "contact", "group_by": "status" });
        let sum = json!({ "kind": "deal", "group_by": "state", "measure": "sum_amount" });
        let tagged = json!({ "kind": "contact", "group_by": "tag" });
        assert_eq!(run(reader.clone(), count.clone()).await, 200);
        assert_eq!(run(reader.clone(), sum.clone()).await, 403);
        assert_eq!(run(reader.clone(), tagged.clone()).await, 403);
        assert_eq!(run(service.clone(), sum).await, 200);
        assert_eq!(run(service.clone(), tagged).await, 200);

        // A reader may save a report (it is not CRM data), and a shared one is run but not changed
        // by someone else; a private one is not even seen.
        let shared = request
            .post("/api/reports")
            .add_header("authorization", bearer(&service))
            .json(&json!({ "name": "Shared", "spec": count, "shared": true }))
            .await;
        shared.assert_status_ok();
        let shared = shared.json::<Value>()["pid"].as_str().unwrap().to_string();
        let private = request
            .post("/api/reports")
            .add_header("authorization", bearer(&service))
            .json(&json!({ "name": "Private", "spec": count, "shared": false }))
            .await
            .json::<Value>()["pid"]
            .as_str()
            .unwrap()
            .to_string();
        let seen: Vec<Value> = request
            .get("/api/reports")
            .add_header("authorization", bearer(&reader))
            .await
            .json();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["mine"], false);
        request
            .get(&format!("/api/reports/{shared}/run"))
            .add_header("authorization", bearer(&reader))
            .await
            .assert_status_ok();
        assert_eq!(
            request
                .get(&format!("/api/reports/{private}/run"))
                .add_header("authorization", bearer(&reader))
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .delete(&format!("/api/reports/{shared}"))
                .add_header("authorization", bearer(&reader))
                .await
                .status_code(),
            403
        );
        let own = request
            .post("/api/reports")
            .add_header("authorization", bearer(&reader))
            .json(
                &json!({ "name": "Mine", "spec": json!({ "kind": "lead", "group_by": "source" }) }),
            )
            .await;
        own.assert_status_ok();
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn attribution_is_money_so_a_masked_reader_is_refused_and_an_unmasked_one_is_answered() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let service = sign_as(&kid, "attribution-svc", &[("svc", &["true"])]);
    let reader = sign_as(&kid, "attribution-reader", &[]);

    request::<App, _, _>(|request, _ctx| async move {
        let status = |token: String| {
            let request = &request;
            async move {
                request
                    .get("/api/attribution")
                    .add_header("authorization", format!("Bearer {token}"))
                    .await
                    .status_code()
            }
        };
        assert_eq!(status(reader).await, 403);
        assert_eq!(status(service).await, 200);
        request
            .get("/api/attribution")
            .await
            .assert_status(axum::http::StatusCode::UNAUTHORIZED);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_reader_may_see_exchange_rates_but_only_a_writer_may_change_them() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let service = sign_as(&kid, "fx-svc", &[("svc", &["true"])]);
    let reader = sign_as(&kid, "fx-reader", &[]);

    request::<App, _, _>(|request, _ctx| async move {
        let body = json!({ "from": "USD", "to": "GBP", "rate": "0.8",
                           "effective_on": "2026-01-01", "source": "test table" });
        let put = |token: String| {
            let request = &request;
            let body = body.clone();
            async move {
                request
                    .put("/api/fx-rates")
                    .add_header("authorization", format!("Bearer {token}"))
                    .json(&body)
                    .await
            }
        };
        assert_eq!(put(reader.clone()).await.status_code(), 403);
        let made = put(service.clone()).await;
        assert_eq!(made.status_code(), 200);
        let pid = made.json::<Value>()["pid"].as_str().unwrap().to_string();
        let listed = request
            .get("/api/fx-rates")
            .add_header("authorization", format!("Bearer {reader}"))
            .await;
        assert_eq!(listed.status_code(), 200);
        assert_eq!(listed.json::<Vec<Value>>().len(), 1);
        let removed = request
            .delete(&format!("/api/fx-rates/{pid}"))
            .add_header("authorization", format!("Bearer {reader}"))
            .await;
        assert_eq!(removed.status_code(), 403);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_accounts_clv_is_money_so_a_masked_reader_sees_null_and_an_unmasked_one_the_figures() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let service = sign_as(&kid, "clv-svc", &[("svc", &["true"])]);
    let reader = sign_as(&kid, "clv-reader", &[]);

    request::<App, _, _>(|request, _ctx| async move {
        let made: Value = request
            .post("/api/accounts")
            .add_header("authorization", format!("Bearer {service}"))
            .json(
                &json!({ "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                           "display_name": "Masked Money Ltd" }),
            )
            .await
            .json();
        let url = format!("/api/accounts/{}/clv", made["pid"].as_str().unwrap());
        let read = |token: String| {
            let request = &request;
            let url = url.clone();
            async move {
                request
                    .get(&url)
                    .add_header("authorization", format!("Bearer {token}"))
                    .await
            }
        };
        let masked = read(reader).await;
        masked.assert_status_ok();
        let masked: Value = masked.json();
        assert!(masked["clv_minor"].is_null(), "{masked}");
        assert!(masked["converted_minor"].is_null(), "{masked}");
        assert!(masked["won_deals"].is_number(), "counts stay: {masked}");
        let open: Value = read(service).await.json();
        assert!(open["clv_minor"].is_object(), "{open}");
        request
            .get(&url)
            .await
            .assert_status(axum::http::StatusCode::UNAUTHORIZED);
    })
    .await;
}

/// Money must not leave through any read a masked caller may make. The service seeds records
/// that carry a distinctive amount; a masked reader then asks **every** `GET` path in the
/// OpenAPI document (`{pid}` filled with a record of the right kind), and the amount must appear
/// in none of the answers. A new endpoint that returns money without masking fails here.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn no_read_a_masked_caller_may_make_returns_the_seeded_amount() {
    const MARKER: i64 = 7_654_321;
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let service = sign_as(&kid, "sweep-svc", &[("svc", &["true"])]);
    let reader = sign_as(&kid, "sweep-reader", &[]);

    request::<App, _, _>(|mut request, ctx| async move {
        request.add_header("authorization", format!("Bearer {service}"));
        // Seed, as the service, records that carry the amount.
        let (pipeline, stages) = super::seed_pipeline!(&request).await;
        let contact = super::seed_contact!(&request, "Sweep Buyer").await;
        let account: Value = request
            .post("/api/accounts")
            .json(&json!({ "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                           "display_name": "Sweep Org" }))
            .await
            .json();
        let account = account["pid"].as_str().unwrap().to_string();
        let segment: Value = request
            .post("/api/segments")
            .json(&json!({ "name": "Everyone", "filter": {} }))
            .await
            .json();
        let campaign: Value = request
            .post("/api/campaigns")
            .json(&json!({ "name": "Sweep Push", "cost_minor": MARKER, "currency": "GBP",
                           "segment_pid": segment["pid"] }))
            .await
            .json();
        let campaign = campaign["pid"].as_str().unwrap().to_string();
        let mut deal = String::new();
        for (name, to_won) in [("Open", false), ("Won", true)] {
            let made: Value = request
                .post("/api/deals")
                .json(&json!({ "name": name, "pipeline_pid": pipeline, "amount_minor": MARKER,
                               "currency": "GBP", "account_pid": account,
                               "primary_contact_pid": contact, "source_campaign_pid": campaign }))
                .await
                .json();
            if to_won {
                request
                    .post(&format!("/api/deals/{}/stage", made["pid"].as_str().unwrap()))
                    .json(&json!({ "stage_pid": stages[2] }))
                    .await
                    .assert_status_ok();
            } else {
                deal = made["pid"].as_str().unwrap().to_string();
            }
        }
        // What a worker is paid: a quota and a plan, also carrying the amount.
        let (from, to) = this_year();
        let plan: Value = request
            .put("/api/commission-plans")
            .json(&json!({ "name": "Sweep plan", "tiers": [{ "from_percent": 0, "rate_bps": 500 }] }))
            .await
            .json();
        request
            .put("/api/quotas")
            .json(&json!({ "owner_ref": "person:00000000-0000-0000-0000-0000000000aa",
                           "period_from": from, "period_to": to,
                           "currency": "GBP", "amount_minor": MARKER, "plan_pid": plan["pid"] }))
            .await
            .assert_status_ok();
        let lead: Value = request
            .post("/api/leads")
            .json(&json!({ "contact_pid": contact, "source": "sweep" }))
            .await
            .json();
        let report: Value = request
            .post("/api/reports")
            .json(&json!({ "name": "Sweep sums", "spec": { "kind": "deal", "group_by": "state",
                           "measure": "sum_amount" } }))
            .await
            .json();
        let for_segment = |first: &str| -> Option<String> {
            Some(match first {
                "accounts" | "account-imports" => account.clone(),
                "contacts" | "contact-imports" => contact.clone(),
                "deals" => deal.clone(),
                "campaigns" => campaign.clone(),
                "leads" | "lead-imports" => lead["pid"].as_str()?.to_string(),
                "reports" => report["pid"].as_str()?.to_string(),
                "segments" => segment["pid"].as_str()?.to_string(),
                _ => return None,
            })
        };
        let document: Value = request.get("/api-docs/openapi.json").await.json();
        let mut paths = Vec::new();
        for (path, item) in document["paths"].as_object().unwrap() {
            if item.get("get").is_none()
                || ["/confirm", "/preferences", "/unsubscribe", "/metrics", "/api/audits"]
                    .iter()
                    .any(|skip| path.starts_with(skip))
                || path.ends_with("/content")
            {
                continue;
            }
            let filled = if path.contains("{pid}") {
                let first = path.trim_start_matches("/api/").split('/').next().unwrap_or("");
                match for_segment(first) {
                    Some(pid) => path.replace("{pid}", &pid),
                    None => continue,
                }
            } else {
                path.clone()
            };
            paths.push(filled);
        }

        let marker = MARKER.to_string();
        let mut seen_by_service = 0;
        // CRM-T349: a read writes nothing. Note what every table holds (its row count and the newest
        // transaction that wrote a row), ask every `GET` as the service, then look again: a new or
        // changed row carries a newer `xmin`, and a deleted row changes the count.
        let pool = contact_relationship_management::db::pool(&ctx);
        let before_reads = table_state(pool).await;
        let audit_from: (String,) =
            sqlx::query_as("SELECT coalesce(max(created_at), '-infinity')::text FROM audit_logs")
                .fetch_one(pool)
                .await
                .unwrap();
        for path in &paths {
            let body = request.get(path).await.text();
            if body.contains(&marker) {
                seen_by_service += 1;
            }
        }
        let after_reads = table_state(pool).await;
        // Reading personal data is audited by design (spec/audit.md), so `audit_logs` may grow, and
        // only with a read, an export or a run. Any other table changing is a write by a read.
        let written: Vec<_> = after_reads
            .iter()
            .filter(|(table, now)| {
                table.as_str() != "audit_logs" && before_reads.get(*table) != Some(now)
            })
            .collect();
        assert!(
            written.is_empty(),
            "a GET changed (table: row count, newest writing transaction): {written:?}"
        );
        let audited: Vec<(String,)> = sqlx::query_as(
            "SELECT DISTINCT action FROM audit_logs WHERE created_at > $1::timestamptz",
        )
        .bind(&audit_from.0)
        .fetch_all(pool)
        .await
        .unwrap();
        let odd: Vec<_> = audited
            .iter()
            .map(|(action,)| action.as_str())
            .filter(|a| !["_read", "_exported", "_run"].iter().any(|end| a.ends_with(end)))
            .collect();
        assert!(odd.is_empty(), "a GET audited an action that is not a read: {odd:?}");
        assert!(
            seen_by_service >= 6,
            "the sweep is vacuous: only {seen_by_service} of {} answers show the amount to the service",
            paths.len()
        );

        request.clear_headers();
        let mut leaks = Vec::new();
        for path in &paths {
            let answer = request
                .get(path)
                .add_header("authorization", format!("Bearer {reader}"))
                .await;
            assert!(
                answer.status_code().as_u16() < 500,
                "{path}: {}",
                answer.status_code()
            );
            if answer.text().contains(&marker) {
                leaks.push(path.clone());
            }
        }
        assert!(leaks.is_empty(), "masked reader sees the amount on: {leaks:#?}");
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn quotas_and_commission_plans_are_for_admin_and_service_callers_only() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let service = sign_as(&kid, "quota-svc", &[("svc", &["true"])]);
    let reader = sign_as(&kid, "quota-reader", &[]);
    let writer = sign_as(&kid, "quota-writer", &[("access", &["write"])]);

    request::<App, _, _>(|request, _ctx| async move {
        let call = |method: &'static str, path: &'static str, token: String| {
            let request = &request;
            async move {
                let body = json!({ "owner_ref": "person:00000000-0000-0000-0000-000000000009",
                                   "period_from": "2026-01-01", "period_to": "2026-03-31",
                                   "currency": "GBP", "amount_minor": 1 });
                let plan = json!({ "name": "P", "tiers": [{ "from_percent": 0, "rate_bps": 1 }] });
                let builder = match method {
                    "GET" => request.get(path),
                    "PUT" if path == "/api/quotas" => request.put(path).json(&body),
                    _ => request.put(path).json(&plan),
                };
                builder
                    .add_header("authorization", format!("Bearer {token}"))
                    .await
                    .status_code()
            }
        };
        for (method, path) in [
            ("GET", "/api/quotas"),
            ("GET", "/api/quotas/attainment"),
            ("GET", "/api/commission-plans"),
            ("PUT", "/api/quotas"),
            ("PUT", "/api/commission-plans"),
        ] {
            // A reader cannot read what people are paid, and a writer cannot set it.
            assert_eq!(
                call(method, path, reader.clone()).await,
                403,
                "reader {method} {path}"
            );
            assert_eq!(
                call(method, path, writer.clone()).await,
                403,
                "writer {method} {path}"
            );
            assert_eq!(
                call(method, path, service.clone()).await,
                200,
                "service {method} {path}"
            );
        }
        // How a deal is split is what people are paid too (CRM-R65): the service gets past the
        // policy to a 404 for a deal that does not exist, the others are refused first.
        let clawbacks = "/api/quotas/clawbacks/00000000-0000-0000-0000-000000000001";
        for (token, want, who) in [
            (&reader, 403, "reader"),
            (&writer, 403, "writer"),
            (&service, 404, "service"),
        ] {
            assert_eq!(
                call("GET", clawbacks, token.clone()).await,
                want,
                "{who} clawbacks"
            );
        }
        let splits = "/api/quotas/splits/00000000-0000-0000-0000-000000000001";
        assert_eq!(
            call("GET", splits, reader.clone()).await,
            403,
            "reader splits"
        );
        assert_eq!(
            call("GET", splits, writer.clone()).await,
            403,
            "writer splits"
        );
        assert_eq!(
            call("GET", splits, service.clone()).await,
            404,
            "service splits"
        );
        // The bridges send data out and read people in (CRM-R72, CRM-R73): never for a reader or a
        // writer, and for a service only as far as the stub, which sends nothing.
        for method in ["GET"] {
            for path in ["/api/bridges/wpm/teams-import"] {
                assert_eq!(
                    call(method, path, reader.clone()).await,
                    403,
                    "reader {path}"
                );
                assert_eq!(
                    call(method, path, writer.clone()).await,
                    403,
                    "writer {path}"
                );
            }
        }
        // So is a team's roll-up (CRM-R67).
        for path in [
            "/api/quotas/teams",
            "/api/quotas/team-attainment",
            "/api/quotas/territories",
            "/api/quotas/territory-attainment",
        ] {
            assert_eq!(
                call("GET", path, reader.clone()).await,
                403,
                "reader {path}"
            );
            assert_eq!(
                call("GET", path, writer.clone()).await,
                403,
                "writer {path}"
            );
            assert_eq!(
                call("GET", path, service.clone()).await,
                200,
                "service {path}"
            );
        }
        request
            .get("/api/quotas")
            .await
            .assert_status(axum::http::StatusCode::UNAUTHORIZED);
    })
    .await;
}

/// A customer's reply by mail reopens a pending ticket with enforcement on (CRM-T321): the inbound
/// mail service has no signed-in user, so the move is the service's own and no person's
/// record-level decision applies, as it does not for the SLA sweeps.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test --test enforcement -- --ignored`"]
async fn an_inbound_reply_reopens_its_ticket_with_enforcement_on() {
    use contact_relationship_management::{clients, webhook};
    const SECRET: &str = "inbound-secret-0123456789abcdef-enforced";
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
        s.webhook_secret = Some(SECRET.to_string());
    });
    let writer = sign_as(&kid, "inbound-writer", &[("access", &["write"])]);
    let service = sign_as(&kid, "inbound-svc", &[("svc", &["true"])]);
    request::<App, _, _>(|request, _ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        let person = format!("person:{}", uuid::Uuid::new_v4());
        clients::prime_email(&person, "grace@example.test");
        let contact = request
            .post("/api/contacts")
            .add_header("authorization", bearer(&writer))
            .json(&json!({ "person_ref": person, "display_name": "Grace" }))
            .await
            .json::<Value>();
        let ticket = request
            .post("/api/tickets")
            .add_header("authorization", bearer(&writer))
            .json(&json!({ "title": "Printer", "contact_pid": contact["pid"] }))
            .await
            .json::<Value>();
        let pid = ticket["pid"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/tickets/{pid}/status"))
            .add_header("authorization", bearer(&writer))
            .json(&json!({ "to": "pending" }))
            .await
            .assert_status_ok();
        let reference = format!("T-{}", &pid.replace('-', "")[..8]);
        let body = json!({ "from": "grace@example.test",
                           "subject": format!("Re: Printer [{reference}]"), "text": "ignored" })
        .to_string();
        let timestamp = jiff::Timestamp::now().as_second().to_string();
        let signature = webhook::sign(SECRET, &timestamp, body.as_bytes());
        let answered = request
            .post("/webhooks/inbound-email")
            .add_header("x-crm-timestamp", timestamp)
            .add_header("x-crm-signature", signature)
            .add_header("content-type", "application/json")
            .bytes(body.into())
            .await;
        answered.assert_status_ok();
        assert_eq!(answered.json::<Value>()["result"], "resumed");
        let detail = request
            .get(&format!("/api/tickets/{pid}"))
            .add_header("authorization", bearer(&service))
            .await
            .json::<Value>();
        assert_eq!(detail["ticket"]["status"], "open");
    })
    .await;
}

/// An SLA sweep moves tickets on its policy alone, with enforcement on (CRM-T321): a ticket its
/// caller could not change by hand (the policy refuses writes to urgent tickets) is still closed
/// when its days have passed, and the sweep is not stopped part-way.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test --test enforcement -- --ignored`"]
async fn a_sweep_closes_a_ticket_its_caller_could_not_change_by_hand() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        // An operator may do anything, but not write to an urgent ticket by hand.
        s.abac_policy = Some(
            json!({ "rules": [
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "svc": ["true"] } },
                { "effect": "deny", "actions": ["write"], "when": { "resource.priority": ["urgent"] } },
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "access": ["operator"] } }
            ] })
            .to_string(),
        );
    });
    let writer = sign_as(&kid, "sweep-operator", &[("access", &["operator"])]);
    let service = sign_as(&kid, "sweep-svc", &[("svc", &["true"])]);
    request::<App, _, _>(|request, ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        request
            .post("/api/sla-policies")
            .add_header("authorization", bearer(&service))
            .json(&json!({ "priority": "urgent", "first_response_minutes": 60,
                           "resolution_minutes": 240, "auto_close_days": 1 }))
            .await
            .assert_status_ok();
        let made = request
            .post("/api/tickets")
            .add_header("authorization", bearer(&service))
            .json(&json!({ "title": "Swept", "priority": "urgent" }))
            .await
            .json::<Value>();
        let pid = made["pid"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/tickets/{pid}/status"))
            .add_header("authorization", bearer(&service))
            .json(&json!({ "to": "resolved" }))
            .await
            .assert_status_ok();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "UPDATE tickets SET resolved_at = now() - interval '2 days' WHERE pid = '{pid}'"
        )))
        .execute(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();
        // By hand the writer may not close it.
        assert_eq!(
            request
                .post(&format!("/api/tickets/{pid}/status"))
                .add_header("authorization", bearer(&writer))
                .json(&json!({ "to": "closed" }))
                .await
                .status_code(),
            403
        );
        let swept = request
            .post("/api/sla/sweep")
            .add_header("authorization", bearer(&writer))
            .await;
        swept.assert_status_ok();
        let detail = request
            .get(&format!("/api/tickets/{pid}"))
            .add_header("authorization", bearer(&service))
            .await
            .json::<Value>();
        assert_eq!(detail["ticket"]["status"], "closed", "{detail}");
    })
    .await;
}

/// A count of tickets leaves out the tickets the caller may not read (CRM-T321; the owner's
/// decision, 2026-11-26): the SLA dashboard, the SLA register's workload and the executive pack
/// count one fewer for a reader the policy keeps from an urgent ticket than for the service.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test --test enforcement -- --ignored`"]
async fn ticket_counts_leave_out_what_the_caller_may_not_read() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(
            json!({ "rules": [
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "svc": ["true"] } },
                { "effect": "deny", "actions": ["read"], "when": { "resource.priority": ["urgent"] } },
                { "effect": "allow", "actions": ["read"], "when": {} }
            ] })
            .to_string(),
        );
    });
    let reader = sign_as(&kid, "count-reader", &[]);
    let service = sign_as(&kid, "count-svc", &[("svc", &["true"])]);
    request::<App, _, _>(|request, _ctx| async move {
        let bearer = |token: &str| format!("Bearer {token}");
        let get = |path: &'static str, token: String| {
            let request = &request;
            async move {
                request
                    .get(path)
                    .add_header("authorization", format!("Bearer {token}"))
                    .await
                    .json::<Value>()
            }
        };
        let urgent_open = |dashboard: &Value| -> i64 {
            dashboard["by_priority"]
                .as_array()
                .map(|rows| {
                    rows.iter()
                        .filter(|r| r["priority"] == "urgent")
                        .map(|r| r["open"].as_i64().unwrap())
                        .sum()
                })
                .unwrap_or(0)
        };
        let workload_open = |register: &Value| -> i64 {
            register["workload"]
                .as_array()
                .unwrap()
                .iter()
                .map(|w| w["open"].as_i64().unwrap())
                .sum()
        };
        request
            .post("/api/tickets")
            .add_header("authorization", bearer(&service))
            .json(&json!({ "title": "Hidden", "priority": "urgent" }))
            .await
            .assert_status_ok();
        let as_service = get("/api/dashboards/sla", service.clone()).await;
        let as_reader = get("/api/dashboards/sla", reader.clone()).await;
        assert!(urgent_open(&as_service) >= 1, "{as_service}");
        assert_eq!(urgent_open(&as_reader), 0, "{as_reader}");
        let register_service = get("/api/insights/sla", service.clone()).await;
        let register_reader = get("/api/insights/sla", reader.clone()).await;
        assert_eq!(
            workload_open(&register_reader),
            workload_open(&register_service) - urgent_open(&as_service),
            "{register_reader}"
        );
        // A reader's pages of tickets are full, though urgent tickets are hidden from it among
        // them (CRM-T326): following the links shows each of its tickets once and no urgent one.
        for n in 0..3 {
            for priority in ["urgent", "normal"] {
                request
                    .post("/api/tickets")
                    .add_header("authorization", bearer(&service))
                    .json(
                        &json!({ "title": format!("Paged {priority} {n}"), "priority": priority }),
                    )
                    .await
                    .assert_status_ok();
            }
        }
        let mut path = "/api/tickets?limit=2".to_string();
        let mut pages: Vec<Vec<String>> = Vec::new();
        loop {
            let answer = request
                .get(&path)
                .add_header("authorization", bearer(&reader))
                .await;
            let titles: Vec<String> = answer
                .json::<Value>()
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["title"].as_str().unwrap().to_string())
                .collect();
            pages.push(titles);
            let Some(link) = answer.headers().get("link") else {
                break;
            };
            path = link.to_str().unwrap()[1..]
                .split('>')
                .next()
                .unwrap()
                .to_string();
        }
        let (last, full) = pages.split_last().unwrap();
        assert!(full.iter().all(|p| p.len() == 2), "a short page: {pages:?}");
        assert!(last.len() <= 2);
        let mut seen: Vec<&String> = pages
            .iter()
            .flatten()
            .filter(|t| t.starts_with("Paged"))
            .collect();
        seen.sort();
        assert_eq!(
            seen,
            ["Paged normal 0", "Paged normal 1", "Paged normal 2"],
            "{pages:?}"
        );
        // One urgent and one normal ticket are resolved: the reader's count has the normal one only.
        for priority in ["urgent", "normal"] {
            let made = request
                .post("/api/tickets")
                .add_header("authorization", bearer(&service))
                .json(&json!({ "title": format!("Resolved {priority}"), "priority": priority }))
                .await
                .json::<Value>();
            request
                .post(&format!(
                    "/api/tickets/{}/status",
                    made["pid"].as_str().unwrap()
                ))
                .add_header("authorization", bearer(&service))
                .json(&json!({ "to": "resolved" }))
                .await
                .assert_status_ok();
        }
        let pack_service = get("/api/insights/executive", service.clone()).await;
        let pack_reader = get("/api/insights/executive", reader.clone()).await;
        let resolved = |pack: &Value| pack["tickets_resolved"].as_u64().unwrap();
        assert!(resolved(&pack_reader) >= 1, "{pack_reader}");
        assert!(
            resolved(&pack_reader) < resolved(&pack_service),
            "a hidden ticket's resolution is counted: {pack_reader} {pack_service}"
        );
        assert!(
            pack_reader["tickets_opened"].as_u64().unwrap()
                < pack_service["tickets_opened"].as_u64().unwrap(),
            "{pack_reader} {pack_service}"
        );

        // Member-account open-ticket count and KB deflection ticket count also leave out
        // hidden urgent tickets (CRM-T321).
        let account_pid = request
            .post("/api/accounts")
            .add_header("authorization", bearer(&service))
            .json(&json!({
                "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                "display_name": "Member Count Account"
            }))
            .await
            .json::<Value>()["pid"]
            .as_str()
            .unwrap()
            .to_string();
        let contact_pid = request
            .post("/api/contacts")
            .add_header("authorization", bearer(&service))
            .json(&json!({
                "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                "display_name": "Member Count Contact",
                "account_pid": account_pid
            }))
            .await
            .json::<Value>()["pid"]
            .as_str()
            .unwrap()
            .to_string();
        for priority in ["urgent", "normal"] {
            request
                .post("/api/tickets")
                .add_header("authorization", bearer(&service))
                .json(&json!({
                    "title": format!("Account {priority}"),
                    "priority": priority,
                    "contact_pid": contact_pid
                }))
                .await
                .assert_status_ok();
        }
        let open_for = |view: &Value| -> i64 {
            view["accounts"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["pid"] == account_pid)
                .expect("seeded member account")["open_tickets"]
                .as_i64()
                .unwrap()
        };
        let members_service = get("/api/insights/members", service.clone()).await;
        let members_reader = get("/api/insights/members", reader.clone()).await;
        assert_eq!(open_for(&members_service), 2, "{members_service}");
        assert_eq!(open_for(&members_reader), 1, "{members_reader}");

        let kb_service = get("/api/insights/kb-deflection", service.clone()).await;
        let kb_reader = get("/api/insights/kb-deflection", reader.clone()).await;
        assert!(
            kb_reader["tickets_opened"].as_i64().unwrap()
                < kb_service["tickets_opened"].as_i64().unwrap(),
            "{kb_reader} {kb_service}"
        );
    })
    .await;
}

/// A report of tickets or deals leaves out those the caller may not read (CRM-T443; the owner's
/// decisions of 2026-11-26 on ticket counts and 2026-12-19 on totals of deals), a saved report that
/// someone else shared included. One that no one owns is still counted.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test --test enforcement -- --ignored`"]
async fn reports_leave_out_deals_and_tickets_the_caller_may_not_read() {
    let (keys, kid) = keys_and_kid();
    let hidden = uuid::Uuid::new_v4().to_string();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.min_cell_size = 0;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(
            json!({ "rules": [
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "svc": ["true"] } },
                { "effect": "deny", "actions": ["read"], "when": { "resource.priority": ["urgent"] } },
                { "effect": "deny", "actions": ["read"], "when": { "resource.owner": [hidden] } },
                { "effect": "allow", "actions": ["read"], "when": {} }
            ] })
            .to_string(),
        );
    });
    let reader = sign_as(&kid, "report-reader", &[]);
    let service = sign_as(&kid, "report-svc", &[("svc", &["true"])]);
    request::<App, _, _>(|request, _ctx| async move {
        let post = |path: &'static str, token: &str, body: Value| {
            let (request, token) = (&request, token.to_string());
            async move {
                let answer = request
                    .post(path)
                    .add_header("authorization", format!("Bearer {token}"))
                    .json(&body)
                    .await;
                assert_eq!(answer.status_code(), 200, "{path}: {}", answer.text());
                answer.json::<Value>()
            }
        };
        let rows = |answer: &Value| -> Vec<(String, i64)> {
            let mut rows: Vec<(String, i64)> = answer["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| {
                    (
                        r["group"].as_str().unwrap().to_string(),
                        r["value"].as_i64().unwrap(),
                    )
                })
                .collect();
            rows.sort();
            rows
        };
        let owner = format!("person:{hidden}");
        let other = format!("person:{}", uuid::Uuid::new_v4());

        for (priority, assignee) in [
            ("urgent", None),
            ("normal", None),
            ("normal", Some(&other)),
            ("low", Some(&owner)),
        ] {
            post(
                "/api/tickets",
                &service,
                json!({ "title": "Counted", "priority": priority, "assignee_ref": assignee }),
            )
            .await;
        }
        let by_priority = json!({ "kind": "ticket", "group_by": "priority" });
        let all = post("/api/reports/run", &service, by_priority.clone()).await;
        assert_eq!(
            rows(&all),
            [
                ("low".into(), 1),
                ("normal".into(), 2),
                ("urgent".into(), 1)
            ]
        );
        let some = post("/api/reports/run", &reader, by_priority.clone()).await;
        assert_eq!(rows(&some), [("normal".into(), 2)], "{some}");
        // Asking for the hidden ones by name shows nothing either.
        let mut urgent = by_priority.clone();
        urgent["filter"] = json!({ "priority": ["urgent"] });
        let none = post("/api/reports/run", &reader, urgent).await;
        assert_eq!(rows(&none), [], "{none}");
        assert_eq!(none["suppressed"], 0, "{none}");
        // A shared report is the read of whoever runs it.
        let saved = post(
            "/api/reports",
            &service,
            json!({ "name": "By priority", "spec": by_priority, "shared": true }),
        )
        .await;
        let shared: Value = request
            .get(&format!(
                "/api/reports/{}/run",
                saved["pid"].as_str().unwrap()
            ))
            .add_header("authorization", format!("Bearer {reader}"))
            .await
            .json();
        assert_eq!(rows(&shared), [("normal".into(), 2)], "{shared}");

        let pipeline = post(
            "/api/pipelines",
            &service,
            json!({ "name": "Reports", "stages": [
                { "name": "Open", "probability_percent": 50 },
                { "name": "Won", "probability_percent": 100, "is_won": true } ] }),
        )
        .await;
        for (amount, owner) in [(1_000, Some(&owner)), (200, Some(&other)), (30, None)] {
            post(
                "/api/deals",
                &service,
                json!({ "name": "Summed", "pipeline_pid": pipeline["pid"], "amount_minor": amount,
                        "currency": "GBP", "owner_ref": owner }),
            )
            .await;
        }
        let sum = json!({ "kind": "deal", "group_by": "state", "measure": "sum_amount" });
        let all = post("/api/reports/run", &service, sum.clone()).await;
        assert_eq!(rows(&all), [("open".into(), 1_230)]);
        let some = post("/api/reports/run", &reader, sum).await;
        assert_eq!(rows(&some), [("open".into(), 230)], "{some}");
        let by_owner = json!({ "kind": "deal", "group_by": "owner" });
        let some = post("/api/reports/run", &reader, by_owner).await;
        let mut expected = vec![("(none)".to_string(), 1), (other.clone(), 1)];
        expected.sort();
        assert_eq!(rows(&some), expected, "{some}");
    })
    .await;
}

/// Counts of leads and contacts leave out those the caller may not read (CRM-T444; the owner's
/// decision, 2026-12-24): reports, the executive pack, the campaign funnel, and the consent events
/// and withdrawals of the data-protection views.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test --test enforcement -- --ignored`"]
#[allow(clippy::too_many_lines)] // one planted estate, then one walk over every count
async fn lead_and_contact_counts_leave_out_what_the_caller_may_not_read() {
    let (keys, kid) = keys_and_kid();
    let hidden = uuid::Uuid::new_v4().to_string();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.min_cell_size = 0;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(
            json!({ "rules": [
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "svc": ["true"] } },
                { "effect": "deny", "actions": ["read"], "when": { "resource.owner": [hidden] } },
                { "effect": "allow", "actions": ["read"], "when": {} }
            ] })
            .to_string(),
        );
    });
    let reader = sign_as(&kid, "people-reader", &[]);
    let service = sign_as(&kid, "people-svc", &[("svc", &["true"])]);
    request::<App, _, _>(|request, ctx| async move {
        let send = |method: &'static str, path: String, token: &str, body: Value| {
            let (request, token) = (&request, token.to_string());
            async move {
                let builder = if method == "GET" {
                    request.get(&path)
                } else {
                    request.post(&path).json(&body)
                };
                let answer = builder
                    .add_header("authorization", format!("Bearer {token}"))
                    .await;
                assert_eq!(answer.status_code(), 200, "{path}: {}", answer.text());
                answer.json::<Value>()
            }
        };
        let make = |path: &str, body: Value| send("POST", path.to_string(), &service, body);
        let owner = format!("person:{hidden}");
        let account = make(
            "/api/accounts",
            json!({ "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                    "display_name": "Counted" }),
        )
        .await["pid"]
            .as_str()
            .unwrap()
            .to_string();
        let campaign = make(
            "/api/campaigns",
            json!({ "name": "Counted", "currency": "GBP", "cost_minor": 1, "subject": "Hi",
                    "body": "Hi" }),
        )
        .await["pid"]
            .as_str()
            .unwrap()
            .to_string();
        // One of each kind the caller may not read, and one of each they may.
        for (owned, source) in [(true, "hidden form"), (false, "open form")] {
            let contact = make(
                "/api/contacts",
                json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                        "display_name": "Counted", "account_pid": account,
                        "owner_ref": owned.then_some(&owner) }),
            )
            .await;
            let contact = contact["pid"].as_str().unwrap();
            make(
                &format!("/api/contacts/{contact}/consent"),
                json!({ "action": "withdrawn", "source": source }),
            )
            .await;
            let lead = make(
                "/api/leads",
                json!({ "display_name": "Counted", "source": "web", "campaign_pid": campaign,
                        "email": format!("{owned}@example.org") }),
            )
            .await;
            let lead = lead["pid"]
                .as_str()
                .or_else(|| lead["lead"]["pid"].as_str())
                .unwrap();
            sqlx::query("UPDATE leads SET owner_ref = $2 WHERE pid = $1::uuid")
                .bind(lead)
                .bind(owned.then_some(&owner))
                .execute(contact_relationship_management::db::pool(&ctx))
                .await
                .unwrap();
        }
        for (token, sees, who) in [(&service, 2, "service"), (&reader, 1, "reader")] {
            let get = |path: String| send("GET", path, token, Value::Null);
            let pack = get("/api/insights/executive".into()).await;
            assert_eq!(pack["new_leads"], sees, "{who} {pack}");
            assert_eq!(pack["consent_withdrawals"], sees, "{who} {pack}");
            let funnel = get(format!("/api/campaigns/{campaign}/funnel")).await;
            assert_eq!(funnel["leads"], sees, "{who} {funnel}");
            let dpo = get("/api/insights/dpo".into()).await;
            assert_eq!(dpo["withdrawals_in_window"], sees, "{who} {dpo}");
            let sources = &dpo["consent_events_by_source"];
            assert_eq!(sources["open form"], 1, "{who} {dpo}");
            assert_eq!(sources["hidden form"].is_null(), sees == 1, "{who} {dpo}");
            let by_account = get("/api/insights/consent-by-account".into()).await;
            assert_eq!(
                by_account["accounts"][0]["withdrawals_in_window"], sees,
                "{who}: withdrawals by account"
            );
            for (kind, group_by) in [("contact", "status"), ("lead", "source")] {
                let report = send(
                    "POST",
                    "/api/reports/run".into(),
                    token,
                    json!({ "kind": kind, "group_by": group_by }),
                )
                .await;
                assert_eq!(report["rows"][0]["value"], sees, "{who} {report}");
            }
        }
    })
    .await;
}

/// Quota standings that credit a deal the caller may not read are refused, not shown short
/// (CRM-T445; the owner's decision, 2026-12-24): a commission without it would be wrong.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test --test enforcement -- --ignored`"]
async fn quota_standings_that_credit_an_unreadable_deal_are_refused() {
    let (keys, kid) = keys_and_kid();
    let hidden = uuid::Uuid::new_v4().to_string();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(
            json!({ "rules": [
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "svc": ["true"] } },
                { "effect": "deny", "actions": ["read"], "when": { "resource.owner": [hidden] } },
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "boss": ["true"] } }
            ] })
            .to_string(),
        );
    });
    let boss = sign_as(&kid, "standing-boss", &[("boss", &["true"])]);
    let service = sign_as(&kid, "standing-svc", &[("svc", &["true"])]);
    request::<App, _, _>(|request, _ctx| async move {
        let send = |method: &'static str, path: String, body: Value| {
            let (request, token) = (&request, service.clone());
            async move {
                let method = axum::http::Method::from_bytes(method.as_bytes()).unwrap();
                let answer = request
                    .method(method, &path)
                    .add_header("authorization", format!("Bearer {token}"))
                    .json(&body)
                    .await;
                assert_eq!(answer.status_code(), 200, "{path}: {}", answer.text());
                answer.json::<Value>()
            }
        };
        let get = |path: String, token: &str| {
            let (request, token) = (&request, token.to_string());
            async move {
                let answer = request
                    .get(&path)
                    .add_header("authorization", format!("Bearer {token}"))
                    .await;
                (answer.status_code().as_u16(), answer.json::<Value>())
            }
        };
        let secret = format!("person:{hidden}");
        let open = format!("person:{}", uuid::Uuid::new_v4());
        let pipeline = send(
            "POST",
            "/api/pipelines".into(),
            json!({ "name": "Standings", "stages": [
                { "name": "Open", "probability_percent": 50 },
                { "name": "Won", "probability_percent": 100, "is_won": true } ] }),
        )
        .await;
        let (from, to) = this_year();
        for owner in [&secret, &open] {
            send(
                "PUT",
                "/api/quotas".into(),
                json!({ "owner_ref": owner, "period_from": from,
                        "period_to": to, "currency": "GBP", "amount_minor": 1_000 }),
            )
            .await;
        }
        send(
            "PUT",
            "/api/quotas/teams".into(),
            json!({ "name": "Everyone", "members": [secret, open] }),
        )
        .await;
        let win = |owner: String| {
            let (send, pipeline) = (&send, &pipeline);
            async move {
                let deal = send(
                    "POST",
                    "/api/deals".into(),
                    json!({ "name": "Credited", "pipeline_pid": pipeline["pid"],
                            "amount_minor": 500, "currency": "GBP", "owner_ref": owner }),
                )
                .await;
                send(
                    "POST",
                    format!("/api/deals/{}/stage", deal["pid"].as_str().unwrap()),
                    json!({ "stage_pid": pipeline["stage_pids"][1] }),
                )
                .await;
            }
        };
        // Nothing won by the hidden worker yet: there is no deal to hide.
        win(open.clone()).await;
        let (status, seen) = get("/api/quotas/attainment".into(), &boss).await;
        assert_eq!(status, 200, "{seen}");
        assert_eq!(seen["rows"].as_array().unwrap().len(), 2, "{seen}");
        win(secret.clone()).await;
        for path in ["/api/quotas/attainment", "/api/quotas/team-attainment"] {
            let (status, refused) = get(path.into(), &boss).await;
            assert_eq!(status, 403, "{path} {refused}");
            assert_eq!(refused["error"], "hidden_deals", "{path} {refused}");
            assert!(!refused.to_string().contains("500"), "{path} {refused}");
            assert_eq!(get(path.into(), &service).await.0, 200, "{path}");
        }
        // A worker whose deals the caller may all read is still shown.
        let (status, one) = get(format!("/api/quotas/attainment?owner_ref={open}"), &boss).await;
        assert_eq!(status, 200, "{one}");
        assert_eq!(one["rows"][0]["revenue_minor"], 500, "{one}");
    })
    .await;
}

/// CRM-T359: a sign-in token as long as one signed with ML-DSA-65 would be (a 3,309-byte
/// signature is 4,412 characters in base64url) passes every layer of the service. The signature
/// here is Ed25519 and the length comes from a long claim.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test --test enforcement -- --ignored`"]
async fn a_token_of_post_quantum_size_is_accepted() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let long = "x".repeat(4_412);
    let token = sign_as(&kid, "svc-user", &[("svc", &["true"]), ("pad", &[&long])]);
    assert!(token.len() > 6_000, "{} characters", token.len());

    request::<App, _, _>(|request, _ctx| async move {
        let bearer = format!("Bearer {token}");
        for path in ["/api/contacts", "/api/insights/executive"] {
            let answer = request
                .get(path)
                .add_header("authorization", bearer.clone())
                .await;
            assert_eq!(answer.status_code(), 200, "{path}");
        }
        let created = request
            .post("/api/contacts")
            .add_header("authorization", bearer)
            .add_header("idempotency-key", "post-quantum-size")
            .json(&json!({
                "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                "display_name": "Long Token",
            }))
            .await;
        assert_eq!(created.status_code(), 200, "{}", created.text());
    })
    .await;
}

/// For every table in `public`: its row count and the newest `xmin` among its rows (the newest
/// transaction that wrote one). A write by a read shows as a change in either (CRM-T349).
async fn table_state(pool: &sqlx::PgPool) -> std::collections::BTreeMap<String, (i64, i64)> {
    let tables: Vec<(String,)> =
        sqlx::query_as("SELECT tablename::text FROM pg_tables WHERE schemaname = 'public'")
            .fetch_all(pool)
            .await
            .unwrap();
    let mut state = std::collections::BTreeMap::new();
    for (table,) in tables {
        let row: (i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT count(*), coalesce(max(xmin::text::bigint), 0) FROM \"{table}\""
        )))
        .fetch_one(pool)
        .await
        .unwrap();
        state.insert(table, row);
    }
    state
}

/// CRM-T392: a masked reader sees `null` for both `amount_minor` and `amount_minor_text` on
/// bundled deals inside `GET /api/contacts/{pid}` and `GET /api/accounts/{pid}`.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn contact_and_account_details_mask_exact_deal_amounts() {
    const LARGE_MINOR: i64 = 9_007_199_254_740_993;
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let writer = sign_as(&kid, "crm-writer", &[("access", &["write"])]);
    let reader = sign_as(&kid, "crm-reader", &[]);

    request::<App, _, _>(|request, _ctx| async move {
        let pipe: Value = request
            .post("/api/pipelines")
            .add_header("authorization", format!("Bearer {writer}"))
            .json(&json!({
                "name": "Masked Pipeline",
                "stages": [
                    { "name": "Qualification", "probability_percent": 10 },
                    { "name": "Won", "probability_percent": 100, "is_won": true },
                ]
            }))
            .await
            .json();
        let pipeline = pipe["pid"].as_str().unwrap().to_string();
        let contact: Value = request
            .post("/api/contacts")
            .add_header("authorization", format!("Bearer {writer}"))
            .json(&json!({
                "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                "display_name": "Masked Buyer"
            }))
            .await
            .json();
        let contact_pid = contact["pid"].as_str().unwrap().to_string();
        let account: Value = request
            .post("/api/accounts")
            .add_header("authorization", format!("Bearer {writer}"))
            .json(&json!({
                "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                "display_name": "Masked Org"
            }))
            .await
            .json();
        let account_pid = account["pid"].as_str().unwrap().to_string();
        request
            .post("/api/deals")
            .add_header("authorization", format!("Bearer {writer}"))
            .json(&json!({
                "name": "Large Masked Deal",
                "pipeline_pid": pipeline,
                "amount_minor": LARGE_MINOR,
                "currency": "USD",
                "account_pid": account_pid,
                "primary_contact_pid": contact_pid
            }))
            .await
            .assert_status_ok();

        for path in [
            format!("/api/contacts/{contact_pid}"),
            format!("/api/accounts/{account_pid}"),
        ] {
            let body: Value = request
                .get(&path)
                .add_header("authorization", format!("Bearer {reader}"))
                .await
                .json();
            let deal = &body["deals"].as_array().unwrap()[0];
            assert!(deal["amount_minor"].is_null(), "{path}: {deal}");
            assert!(deal["amount_minor_text"].is_null(), "{path}: {deal}");
        }
    })
    .await;
}

/// CRM-T331: a contact past the first page, or the oldest lead, is named only to a caller who may
/// read it.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_preview_names_no_denied_record_from_a_later_page() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(
            json!({ "rules": [
                { "effect": "deny", "actions": ["read"], "when": { "resource.status": ["inactive"] } },
                { "effect": "deny", "actions": ["read"], "when": { "resource.source": ["referral"] } },
                { "effect": "allow", "actions": ["read", "write"], "when": {} }
            ] })
            .to_string(),
        );
    });
    let writer = sign_as(&kid, "writer-user", &[("access", &["write"])]);
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        // Leads are compared newest first, so the two looked for are the oldest.
        for sql in [
            "INSERT INTO leads (pid, source, display_name, status) VALUES \
             (gen_random_uuid(), 'referral', 'Hidden Leadbetter', 'new'), \
             (gen_random_uuid(), 'import', 'Shown Ploughwright', 'new')",
            "INSERT INTO leads (pid, source, display_name, status) \
             SELECT gen_random_uuid(), 'import', 'Filler' || n, 'new' FROM generate_series(1, 5000) n",
            "INSERT INTO contacts (pid, person_ref, display_name, status, preferred_channel, marketing_consent) \
             SELECT gen_random_uuid(), 'person:' || gen_random_uuid(), 'Filler' || n, 'active', 'email', 'unknown' \
             FROM generate_series(1, 5000) n",
            "INSERT INTO contacts (pid, person_ref, display_name, status, preferred_channel, marketing_consent) VALUES \
             (gen_random_uuid(), 'person:' || gen_random_uuid(), 'Denied Vaughan', 'inactive', 'email', 'unknown'), \
             (gen_random_uuid(), 'person:' || gen_random_uuid(), 'Allowed Johnson', 'active', 'email', 'unknown')",
        ] {
            sqlx::query(sql).execute(pool).await.unwrap();
        }
        let csv = "Full Name\nHidden Leadbetter\nShown Ploughwright\nDenied Vaughan\nAllowed Johnson\n";
        let answer = request
            .post("/api/lead-imports/preview")
            .add_header("authorization", format!("Bearer {writer}"))
            .json(&json!({ "csv": csv, "mapping": { "display_name": "Full Name" } }))
            .await;
        answer.assert_status_ok();
        let answer: Value = answer.json();
        let found: Vec<Vec<&str>> = answer["report"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                let likely = row["likely_duplicates"].as_array().unwrap();
                likely.iter().map(|d| d["name"].as_str().unwrap()).collect()
            })
            .collect();
        assert_eq!(
            found,
            [vec![], vec!["Shown Ploughwright"], vec![], vec!["Allowed Johnson"]],
            "{answer}"
        );
    })
    .await;
}

/// CRM-T331: as `lead_imports::a_full_size_preview_is_timed`, but signed in under the test policy,
/// so every contact in the pool passes the access check: half are `inactive`, which the policy
/// hides from readers. It checks what the preview answers and prints the times, for `BENCHMARKS.md`.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_full_size_preview_under_a_policy_is_timed() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(test_policy());
    });
    let writer = sign_as(&kid, "writer-user", &[("access", &["write"])]);
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let given = "ARRAY['Ada','Alan','Grace','Mary','Dorothy','Katherine','Edsger','Barbara','Donald','Frances',\
            'John','Margaret','Niklaus','Radia','Tim','Vint','Whitfield','Hedy','Annie','Evelyn','Joan','Karen',\
            'Lynn','Martha','Ruth','Sophie','Susan','Wendy','Yvonne','Zoe']";
        let family = "ARRAY['Lovelace','Turing','Hopper','Jackson','Vaughan','Johnson','Dijkstra','Liskov','Knuth',\
            'Allen','Backus','Hamilton','Wilkes','Perlman','Lee','Cerf','Diffie','Lamarr','Easley','Boyd','Clarke',\
            'Jones','Conway','Rogers','Teitelbaum','Wilson','Kare','Hall','Rosen','Stone']";
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO contacts (pid, person_ref, display_name, status, preferred_channel, marketing_consent) \
             SELECT gen_random_uuid(), 'person:' || gen_random_uuid(), \
             ({given})[1 + n % 30] || ' ' || ({family})[1 + (n / 30) % 30], \
             CASE WHEN n % 2 = 0 THEN 'inactive' ELSE 'active' END, 'email', 'unknown' \
             FROM generate_series(1, 5001) n"
        )))
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO leads (pid, source, display_name, status) \
             SELECT gen_random_uuid(), 'import', ({given})[1 + (n * 7) % 30] || ' ' || ({family})[1 + n % 30], 'new' \
             FROM generate_series(1, 2001) n"
        )))
        .execute(pool)
        .await
        .unwrap();
        let givens = ["Ada", "Grace", "Mary", "Radia", "Joan", "Hedy", "Alan", "Tim", "Vint", "Zoe"];
        let families = ["Hopper", "Turing", "Lee", "Knuth", "Wilkes", "Kare", "Stone", "Hall", "Boyd", "Cerf"];
        let rows: String = (0..500)
            .map(|i| format!("{} {}\n", givens[i % 10], families[(i / 10) % 10]))
            .collect();
        let csv = format!("Full Name\n{rows}");
        let mut times = Vec::new();
        for _ in 0..5 {
            let started = std::time::Instant::now();
            let answer = request
                .post("/api/lead-imports/preview")
                .add_header("authorization", format!("Bearer {writer}"))
                .json(&json!({ "csv": csv, "mapping": { "display_name": "Full Name" } }))
                .await;
            times.push(started.elapsed().as_millis());
            answer.assert_status_ok();
            let answer: Value = answer.json();
            assert_eq!(answer["rows"], 500);
            assert_eq!(answer["duplicates_partial"], true, "some word is shared by more than 200");
        }
        times.sort_unstable();
        println!("preview of 500 rows under the policy: ms {times:?} (median {})", times[2]);
    })
    .await;
}

/// CRM-T321: the activity dashboard and the executive pack count the activities the caller's own
/// feed lists: those on a contact, deal, lead or ticket the policy keeps from them are left out.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test --test enforcement -- --ignored`"]
async fn activity_counts_leave_out_records_the_caller_may_not_read() {
    let (keys, kid) = keys_and_kid();
    let hidden = uuid::Uuid::new_v4().to_string();
    let rule_owner = hidden.clone();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(
            json!({ "rules": [
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "svc": ["true"] } },
                { "effect": "deny", "actions": ["read"], "when": { "resource.owner": [rule_owner] } },
                { "effect": "allow", "actions": ["read"], "when": {} }
            ] })
            .to_string(),
        );
    });
    let reader = sign_as(&kid, "activity-reader", &[]);
    let service = sign_as(&kid, "activity-svc", &[("svc", &["true"])]);
    request::<App, _, _>(|request, ctx| async move {
        let post = |path: &'static str, body: Value| {
            let (request, token) = (&request, service.clone());
            async move {
                let answer = request
                    .post(path)
                    .add_header("authorization", format!("Bearer {token}"))
                    .json(&body)
                    .await;
                assert_eq!(answer.status_code(), 200, "{path}: {}", answer.text());
                answer.json::<Value>()
            }
        };
        let get = |path: &'static str, token: &str| {
            let (request, token) = (&request, token.to_string());
            async move {
                request
                    .get(path)
                    .add_header("authorization", format!("Bearer {token}"))
                    .await
                    .json::<Value>()
            }
        };
        let pipeline = post(
            "/api/pipelines",
            json!({ "name": "Counted", "stages": [{ "name": "Open", "probability_percent": 50 },
                { "name": "Won", "probability_percent": 100, "is_won": true }] }),
        )
        .await;
        let hidden_owner = format!("person:{hidden}");
        // One of each kind the caller may not read, and one of each they may.
        for owner in [Some(hidden_owner.as_str()), None] {
            let contact = post(
                "/api/contacts",
                json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                        "display_name": "Counted", "owner_ref": owner }),
            )
            .await;
            let deal = post(
                "/api/deals",
                json!({ "name": "Counted", "pipeline_pid": pipeline["pid"], "amount_minor": 1,
                        "currency": "GBP", "owner_ref": owner }),
            )
            .await;
            let ticket = post(
                "/api/tickets",
                json!({ "title": "Counted", "priority": "normal", "assignee_ref": owner }),
            )
            .await;
            let lead = post(
                "/api/leads",
                json!({ "display_name": "Counted", "source": "web" }),
            )
            .await;
            let lead_pid = lead["pid"]
                .as_str()
                .or_else(|| lead["lead"]["pid"].as_str())
                .unwrap()
                .to_string();
            sqlx::query("UPDATE leads SET owner_ref = $2 WHERE pid = $1::uuid")
                .bind(&lead_pid)
                .bind(owner)
                .execute(contact_relationship_management::db::pool(&ctx))
                .await
                .unwrap();
            for (kind, pid) in [
                ("contact", &contact["pid"]),
                ("deal", &deal["pid"]),
                ("ticket", &ticket["pid"]),
                ("lead", &json!(lead_pid)),
            ] {
                post(
                    "/api/activities",
                    json!({ "subject_kind": kind, "subject_pid": pid, "kind": "note",
                            "summary": "Counted" }),
                )
                .await;
            }
        }
        // An account has no record-level attribute: its activity counts for both.
        let account = post(
            "/api/accounts",
            json!({ "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                    "display_name": "Counted" }),
        )
        .await;
        post(
            "/api/activities",
            json!({ "subject_kind": "account", "subject_pid": account["pid"], "kind": "call",
                    "summary": "Counted" }),
        )
        .await;

        for (who, token) in [("service", &service), ("reader", &reader)] {
            let listed = get("/api/activities", token)
                .await
                .as_array()
                .unwrap()
                .len();
            let dashboard = get("/api/dashboards/activity", token).await;
            let pack = get("/api/insights/executive", token).await;
            assert_eq!(dashboard["total"], listed, "{who}: {dashboard}");
            assert_eq!(pack["activities_logged"], listed, "{who}: {pack}");
            assert_eq!(dashboard["by_kind"]["call"], 1, "{who}: {dashboard}");
            assert_eq!(
                dashboard["by_kind"]["note"],
                if who == "service" { 8 } else { 4 },
                "{who}: {dashboard}"
            );
        }
    })
    .await;
}

/// CRM-T426: enrolling a contact in a nurture sequence needs write access to that contact, checked
/// before its consent, so a refusal does not say what the contact consented to.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn enrolling_a_contact_needs_write_access_to_it() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(
            json!({ "rules": [
                { "effect": "deny", "actions": ["write"], "when": { "resource.status": ["inactive"] } },
                { "effect": "allow", "actions": ["read", "write"], "when": {} }
            ] })
            .to_string(),
        );
    });
    let writer = sign_as(&kid, "writer-user", &[("access", &["write"])]);
    request::<App, _, _>(|request, ctx| async move {
        let bearer = format!("Bearer {writer}");
        let sequence: Value = request
            .post("/api/nurture-sequences")
            .add_header("authorization", bearer.clone())
            .json(&json!({ "name": "Drip", "steps": [{ "delay_hours": 0, "template_ref": "t" }] }))
            .await
            .json();
        let path = format!(
            "/api/nurture-sequences/{}/enrollments",
            sequence["pid"].as_str().unwrap()
        );
        for (status, consent, expected) in [
            ("inactive", "granted", 403),
            ("inactive", "never", 403),
            ("active", "granted", 200),
        ] {
            let pid = uuid::Uuid::new_v4();
            sqlx::query(
                "INSERT INTO contacts (pid, person_ref, display_name, status, preferred_channel, \
                 marketing_consent) VALUES ($1, 'person:' || gen_random_uuid(), 'C', $2, 'email', $3)",
            )
            .bind(pid)
            .bind(status)
            .bind(consent)
            .execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
            let answer = request
                .post(&path)
                .add_header("authorization", bearer.clone())
                .json(&json!({ "contact_pid": pid }))
                .await;
            assert_eq!(answer.status_code(), expected, "{status} {consent}: {}", answer.text());
        }
    })
    .await;
}

/// CRM-T446: stored forecasts open only for someone who may read every deal.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn stored_forecasts_are_refused_to_a_caller_who_may_not_read_every_deal() {
    let (keys, kid) = keys_and_kid();
    let hidden = uuid::Uuid::new_v4().to_string();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(
            json!({ "rules": [
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "svc": ["true"] } },
                { "effect": "deny", "actions": ["read"], "when": { "resource.owner": [hidden] } },
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "boss": ["true"] } }
            ] })
            .to_string(),
        );
    });
    let boss = sign_as(&kid, "forecast-boss", &[("boss", &["true"])]);
    let service = sign_as(&kid, "forecast-svc", &[("svc", &["true"])]);
    request::<App, _, _>(|request, _ctx| async move {
        let send = |method: &'static str, path: &'static str, token: &str, body: Value| {
            let (request, token) = (&request, token.to_string());
            async move {
                let method = axum::http::Method::from_bytes(method.as_bytes()).unwrap();
                let answer = request
                    .method(method, path)
                    .add_header("authorization", format!("Bearer {token}"))
                    .json(&body)
                    .await;
                (answer.status_code().as_u16(), answer.json::<Value>())
            }
        };
        let (snapshot, trends) = ("/api/forecast/snapshot", "/api/insights/forecast-trends");
        let (_, pipeline) = send(
            "POST",
            "/api/pipelines",
            &service,
            json!({ "name": "Forecasts", "stages": [
                { "name": "Open", "probability_percent": 50 },
                { "name": "Won", "probability_percent": 100, "is_won": true } ] }),
        )
        .await;
        let deal = |owner: String| {
            json!({ "name": "Counted", "pipeline_pid": pipeline["pid"], "amount_minor": 500,
                    "currency": "GBP", "owner_ref": owner })
        };
        let open = format!("person:{}", uuid::Uuid::new_v4());
        assert_eq!(
            send("POST", "/api/deals", &service, deal(open)).await.0,
            200
        );
        assert_eq!(send("POST", snapshot, &boss, json!({})).await.0, 200);
        assert_eq!(send("GET", trends, &boss, json!({})).await.0, 200);

        let secret = format!("person:{hidden}");
        assert_eq!(
            send("POST", "/api/deals", &service, deal(secret)).await.0,
            200
        );
        for (method, path) in [("POST", snapshot), ("GET", trends)] {
            let (status, body) = send(method, path, &boss, json!({})).await;
            assert_eq!(status, 403, "{method} {path}");
            assert_eq!(body["error"], "hidden_deals", "{method} {path}");
        }
        // The refused call stored nothing, and who may read every deal still sees the series.
        let (status, series) = send("GET", trends, &service, json!({})).await;
        assert_eq!(status, 200);
        assert_eq!(series["series"].as_array().unwrap().len(), 1);
    })
    .await;
}

/// CRM-T403: an account is read and written by its owner and tier, wherever it is shown.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn accounts_are_decided_by_owner_and_tier_wherever_they_are_shown() {
    let (keys, kid) = keys_and_kid();
    let hidden = uuid::Uuid::new_v4().to_string();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.min_cell_size = 0;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(
            json!({ "rules": [
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "svc": ["true"] } },
                { "effect": "deny", "actions": ["read", "write"],
                  "when": { "resource.owner": [hidden] } },
                { "effect": "deny", "actions": ["read"], "when": { "resource.tier": ["partner"] } },
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "boss": ["true"] } }
            ] })
            .to_string(),
        );
    });
    let boss = sign_as(&kid, "account-boss", &[("boss", &["true"])]);
    let service = sign_as(&kid, "account-svc", &[("svc", &["true"])]);
    request::<App, _, _>(|request, _ctx| async move {
        let send = |method: &'static str, path: String, token: &str, body: Value| {
            let (request, token) = (&request, token.to_string());
            async move {
                let method = axum::http::Method::from_bytes(method.as_bytes()).unwrap();
                let call = request
                    .method(method.clone(), &path)
                    .add_header("authorization", format!("Bearer {token}"));
                let answer = if body.is_null() {
                    call.await
                } else {
                    call.json(&body).await
                };
                (answer.status_code().as_u16(), answer.text())
            }
        };
        let open = format!("person:{}", uuid::Uuid::new_v4());
        let secret = format!("person:{hidden}");
        let mut pids = Vec::new();
        let (status, said) = send(
            "POST",
            "/api/custom-fields".into(),
            &service,
            json!({ "entity": "account", "key": "size", "label": "Size", "kind": "text",
                    "sensitivity": "business", "choices": [] }),
        )
        .await;
        assert_eq!(status, 200, "{said}");
        let mut partnerships = Vec::new();
        let mut links = Vec::new();
        for (name, owner, tier) in [
            ("Visible Wexford", &open, "customer"),
            ("Hidden Wexford Owner", &secret, "customer"),
            ("Hidden Wexford Tier", &open, "partner"),
        ] {
            let (status, made) = send(
                "POST",
                "/api/accounts".into(),
                &service,
                json!({ "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                        "display_name": name, "owner_ref": owner, "tier": tier }),
            )
            .await;
            assert_eq!(status, 200, "{made}");
            let made: Value = serde_json::from_str(&made).unwrap();
            let pid = made["pid"].as_str().unwrap().to_string();
            for (method, path, body) in [
                (
                    "PUT",
                    format!("/api/accounts/{pid}/stakeholder"),
                    json!({ "role": rules::engagement::STAKEHOLDER_ROLES[0] }),
                ),
                (
                    "PUT",
                    format!("/api/accounts/{pid}/membership"),
                    json!({ "joined_on": "2020-01-01", "status": "lapsed" }),
                ),
                (
                    "POST",
                    "/api/activities".into(),
                    json!({ "subject_kind": "account", "subject_pid": pid, "kind": "note",
                            "summary": format!("About {name}") }),
                ),
            ] {
                let (status, said) = send(method, path.clone(), &service, body).await;
                assert_eq!(status, 200, "{path}: {said}");
            }
            let (status, made) = send(
                "POST",
                format!("/api/accounts/{pid}/partnerships"),
                &service,
                json!({ "kind": rules::engagement::PARTNERSHIP_KINDS[0], "summary": name }),
            )
            .await;
            assert_eq!(status, 200, "{made}");
            let made: Value = serde_json::from_str(&made).unwrap();
            partnerships.push(made["pid"].as_str().unwrap().to_string());
            let (status, made) = send(
                "POST",
                format!("/api/accounts/{pid}/external-links"),
                &service,
                json!({ "system": "salesforce", "label": "First",
                        "url": "https://example.my.salesforce.com/000" }),
            )
            .await;
            assert_eq!(status, 200, "{made}");
            let made: Value = serde_json::from_str(&made).unwrap();
            links.push(made["pid"].as_str().unwrap().to_string());
            pids.push(pid);
        }

        // Each account's own reads.
        for (at, expected) in [(0, 200), (1, 403), (2, 403)] {
            for tail in [
                "",
                "/clv",
                "/partnerships",
                "/external-links",
                "/custom-fields",
                "/tags",
                "/attachments",
            ] {
                let path = format!("/api/accounts/{}{tail}", pids[at]);
                let (status, said) = send("GET", path.clone(), &boss, Value::Null).await;
                assert_eq!(status, expected, "{path}: {said}");
            }
        }

        // Every list and view: the visible account, and no other.
        let preview = json!({ "csv": "Company\nVisible Wexford\nHidden Wexford Owner\n",
                              "mapping": { "display_name": "Company" } });
        let report = json!({ "kind": "account", "group_by": "tier", "measure": "count" });
        for (method, path, body) in [
            ("GET", "/api/accounts", Value::Null),
            ("GET", "/api/insights/stakeholders", Value::Null),
            ("GET", "/api/insights/partnerships", Value::Null),
            ("GET", "/api/insights/memberships", Value::Null),
            ("GET", "/api/insights/members", Value::Null),
            ("GET", "/api/insights/consent-by-account", Value::Null),
            ("GET", "/api/search?q=wexford", Value::Null),
            ("GET", "/api/activities", Value::Null),
        ] {
            let (status, all) = send(method, path.into(), &service, body.clone()).await;
            assert_eq!(status, 200, "{path}: {all}");
            assert!(
                all.contains("Hidden Wexford"),
                "{path} seeds nothing: {all}"
            );
            let (status, said) = send(method, path.into(), &boss, body).await;
            assert_eq!(status, 200, "{path}: {said}");
            assert!(said.contains("Visible Wexford"), "{path}: {said}");
            assert!(!said.contains("Hidden Wexford"), "{path}: {said}");
        }
        for (token, likely) in [(&service, 2), (&boss, 1)] {
            let (status, said) = send(
                "POST",
                "/api/account-imports/preview".into(),
                token,
                preview.clone(),
            )
            .await;
            assert_eq!(status, 200, "{said}");
            let said: Value = serde_json::from_str(&said).unwrap();
            assert_eq!(said["likely_duplicates"], likely, "{said}");
        }
        for (token, counted) in [(&service, 3), (&boss, 1)] {
            let (status, said) =
                send("POST", "/api/reports/run".into(), token, report.clone()).await;
            assert_eq!(status, 200, "{said}");
            let said: Value = serde_json::from_str(&said).unwrap();
            let total: i64 = said["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["value"].as_i64().unwrap())
                .sum();
            assert_eq!(total, counted, "{said}");
        }
        for (path, member) in [
            ("/api/insights/partnerships", "by_kind"),
            ("/api/dashboards/activity", "by_kind"),
        ] {
            let (_, said) = send("GET", path.into(), &boss, Value::Null).await;
            let said: Value = serde_json::from_str(&said).unwrap();
            let total: i64 = said[member]
                .as_object()
                .unwrap()
                .values()
                .map(|n| n.as_i64().unwrap())
                .sum();
            assert_eq!(total, 1, "{path}: {said}");
        }

        // Writes: refused for the hidden owner; for the hidden tier, allowed without naming it.
        let writes = |at: usize| {
            let pid = &pids[at];
            [
                (
                    "PUT",
                    format!("/api/accounts/{pid}"),
                    json!({ "industry": "farming" }),
                ),
                (
                    "PUT",
                    format!("/api/accounts/{pid}/stakeholder"),
                    json!({ "role": null }),
                ),
                (
                    "PUT",
                    format!("/api/accounts/{pid}/membership"),
                    json!({ "joined_on": "2021-01-01" }),
                ),
                (
                    "POST",
                    format!("/api/accounts/{pid}/partnerships"),
                    json!({ "kind": rules::engagement::PARTNERSHIP_KINDS[0], "summary": "New" }),
                ),
                (
                    "POST",
                    format!("/api/partnerships/{}/stage", partnerships[at]),
                    json!({ "to": "retired" }),
                ),
                (
                    "DELETE",
                    format!("/api/external-links/{}", links[at]),
                    Value::Null,
                ),
                (
                    "PUT",
                    format!("/api/accounts/{pid}/tags"),
                    json!({ "tags": [] }),
                ),
                (
                    "PUT",
                    format!("/api/accounts/{pid}/custom-fields"),
                    json!({ "values": { "size": "ten" } }),
                ),
                (
                    "POST",
                    format!("/api/accounts/{pid}/external-links"),
                    json!({ "system": "salesforce",
                            "url": "https://example.my.salesforce.com/001", "label": "There" }),
                ),
                (
                    "POST",
                    "/api/activities".into(),
                    json!({ "subject_kind": "account", "subject_pid": pid, "kind": "note",
                            "summary": "Note" }),
                ),
            ]
        };
        for (at, refused) in [(1, true), (0, false)] {
            for (method, path, body) in writes(at) {
                let (status, said) = send(method, path.clone(), &boss, body).await;
                assert_eq!(status == 403, refused, "{method} {path}: {status} {said}");
                assert!(refused || status == 200, "{method} {path}: {status} {said}");
            }
        }
        for (method, path, body) in writes(2).into_iter().take(2) {
            let (status, said) = send(method, path.clone(), &boss, body).await;
            assert_eq!(status, 200, "{path}: {said}");
            assert!(!said.contains("Hidden Wexford"), "{path}: {said}");
        }
        // The placeholder a hidden name is shown as is not taken for a name.
        let renamed = json!({ "display_name": contact_relationship_management::auth::MASKED });
        let (status, said) =
            send("PUT", format!("/api/accounts/{}", pids[2]), &boss, renamed).await;
        assert_eq!(status, 422, "{said}");
    })
    .await;
}

/// CRM-T447: how often a tag is used, what a workflow would do, and what the retention sweep would
/// delete leave out the records the caller may not read. The count of a tag also leaves out those
/// whose tags a masked reader is not shown.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test --test enforcement -- --ignored`"]
#[allow(clippy::too_many_lines)] // one planted estate, then one walk over every count
async fn tag_workflow_and_retention_counts_leave_out_what_the_caller_may_not_read() {
    let (keys, kid) = keys_and_kid();
    let hidden = uuid::Uuid::new_v4().to_string();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(
            json!({ "rules": [
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "svc": ["true"] } },
                { "effect": "deny", "actions": ["read"], "when": { "resource.owner": [hidden] } },
                { "effect": "allow", "actions": ["read"], "when": { "clerk": ["true"] },
                  "obligations": ["mask"] },
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": {} }
            ] })
            .to_string(),
        );
    });
    let reader = sign_as(&kid, "count-reader", &[]);
    let clerk = sign_as(&kid, "count-clerk", &[("clerk", &["true"])]);
    let service = sign_as(&kid, "count-svc", &[("svc", &["true"])]);
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let run = |sql: &'static str, ids: Vec<uuid::Uuid>, owner: Option<String>| async move {
            let mut query = sqlx::query(sql).bind(owner);
            for id in ids {
                query = query.bind(id);
            }
            query.execute(pool).await.unwrap();
        };
        let send = |method: &'static str, path: String, token: &str, body: Value| {
            let (request, token) = (&request, token.to_string());
            async move {
                let builder = if method == "GET" {
                    request.get(&path)
                } else {
                    request.post(&path).json(&body)
                };
                let answer = builder
                    .add_header("authorization", format!("Bearer {token}"))
                    .await;
                assert_eq!(answer.status_code(), 200, "{method} {path}");
                answer.json::<Value>()
            }
        };
        let tag = send(
            "POST",
            "/api/tags".into(),
            &service,
            json!({ "name": "vip" }),
        )
        .await;
        let tag: uuid::Uuid = tag["pid"].as_str().unwrap().parse().unwrap();

        // One of each kind the reader may not read, and one of each they may.
        let mut contacts = Vec::new();
        let mut deals = Vec::new();
        for owner in [Some(format!("person:{hidden}")), None] {
            let [contact, account, lead, deal, ticket] = [(); 5].map(|()| uuid::Uuid::new_v4());
            for (sql, pid) in [
                (
                    "INSERT INTO contacts (owner_ref, pid, person_ref, display_name, status, \
                     preferred_channel, marketing_consent) VALUES ($1, $2, 'person:' || $2::text, \
                     'Counted', 'active', 'email', 'unknown')",
                    contact,
                ),
                (
                    "INSERT INTO accounts (owner_ref, pid, organization_ref, display_name, tier) \
                     VALUES ($1, $2, 'organization:' || $2::text, 'Counted', 'customer')",
                    account,
                ),
                (
                    "INSERT INTO leads (owner_ref, pid, source, display_name, status) \
                     VALUES ($1, $2, 'web', 'Counted', 'new')",
                    lead,
                ),
                (
                    "INSERT INTO deals (owner_ref, pid, pipeline_pid, stage_pid, name, \
                     amount_minor, currency) VALUES ($1, $2, $2, $2, 'Counted', 1, 'GBP')",
                    deal,
                ),
                (
                    "INSERT INTO tickets (assignee_ref, pid, title, priority, channel, status, \
                     opened_at) VALUES ($1, $2, 'Counted', 'normal', 'email', 'open', now())",
                    ticket,
                ),
            ] {
                run(sql, vec![pid], owner.clone()).await;
            }
            for (kind, pid) in [
                ("contact", contact),
                ("account", account),
                ("lead", lead),
                ("deal", deal),
                ("ticket", ticket),
            ] {
                run(
                    "INSERT INTO activities (subject_kind, subject_pid, pid, kind, occurred_at, \
                     summary) VALUES ($1, $2, $3, 'note', now(), 'Counted')",
                    vec![pid, uuid::Uuid::new_v4()],
                    Some(kind.to_string()),
                )
                .await;
                if kind != "ticket" {
                    run(
                        "INSERT INTO taggings (subject_kind, tag_pid, subject_pid) \
                         VALUES ($1, $2, $3)",
                        vec![tag, pid],
                        Some(kind.to_string()),
                    )
                    .await;
                }
            }
            for sql in [
                "INSERT INTO memberships (status, pid, account_pid, joined_on) \
                 VALUES (COALESCE($1, 'active'), $2, $3, '2020-01-01')",
                "INSERT INTO partnerships (summary, pid, account_pid, kind) \
                 VALUES (COALESCE($1, 'Counted'), $2, $3, 'reseller')",
            ] {
                run(sql, vec![uuid::Uuid::new_v4(), account], None).await;
            }
            run(
                "INSERT INTO nurture_enrollments (status, pid, sequence_pid, contact_pid) \
                 VALUES ($1, $2, $2, $3)",
                vec![uuid::Uuid::new_v4(), contact],
                Some("completed".to_string()),
            )
            .await;
            let message = format!("<{contact}@example.org>");
            run(
                "INSERT INTO email_deliveries (message_id, pid, campaign_pid, contact_pid, state, \
                 sent_at) VALUES ($1, $2, $2, $3, 'sent', now() - interval '3 years')",
                vec![uuid::Uuid::new_v4(), contact],
                Some(message.clone()),
            )
            .await;
            run(
                "INSERT INTO email_events (message_id, event, received_at) \
                 VALUES ($1, 'delivered', now() - interval '3 years')",
                vec![],
                Some(message),
            )
            .await;
            contacts.push((owner, contact));
            deals.push(deal);
        }

        // A second tag on the same records reuses the same decisions, but has
        // its own count. No result may carry over to the next caller.
        let second = uuid::Uuid::new_v4();
        run("INSERT INTO tags (name,pid) VALUES ($1,$2)", vec![second], Some("staff".into())).await;
        run("INSERT INTO taggings (subject_kind,tag_pid,subject_pid) \
             SELECT subject_kind,$2,subject_pid FROM taggings WHERE tag_pid=$3 AND $1::text IS NULL",
            vec![second,tag], None).await;
        for (token, uses, who) in [
            (&service, 8, "service"),
            (&reader, 4, "reader"),
            (&clerk, 1, "clerk"),
        ] {
            let tags = send("GET", "/api/tags".into(), token, Value::Null).await;
            assert_eq!(tags[0]["uses"], uses, "{who}");
            assert_eq!(tags[1]["uses"], uses, "{who}");
        }

        // Each contact is the primary contact of the other's deal, so the reader may read the
        // contact or the deal of a pair and never both.
        run(
            "UPDATE deals SET primary_contact_pid = CASE pid WHEN $2 THEN $5::uuid \
             ELSE $4::uuid END WHERE pid IN ($2, $3) AND $1::varchar IS NULL",
            vec![deals[0], deals[1], contacts[0].1, contacts[1].1],
            None,
        )
        .await;
        for (trigger, reader_sees) in [
            ("contact_created", 1),
            ("lead_created", 1),
            ("deal_stage_changed", 0),
        ] {
            let workflow = send(
                "POST",
                "/api/workflows".into(),
                &service,
                json!({ "name": trigger, "trigger": trigger, "enabled": false,
                        "actions": [{ "type": "create_task", "summary": "Call" }] }),
            )
            .await;
            let path = format!(
                "/api/workflows/{}/dry-run",
                workflow["pid"].as_str().unwrap()
            );
            for (token, sees, who) in [(&service, 2, "service"), (&reader, reader_sees, "reader")] {
                let result = send("POST", path.clone(), token, json!({})).await;
                assert_eq!(result["examined"], sees, "{who} {trigger}");
                assert_eq!(result["would_fire"], sees, "{who} {trigger}");
                assert_eq!(
                    result["samples"].as_array().unwrap().len(),
                    sees,
                    "{who} {trigger}"
                );
            }
        }

        // Everything so far is past the horizon; then a live contact of each owner that withdrew
        // before it, with a duplicate merged into it.
        for table in [
            "contacts",
            "accounts",
            "leads",
            "deals",
            "tickets",
            "activities",
            "memberships",
            "partnerships",
            "nurture_enrollments",
        ] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE {table} SET deleted_at = now() - interval '3 years'"
            )))
            .execute(pool)
            .await
            .unwrap();
        }
        for (owner, _) in &contacts {
            let live = uuid::Uuid::new_v4();
            run(
                "INSERT INTO contacts (owner_ref, pid, person_ref, display_name, status, \
                 preferred_channel, marketing_consent, consent_changed_at) VALUES ($1, $2, \
                 'person:' || $2::text, 'Counted', 'active', 'email', 'withdrawn', \
                 now() - interval '3 years')",
                vec![live],
                owner.clone(),
            )
            .await;
            run(
                "INSERT INTO contacts (owner_ref, pid, merged_into_pid, person_ref, display_name, \
                 status, preferred_channel, marketing_consent, deleted_at) VALUES ($1, $2, $3, \
                 'person:' || $2::text, 'Counted', 'active', 'email', 'unknown', \
                 now() - interval '3 years')",
                vec![uuid::Uuid::new_v4(), live],
                owner.clone(),
            )
            .await;
        }
        for (token, sees, who) in [(&service, 2, "service"), (&reader, 1, "reader")] {
            let report = send("GET", "/api/retention".into(), token, Value::Null).await;
            assert_eq!(report["merged_contacts_past_horizon"], sees, "{who}");
            assert_eq!(report["withdrawn_consent_past_horizon"], sees, "{who}");
            let rows = &report["soft_deleted_past_horizon"];
            for table in [
                "contacts",
                "accounts",
                "leads",
                "deals",
                "tickets",
                "memberships",
                "partnerships",
                "nurture_enrollments",
            ] {
                assert_eq!(rows[table], sees, "{who} {table}");
            }
            assert_eq!(rows["activities"], sees * 5, "{who}");
            for table in ["email_deliveries", "email_events"] {
                assert_eq!(report["logs_past_horizon"][table], sees, "{who} {table}");
            }
        }
    })
    .await;
}

/// CRM-T326 acceptance test: in a two-team deployment with a synthetic restricted ticket, the
/// assigned team completes its work, the other team's lists, search, activities, reports and
/// counts reveal nothing, reassignment immediately transfers access and removes the former team's
/// access by policy, and both normal and break-glass exceptional access are audited.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test --test main -- --ignored`"]
async fn two_team_restricted_ticket_access_reassignment_and_break_glass_audit() {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.min_cell_size = 0;
        // Team Alpha may read/write tickets with resource.team = alpha (and unassigned non-team
        // records); Team Beta may read/write tickets with resource.team = beta. Each team is
        // denied the other team's tickets by explicit deny rules on resource.team.
        s.abac_policy = Some(
            json!({ "rules": [
                { "effect": "allow", "actions": ["read", "write", "delete", "destructive"],
                  "when": { "svc": ["true"] } },
                { "effect": "allow", "actions": ["read"],
                  "when": { "env.break_glass": ["true"] } },
                { "effect": "allow", "actions": ["read", "write"],
                  "when": { "team": ["alpha"], "resource.team": ["alpha"] } },
                { "effect": "allow", "actions": ["read", "write"],
                  "when": { "team": ["beta"], "resource.team": ["beta"] } },
                { "effect": "deny", "actions": ["read", "write"],
                  "when": { "resource.team": ["alpha"] } },
                { "effect": "deny", "actions": ["read", "write"],
                  "when": { "resource.team": ["beta"] } },
                { "effect": "allow", "actions": ["read", "write"], "when": {} }
            ] })
            .to_string(),
        );
    });

    let service = sign_as(&kid, "t326-svc", &[("svc", &["true"])]);
    let alpha = sign_as(&kid, "t326-alpha-user", &[("team", &["alpha"])]);
    let beta = sign_as(&kid, "t326-beta-user", &[("team", &["beta"])]);
    let bearer = |token: &str| format!("Bearer {token}");

    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        // Clean tickets so counts start from a known baseline.
        sqlx::raw_sql("DELETE FROM tickets")
            .execute(pool)
            .await
            .unwrap();

        // 1. Service opens a restricted ticket for Team Alpha with a distinct synthetic marker.
        let created: Value = request
            .post("/api/tickets")
            .add_header("authorization", bearer(&service))
            .json(&json!({
                "title": "Clinic-X confidential intake",
                "priority": "high",
                "channel": "web",
                "team": "alpha"
            }))
            .await
            .json();
        let pid = created["pid"].as_str().unwrap().to_string();

        // 2. Team Alpha reads unmasked, logs an activity, and moves status to pending -> open.
        let detail_alpha = request
            .get(&format!("/api/tickets/{pid}"))
            .add_header("authorization", bearer(&alpha))
            .await;
        assert_eq!(detail_alpha.status_code(), 200);
        let detail_json: Value = detail_alpha.json();
        assert_eq!(
            detail_json["ticket"]["title"],
            "Clinic-X confidential intake"
        );
        assert_eq!(detail_json["ticket"]["team"], "alpha");

        request
            .post("/api/activities")
            .add_header("authorization", bearer(&alpha))
            .json(&json!({
                "subject_kind": "ticket",
                "subject_pid": pid,
                "kind": "note",
                "summary": "Alpha intake note"
            }))
            .await
            .assert_status_ok();

        request
            .post(&format!("/api/tickets/{pid}/status"))
            .add_header("authorization", bearer(&alpha))
            .json(&json!({ "to": "pending" }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/tickets/{pid}/status"))
            .add_header("authorization", bearer(&alpha))
            .json(&json!({ "to": "open" }))
            .await
            .assert_status_ok();

        // 3. Team Beta's reads, writes, lists, search, activities, reports and counts reveal nothing.
        assert_eq!(
            request
                .get(&format!("/api/tickets/{pid}"))
                .add_header("authorization", bearer(&beta))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .post(&format!("/api/tickets/{pid}/status"))
                .add_header("authorization", bearer(&beta))
                .json(&json!({ "to": "pending" }))
                .await
                .status_code(),
            403
        );
        let beta_list: Value = request
            .get("/api/tickets")
            .add_header("authorization", bearer(&beta))
            .await
            .json();
        assert!(beta_list.as_array().unwrap().is_empty(), "{beta_list}");

        let beta_search: Value = request
            .get("/api/search?q=Clinic-X")
            .add_header("authorization", bearer(&beta))
            .await
            .json();
        assert!(beta_search.as_array().unwrap().is_empty(), "{beta_search}");

        let beta_activities: Value = request
            .get("/api/activities")
            .add_header("authorization", bearer(&beta))
            .await
            .json();
        assert!(
            !beta_activities.to_string().contains("Alpha intake note"),
            "{beta_activities}"
        );

        let beta_sla: Value = request
            .get("/api/dashboards/sla")
            .add_header("authorization", bearer(&beta))
            .await
            .json();
        assert_eq!(
            beta_sla["by_priority"].as_array().unwrap().len(),
            0,
            "{beta_sla}"
        );

        let beta_exec: Value = request
            .get("/api/insights/executive")
            .add_header("authorization", bearer(&beta))
            .await
            .json();
        assert_eq!(beta_exec["tickets_opened"], 0, "{beta_exec}");

        let beta_outcomes: Value = request
            .get("/api/insights/leadership-outcomes")
            .add_header("authorization", bearer(&beta))
            .await
            .json();
        assert_eq!(beta_outcomes["oldest_open_count"], 0, "{beta_outcomes}");

        let beta_report: Value = request
            .post("/api/reports/run")
            .add_header("authorization", bearer(&beta))
            .json(&json!({ "kind": "ticket", "group_by": "priority", "measure": "count" }))
            .await
            .json();
        assert!(
            beta_report["rows"].as_array().unwrap().is_empty(),
            "{beta_report}"
        );

        // 4. Reassign ticket from Team Alpha to Team Beta with a reason.
        request
            .post(&format!("/api/tickets/{pid}/assign"))
            .add_header("authorization", bearer(&alpha))
            .json(&json!({
                "team": "beta",
                "reason": "Handover to Team Beta specialist queue"
            }))
            .await
            .assert_status_ok();

        // Former team (Alpha) immediately loses access; Beta now reads unmasked.
        assert_eq!(
            request
                .get(&format!("/api/tickets/{pid}"))
                .add_header("authorization", bearer(&alpha))
                .await
                .status_code(),
            403
        );
        let alpha_after_list: Value = request
            .get("/api/tickets")
            .add_header("authorization", bearer(&alpha))
            .await
            .json();
        assert!(
            alpha_after_list.as_array().unwrap().is_empty(),
            "{alpha_after_list}"
        );

        let beta_after_detail = request
            .get(&format!("/api/tickets/{pid}"))
            .add_header("authorization", bearer(&beta))
            .await;
        assert_eq!(beta_after_detail.status_code(), 200);
        let beta_detail_json: Value = beta_after_detail.json();
        assert_eq!(
            beta_detail_json["ticket"]["title"],
            "Clinic-X confidential intake"
        );
        assert_eq!(beta_detail_json["ticket"]["team"], "beta");

        // 5. Exceptional break-glass access by Alpha (with reason) is audited and grants read-only
        //    visibility for incident review, while writes remain refused.
        let grant_resp = request
            .post("/api/break-glass")
            .add_header("authorization", bearer(&alpha))
            .json(&json!({
                "reason": "Urgent safeguarding review after handover to Team Beta"
            }))
            .await;
        assert_eq!(grant_resp.status_code(), 200, "{}", grant_resp.text());

        let bg_read = request
            .get(&format!("/api/tickets/{pid}"))
            .add_header("authorization", bearer(&alpha))
            .await;
        assert_eq!(bg_read.status_code(), 200, "break-glass read succeeds");
        assert_eq!(
            request
                .post(&format!("/api/tickets/{pid}/status"))
                .add_header("authorization", bearer(&alpha))
                .json(&json!({ "to": "resolved" }))
                .await
                .status_code(),
            403,
            "break-glass is read-only"
        );

        // 6. Audit trail records normal reads, the team reassignment snapshot, and break-glass grant.
        let audit_actions: Vec<String> = sqlx::query_scalar(
            "SELECT action FROM audit_logs WHERE entity = 'ticket' AND entity_pid = $1::uuid",
        )
        .bind(&pid)
        .fetch_all(pool)
        .await
        .unwrap();
        assert!(
            audit_actions.iter().any(|a| a == "ticket_read"),
            "{audit_actions:?}"
        );
        assert!(
            audit_actions.iter().any(|a| a == "reassigned"),
            "{audit_actions:?}"
        );

        let reassign_snap: Value = sqlx::query_scalar(
            "SELECT snapshot FROM audit_logs \
             WHERE entity = 'ticket' AND entity_pid = $1::uuid AND action = 'reassigned' \
             ORDER BY id DESC LIMIT 1",
        )
        .bind(&pid)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(reassign_snap["from_team"], "alpha", "{reassign_snap}");
        assert_eq!(reassign_snap["to_team"], "beta", "{reassign_snap}");

        let bg_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM break_glass_grants WHERE subject = 't326-alpha-user'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert!(bg_count >= 1, "break-glass grant recorded");
    })
    .await;
}

/// Directory groups mapped to reference-policy personas (CRM-T277, CRM-R100):
/// a federated token carrying only `groups` claims receives the configured persona
/// attributes on verification, while unmapped groups receive no extra privileges.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test --test main enforcement -- --ignored`"]
async fn directory_group_persona_map_controls_reference_policy_access() {
    let (keys, kid) = keys_and_kid();
    let policy = include_str!("../../config/abac-policy.reference.json").to_string();
    let group_map = contact_relationship_management::settings::parse_group_persona_map(
        r#"{
            "entra-crm-managers": { "manager": ["true"] },
            "entra-crm-support": { "support": ["true"] }
        }"#,
    )
    .expect("valid group map");

    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(policy);
        s.group_persona_map = group_map;
    });

    let service = sign_as(&kid, "t277-svc", &[("svc", &["true"])]);
    let mgr_by_group = sign_as(&kid, "t277-mgr", &[("groups", &["entra-crm-managers"])]);
    let support_by_group = sign_as(&kid, "t277-sup", &[("groups", &["entra-crm-support"])]);
    let unmapped_group = sign_as(&kid, "t277-other", &[("groups", &["entra-unknown"])]);

    request::<App, _, _>(|request, _ctx| async move {
        let bearer = |t: &str| format!("Bearer {t}");

        let created_resp = request
            .post("/api/contacts")
            .add_header("authorization", bearer(&service))
            .json(&json!({
                "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                "display_name": "Group Map Test Contact",
                "preferred_channel": "phone",
                "owner_ref": format!("person:{}", uuid::Uuid::new_v4())
            }))
            .await;
        assert_eq!(created_resp.status_code(), 200, "{}", created_resp.text());
        let created: Value = created_resp.json();
        let pid = created["pid"].as_str().unwrap().to_string();

        // Manager via directory group: reads unmasked preferred_channel.
        let mgr_read: Value = request
            .get(&format!("/api/contacts/{pid}"))
            .add_header("authorization", bearer(&mgr_by_group))
            .await
            .json();
        assert_eq!(
            mgr_read["contact"]["preferred_channel"], "phone",
            "{mgr_read}"
        );

        // Support via directory group: reads masked preferred_channel, can update contact.
        let sup_read: Value = request
            .get(&format!("/api/contacts/{pid}"))
            .add_header("authorization", bearer(&support_by_group))
            .await
            .json();
        assert_ne!(
            sup_read["contact"]["preferred_channel"], "phone",
            "{sup_read}"
        );
        assert_eq!(
            request
                .put(&format!("/api/contacts/{pid}"))
                .add_header("authorization", bearer(&support_by_group))
                .json(&json!({ "job_title": "Updated By Support Group" }))
                .await
                .status_code(),
            200
        );

        // Unmapped group: falls through to masked read-only fallback, refused on writes.
        let other_read = request
            .get(&format!("/api/contacts/{pid}"))
            .add_header("authorization", bearer(&unmapped_group))
            .await;
        assert_eq!(other_read.status_code(), 200);
        let other_json: Value = other_read.json();
        assert_ne!(
            other_json["contact"]["preferred_channel"], "phone",
            "{other_json}"
        );
        assert_eq!(
            request
                .post("/api/contacts")
                .add_header("authorization", bearer(&unmapped_group))
                .json(&json!({
                    "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                    "display_name": "Should Fail"
                }))
                .await
                .status_code(),
            403
        );
    })
    .await;
}
