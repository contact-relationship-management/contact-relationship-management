//! The persona matrix over every documented read (CRM-R101, CRM-T278).
//!
//! One record of each kind is planted with a value nobody else has in each sensitive field. Every
//! `GET` in the API document, four reads sent as `POST` and the tools an agent reads with are then
//! asked as each persona, and no answer may hold a value that persona must not see. The `GET`s come
//! from the document and the tools from their table, so a new one is covered, or fails here until it
//! is. A new read sent as `POST` has to be added by hand.
//!
//! `#[ignore]`d: boots the app (needs PostgreSQL via `config/test.yaml` / `DB_URL`).
#![cfg(feature = "paseto")]

use std::collections::{BTreeMap, BTreeSet};

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use contact_relationship_management::mcp::tools::{Kind, TOOLS};
use serde_json::{Value, json};
use serial_test::serial;

use super::enforcement::{keys_and_kid, sign_as};
use crate::scoped_auth::scoped;

/// A value planted in a sensitive field, as it would appear in an answer.
struct Secret {
    field: &'static str,
    text: &'static str,
    /// Whether `mask` hides it. All but a campaign's cost are hidden from the outsider, whom the
    /// policy denies the records themselves.
    masked: bool,
    denied: bool,
}

const fn secret(field: &'static str, text: &'static str, masked: bool, denied: bool) -> Secret {
    Secret {
        field,
        text,
        masked,
        denied,
    }
}

const SECRETS: &[Secret] = &[
    secret("contact name", "Quillfeather", false, true),
    secret(
        "contact channel",
        "\"preferred_channel\":\"phone\"",
        true,
        true,
    ),
    secret("contact activity", "Wexcombe", true, true),
    secret("contact link", "Ravensmoor", false, true),
    secret("contact custom field", "Thistlewick", false, true),
    secret("contact personal field", "Nettlecombe", true, true),
    secret("contact sensitive field", "Yarrowdale", true, true),
    // An account has no owner here, so the outsider reads it and only `mask` hides these.
    secret("account personal field", "Harrowgrange", true, false),
    secret("account sensitive field", "Pellington", true, false),
    secret("account file", "Brambleworth", true, false),
    secret("open deal name", "Marrowgate", false, true),
    secret("open deal amount", "918273645", true, true),
    secret("open deal weighted amount", "4591368", true, true),
    secret("won deal amount", "736455463", true, true),
    secret("deal clawback", "319475628", true, true),
    secret("deal activity", "Oxenholt", true, true),
    secret("lead name", "Dunmallow", false, true),
    secret("lead address", "fernhollow", true, true),
    secret("lead activity", "Saltersby", true, true),
    secret("ticket title", "Brackenridge", true, true),
    secret("ticket activity", "Hollinsclough", true, true),
    secret("campaign cost", "564738291", true, false),
];

/// Totals of deals: each leaves out those the caller is denied and still adds up the others (owner's
/// decision, 2026-12-19; CRM-T321).
const TOTALS_OF_DEALS: &[(&str, &str)] = &[
    ("/api/accounts/{pid}/clv", "won deal amount"),
    ("/api/attribution", "won deal amount"),
    ("/api/campaigns/{pid}/funnel", "won deal amount"),
    ("/api/dashboards/sales", "open deal amount"),
    ("/api/forecast", "open deal weighted amount"),
    ("/api/insights/executive", "won deal amount"),
    ("mcp get_campaign_funnel", "won deal amount"),
    ("mcp get_forecast", "open deal weighted amount"),
];

/// Reads this test asks but that have nothing to answer with, as it makes no such record: they are
/// **not tested here**. Empty means every documented REST read and MCP read tool answered `200` to
/// the service caller (CRM-T278).
const NOT_EXERCISED: &[&str] = &[];

/// Reads sent as `POST` that answer, but show nothing planted even to the service: the report leaves
/// out a group this small (CRM-R78), and the dry run names records by id only, asked about below.
const SHOWS_NOTHING_PLANTED: &[&str] =
    &["POST /api/reports/run", "POST /api/workflows/{pid}/dry-run"];

/// Writes that no persona with a masked read may make: each answers `403` to every one of them, on a
/// record that exists.
const WRITES_REFUSED: &[&str] = &[
    "POST /api/contacts/{pid}/merge",
    "POST /api/contacts/{pid}/unmerge",
    "POST /api/contacts/{pid}/erase",
    "DELETE /api/contacts/{pid}/email-suppression",
    "DELETE /api/contacts/{pid}/duplicates/defer",
    "DELETE /api/accounts/{pid}/team",
    "PUT /api/quotas",
    "DELETE /api/quotas/{pid}",
    "PUT /api/quotas/splits/{pid}",
    "DELETE /api/quotas/splits/{pid}",
    "PUT /api/quotas/clawbacks/{pid}",
    "DELETE /api/quotas/clawbacks/{pid}",
    "PUT /api/quotas/teams",
    "DELETE /api/quotas/teams/{pid}",
    "PUT /api/quotas/territories",
    "DELETE /api/quotas/territories/{pid}",
];

/// Documented writes on these records that the test does not ask: **not tested here**. Empty means
/// every documented write across all eight core families is asked in the matrix (CRM-T278). A new
/// one fails the test until it is asked or listed.
const WRITES_NOT_ASKED: &[&str] = &[];

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test --test main persona_matrix -- --ignored`"]
#[allow(clippy::too_many_lines)] // one planted estate, then one walk over every documented read
async fn no_read_shows_a_persona_a_field_its_policy_hides() {
    let (keys, kid) = keys_and_kid();
    let hidden = uuid::Uuid::new_v4().to_string();
    // The reference policy, with one persona more: an outsider reads unmasked, but not the
    // records of this one owner.
    let mut policy: Value =
        serde_json::from_str(include_str!("../../config/abac-policy.reference.json")).unwrap();
    let rules = policy["rules"].as_array_mut().unwrap();
    rules.insert(
        0,
        json!({ "effect": "allow", "actions": ["read", "write"], "when": { "outsider": ["true"] } }),
    );
    rules.insert(
        0,
        json!({ "effect": "allow", "actions": ["destructive"], "when": { "operator": ["true"] } }),
    );
    rules.insert(
        0,
        json!({ "effect": "deny", "actions": ["read"],
                "when": { "outsider": ["true"], "resource.owner": [hidden] } }),
    );
    let attach_dir =
        std::env::temp_dir().join(format!("crm-matrix-attach-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&attach_dir).unwrap();
    let attach_path = attach_dir.to_string_lossy().to_string();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(policy.to_string());
        s.attachment_dir = Some(attach_path);
        s.attachment_max_bytes = 1024;
    });
    let service = sign_as(&kid, "matrix-svc", &[("svc", &["true"])]);
    let operator = sign_as(
        &kid,
        "matrix-operator",
        &[("outsider", &["true"]), ("operator", &["true"])],
    );
    let manager = sign_as(&kid, "matrix-manager", &[("manager", &["true"])]);
    let owner_caller = sign_as(&kid, &hidden, &[]);
    let supplier_active = sign_as(
        &kid,
        "matrix-supplier-active",
        &[("supplier_support", &["true"])],
    );
    let personas = [
        (
            "marketing",
            sign_as(&kid, "matrix-marketing", &[("marketing", &["true"])]),
        ),
        (
            "support",
            sign_as(&kid, "matrix-support", &[("support", &["true"])]),
        ),
        (
            "rep, of another's records",
            sign_as(&kid, "matrix-rep", &[("rep", &["true"])]),
        ),
        (
            "signed in, no attributes",
            sign_as(&kid, "matrix-plain", &[]),
        ),
        (
            "supplier support (no grant)",
            sign_as(
                &kid,
                "matrix-supplier-unapproved",
                &[("supplier_support", &["true"])],
            ),
        ),
        ("supplier support (active grant)", supplier_active.clone()),
        (
            "outsider",
            sign_as(&kid, "matrix-outsider", &[("outsider", &["true"])]),
        ),
    ];
    request::<App, _, _>(|request, ctx| async move {
        let prev_unsub = contact_relationship_management::unsubscribe::current();
        contact_relationship_management::unsubscribe::install(Some(
            contact_relationship_management::unsubscribe::Unsubscriber::new(
                &"u".repeat(32),
                "https://crm.example.test",
                false,
            )
            .unwrap(),
        ));
        struct RestoreUnsub(
            Option<std::sync::Arc<contact_relationship_management::unsubscribe::Unsubscriber>>,
        );
        impl Drop for RestoreUnsub {
            fn drop(&mut self) {
                contact_relationship_management::unsubscribe::install(
                    self.0.as_ref().map(|arc| (**arc).clone()),
                );
            }
        }
        let _restore_unsub = RestoreUnsub(prev_unsub);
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
        let pid = |value: &Value| value["pid"].as_str().unwrap().to_string();
        let owner = format!("person:{hidden}");

        let account = pid(&send(
            "POST",
            "/api/accounts".into(),
            json!({ "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                    "display_name": "Matrix Account" }),
        )
        .await);
        let contact = pid(&send(
            "POST",
            "/api/contacts".into(),
            json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                    "display_name": "Matrix Quillfeather", "owner_ref": owner,
                    "account_pid": account, "preferred_channel": "phone" }),
        )
        .await);
        send(
            "POST",
            format!("/api/contacts/{contact}/external-links"),
            json!({ "system": "other", "url": "https://example.org/1", "label": "Ravensmoor" }),
        )
        .await;
        for sensitivity in ["business", "personal", "sensitive"] {
            send(
                "POST",
                "/api/custom-fields".into(),
                json!({ "entity": "contact", "key": sensitivity, "label": sensitivity,
                        "kind": "text", "sensitivity": sensitivity }),
            )
            .await;
        }
        for entity in ["account", "deal", "lead"] {
            send(
                "POST",
                "/api/custom-fields".into(),
                json!({ "entity": entity, "key": "business", "label": "business",
                        "kind": "text", "sensitivity": "business" }),
            )
            .await;
        }
        send(
            "PUT",
            format!("/api/contacts/{contact}/custom-fields"),
            json!({ "values": { "business": "Thistlewick", "personal": "Nettlecombe",
                                "sensitive": "Yarrowdale" } }),
        )
        .await;
        for sensitivity in ["personal", "sensitive"] {
            send(
                "POST",
                "/api/custom-fields".into(),
                json!({ "entity": "account", "key": sensitivity, "label": sensitivity,
                        "kind": "text", "sensitivity": sensitivity }),
            )
            .await;
        }
        send(
            "PUT",
            format!("/api/accounts/{account}/custom-fields"),
            json!({ "values": { "personal": "Harrowgrange", "sensitive": "Pellington" } }),
        )
        .await;
        let account_file = request
            .post(&format!("/api/accounts/{account}/attachments?name=Brambleworth.txt"))
            .add_header("authorization", format!("Bearer {service}"))
            .content_type("application/octet-stream")
            .bytes(axum::body::Bytes::from_static(b"Brambleworth attachment note"))
            .await;
        assert_eq!(account_file.status_code(), 200, "{}", account_file.text());
        let account_file = pid(&account_file.json::<Value>());
        let segment = pid(&send(
            "POST",
            "/api/segments".into(),
            json!({ "name": "Matrix segment", "filter": {} }),
        )
        .await);
        let campaign = pid(&send(
            "POST",
            "/api/campaigns".into(),
            json!({ "name": "Matrix campaign", "currency": "GBP", "cost_minor": 564_738_291,
                    "segment_pid": segment, "subject": "Hi", "body": "Hi" }),
        )
        .await);
        let pipeline = send(
            "POST",
            "/api/pipelines".into(),
            json!({ "name": "Matrix", "stages": [
                { "name": "Open", "probability_percent": 50 },
                { "name": "Won", "probability_percent": 100, "is_won": true } ] }),
        )
        .await;
        let mut deals = Vec::new();
        for (name, amount) in [
            ("Matrix Marrowgate", 918_273_645),
            ("Matrix Marrowgate won", 736_455_463),
        ] {
            deals.push(pid(&send(
                "POST",
                "/api/deals".into(),
                json!({ "name": name, "pipeline_pid": pipeline["pid"], "amount_minor": amount,
                        "currency": "GBP", "owner_ref": owner, "account_pid": account,
                        "primary_contact_pid": contact, "source_campaign_pid": campaign }),
            )
            .await));
        }
        // Two that no one owns, so the outsider reads them: in another currency, so each total
        // shows them apart.
        let mut unowned = Vec::new();
        for (name, amount) in [("Matrix open", 246_813_578), ("Matrix won", 135_792_468)] {
            unowned.push(pid(&send(
                "POST",
                "/api/deals".into(),
                json!({ "name": name, "pipeline_pid": pipeline["pid"], "amount_minor": amount,
                        "currency": "EUR", "account_pid": account,
                        "source_campaign_pid": campaign }),
            )
            .await));
        }
        for won in [&deals[1], &unowned[1]] {
            send(
                "POST",
                format!("/api/deals/{won}/stage"),
                json!({ "stage_pid": pipeline["stage_pids"][1] }),
            )
            .await;
        }
        let lead = send(
            "POST",
            "/api/leads".into(),
            json!({ "display_name": "Matrix Dunmallow", "source": "web",
                    "email": "a@fernhollow.example", "campaign_pid": campaign }),
        )
        .await;
        let lead = lead["pid"]
            .as_str()
            .or_else(|| lead["lead"]["pid"].as_str())
            .unwrap()
            .to_string();
        sqlx::query("UPDATE leads SET owner_ref = $2 WHERE pid = $1::uuid")
            .bind(&lead)
            .bind(&owner)
            .execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        let ticket = pid(&send(
            "POST",
            "/api/tickets".into(),
            json!({ "title": "Matrix Brackenridge", "priority": "normal",
                    "contact_pid": contact, "assignee_ref": owner }),
        )
        .await);
        let mut activities = Vec::new();
        for (kind, subject, summary) in [
            ("contact", &contact, "Wexcombe"),
            ("deal", &deals[0], "Oxenholt"),
            ("lead", &lead, "Saltersby"),
            ("ticket", &ticket, "Hollinsclough"),
        ] {
            let body = json!({ "subject_kind": kind, "subject_pid": subject, "kind": "note",
                               "summary": summary, "sentiment": "negative" });
            activities.push(pid(&send("POST", "/api/activities".into(), body).await));
        }
        let body = json!({ "subject_kind": "contact", "subject_pid": contact, "kind": "task",
                           "summary": "Wexcombe", "due_on": "2030-01-01" });
        let task = pid(&send("POST", "/api/activities".into(), body).await);
        let group = pid(&send(
            "POST",
            "/api/groups".into(),
            json!({ "name": "Matrix group" }),
        )
        .await);
        send(
            "POST",
            format!("/api/groups/{group}/members"),
            json!({ "contact_pid": contact }),
        )
        .await;
        send(
            "PUT",
            format!("/api/quotas/clawbacks/{}", deals[1]),
            json!({ "owner_ref": owner, "amount_minor": 319_475_628 }),
        )
        .await;
        let other = pid(&send(
            "POST",
            "/api/contacts".into(),
            json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                    "display_name": "Matrix Other" }),
        )
        .await);
        let mut imports = BTreeMap::new();
        for (kind, name) in [("lead", "Ada"), ("contact", "Ben"), ("account", "Cy")] {
            let email = if kind == "contact" { (",Email", ",ben@import.test") } else { ("", "") };
            let mut mapping = json!({ "display_name": "Name" });
            if kind == "contact" {
                mapping["email"] = json!("Email");
            }
            let body = json!({ "csv": format!("Name{}\n{name} Imported{}\n", email.0, email.1),
                               "mapping": mapping, "source_note": "Matrix",
                               "obtained_on": "2026-10-01" });
            let done = send("POST", format!("/api/{kind}-imports"), body).await;
            assert_eq!(done["created_count"], 1, "{done}");
            imports.insert(format!("{kind}-imports"), pid(&done));
        }
        let template = pid(&send(
            "POST",
            "/api/email-templates".into(),
            json!({ "name": "Matrix", "subject": "Hello", "body": "Hi.\n\nStop: {{unsubscribe_url}}" }),
        )
        .await);
        let subscription = pid(&send(
            "POST",
            "/api/webhook-subscriptions".into(),
            json!({ "url": "https://matrix.example/hook", "events": ["*"] }),
        )
        .await);
        let workflow = pid(&send(
            "POST",
            "/api/workflows".into(),
            json!({ "name": "Matrix", "trigger": "contact_created", "conditions": {},
                    "actions": [{ "type": "create_task", "summary": "Call", "due_in_days": 2 }] }),
        )
        .await);
        // Made after the workflow, so it has a run; denied to the outsider like the first.
        let late = pid(&send(
            "POST",
            "/api/contacts".into(),
            json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                    "display_name": "Matrix Late", "owner_ref": owner }),
        )
        .await);
        let mut reports = Vec::new();
        for spec in [
            json!({ "kind": "deal", "group_by": "state", "measure": "sum_amount" }),
            json!({ "kind": "contact", "group_by": "status" }),
        ] {
            let name = format!("Matrix report {}", reports.len());
            let body = json!({ "name": name, "spec": spec, "shared": true });
            reports.push(pid(&send("POST", "/api/reports".into(), body).await));
        }
        let article = pid(&send(
            "POST",
            "/api/articles".into(),
            json!({ "title": "Matrix article", "body": "Initial article body", "keywords": "matrix" }),
        )
        .await);
        send(
            "POST",
            format!("/api/articles/{article}/status"),
            json!({ "to": "published" }),
        )
        .await;
        send(
            "PUT",
            format!("/api/articles/{article}"),
            json!({ "title": "Matrix article v2", "body": "Updated article body" }),
        )
        .await;
        let attachment_resp = request
            .post(&format!("/api/contacts/{contact}/attachments?name=note.txt"))
            .add_header("authorization", format!("Bearer {service}"))
            .content_type("application/octet-stream")
            .bytes(axum::body::Bytes::from_static(b"Matrix attachment note"))
            .await;
        assert_eq!(
            attachment_resp.status_code(),
            200,
            "upload attachment: {}",
            attachment_resp.text()
        );
        let attachment = pid(&attachment_resp.json::<Value>());
        // A real record behind each quota delete: a random one would answer 404 to anyone.
        let quota = pid(&send(
            "PUT",
            "/api/quotas".into(),
            json!({ "owner_ref": owner, "period_from": "2030-04-01", "period_to": "2030-06-30",
                    "currency": "GBP", "amount_minor": 1000 }),
        )
        .await);
        let team = pid(&send(
            "PUT",
            "/api/quotas/teams".into(),
            json!({ "name": "Matrix standing team", "members": [owner] }),
        )
        .await);
        let territory = pid(&send(
            "PUT",
            "/api/quotas/territories".into(),
            json!({ "name": "Matrix standing territory", "owner_ref": owner,
                    "accounts": [format!("organization:{}", uuid::Uuid::new_v4())] }),
        )
        .await);
        let day = json!([{ "start": "09:00", "end": "17:00" }]);
        let calendar = pid(&send(
            "POST",
            "/api/business-calendars".into(),
            json!({
                "name": "Matrix calendar",
                "timezone": "UTC",
                "week": { "mon": day, "tue": day, "wed": day, "thu": day, "fri": day, "sat": [], "sun": [] }
            }),
        )
        .await);
        let exercise = pid(&send(
            "POST",
            "/api/engagement-exercises".into(),
            json!({ "title": "Matrix consultation", "purpose": "events", "status": "open" }),
        )
        .await);
        let support_grant = pid(&send(
            "POST",
            "/api/support-grants".into(),
            json!({
                "ticket_ref": "SUP-MATRIX-1",
                "reason": "Synthetic support grant seeded for persona matrix coverage"
            }),
        )
        .await);
        // Request and approve a live support grant for the active supplier support persona
        // (CRM-T278, CRM-R101, CRM-R103).
        let active_grant_resp = request
            .post("/api/support-grants")
            .add_header("authorization", format!("Bearer {supplier_active}"))
            .json(&json!({
                "ticket_ref": "SUP-MATRIX-ACTIVE",
                "reason": "Persona matrix verification of masked supplier support access"
            }))
            .await;
        assert_eq!(
            active_grant_resp.status_code(),
            200,
            "supplier support request: {}",
            active_grant_resp.text()
        );
        let active_grant_pid = pid(&active_grant_resp.json::<Value>());
        let approve_resp = request
            .post(&format!("/api/support-grants/{active_grant_pid}/approve"))
            .add_header("authorization", format!("Bearer {service}"))
            .await;
        assert_eq!(
            approve_resp.status_code(),
            200,
            "approve supplier support grant: {}",
            approve_resp.text()
        );
        send(
            "PUT",
            format!("/api/engagement-exercises/{exercise}/participants"),
            json!({ "contact_pid": contact, "outcome": "invited" }),
        )
        .await;
        let merge_src = pid(&send(
            "POST",
            "/api/contacts".into(),
            json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                    "display_name": "Matrix Merge Source", "owner_ref": owner }),
        )
        .await);
        let merge_dst = pid(&send(
            "POST",
            "/api/contacts".into(),
            json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                    "display_name": "Matrix Merge Survivor" }),
        )
        .await);
        send(
            "POST",
            format!("/api/contacts/{merge_src}/merge"),
            json!({ "into_pid": merge_dst, "reason": "duplicate in matrix" }),
        )
        .await;

        // Every documented read, with each record the path can name.
        let doc: Value = request.get("/api-docs/openapi.json").await.json();
        let mut asked: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (path, item) in doc["paths"].as_object().unwrap() {
            if !path.starts_with("/api/") || item.get("get").is_none() {
                continue;
            }
            let records: Vec<&String> = match path.split('/').nth(2).unwrap() {
                "accounts" => vec![&account],
                "articles" => vec![&article],
                "attachments" => vec![&attachment, &account_file],
                "business-calendars" => vec![&calendar],
                "contacts" => vec![&contact],
                "deals" => deals.iter().collect(),
                "leads" => vec![&lead],
                "tickets" => vec![&ticket],
                "segments" => vec![&segment],
                "groups" => vec![&group],
                "quotas" => vec![&deals[1]],
                "campaigns" => vec![&campaign],
                "reports" => reports.iter().collect(),
                "audits" => vec![&contact, &deals[0], &lead, &ticket, &campaign],
                "email-templates" => vec![&template],
                "engagement-exercises" => vec![&exercise],
                "support-grants" => vec![&support_grant],
                "webhook-subscriptions" => vec![&subscription],
                "workflows" => vec![&workflow],
                kind => vec![imports.get(kind).unwrap_or(&contact)],
            };
            let urls = asked.entry(path.clone()).or_default();
            if path == "/api/search" {
                let words = SECRETS.iter().map(|s| s.text).filter(|t| !t.contains('"'));
                urls.extend(
                    words
                        .chain(["Matrix"])
                        .map(|word| format!("{path}?q={word}")),
                );
            } else if path == "/api/insights/funnel" {
                urls.push(format!(
                    "{path}?pipeline={}",
                    pipeline["pid"].as_str().unwrap()
                ));
            } else if path == "/api/audits" {
                urls.push(format!("{path}?owner={owner}&since=2026-01-01T00:00:00Z"));
            } else if let (Some(open), Some(close)) = (path.find('{'), path.find('}')) {
                urls.extend(
                    records
                        .iter()
                        .map(|r| format!("{}{r}{}", &path[..open], &path[close + 1..])),
                );
            } else {
                urls.push(path.clone());
            }
        }
        let mut calls: BTreeMap<String, Vec<(&str, String, Value)>> = asked
            .into_iter()
            .map(|(path, urls)| {
                let urls = urls.into_iter().map(|url| ("GET", url, Value::Null));
                (path, urls.collect())
            })
            .collect();
        // Reads sent as `POST`. The names in the files are near the planted ones, not the same: a
        // preview repeats what the caller sent.
        let preview = |name: &str| {
            json!({ "csv": format!("Name,Email\n{name},someone@import.test\n"),
                    "mapping": { "display_name": "Name", "email": "Email" } })
        };
        for (path, body) in [
            ("/api/contact-imports/preview".to_string(), preview("Matrix Quillfeathr")),
            ("/api/lead-imports/preview".to_string(), preview("Matrix Dunmalow")),
            (format!("/api/workflows/{workflow}/dry-run"), json!({})),
            (
                "/api/reports/run".to_string(),
                json!({ "kind": "deal", "group_by": "state", "measure": "sum_amount" }),
            ),
        ] {
            let label = format!("POST {}", path.replace(&workflow, "{pid}"));
            calls.insert(label, vec![("POST", path, body)]);
        }
        // Every tool an agent may read with.
        for tool in TOOLS.iter().filter(|tool| tool.kind != Kind::Write) {
            let arguments = match (tool.name, tool.path.split('/').nth(2).unwrap()) {
                ("preview_merge_contacts", _) => {
                    json!({ "merged_pid": contact, "into_pid": other, "reason": "same person" })
                }
                ("preview_unmerge_contact", _) => {
                    json!({ "merged_pid": merge_src, "reason": "undo matrix duplicate" })
                }
                (_, _) if !tool.path.contains("{pid}") => json!({}),
                (_, "accounts") => json!({ "pid": account }),
                (_, "leads") => json!({ "pid": lead }),
                (_, "tickets") => json!({ "pid": ticket }),
                (_, "campaigns") => json!({ "pid": campaign }),
                (_, "segments") => json!({ "pid": segment }),
                _ => json!({ "pid": contact }),
            };
            let body = json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": { "name": tool.name, "arguments": arguments,
                            "_meta": { "io.modelcontextprotocol/protocolVersion": "2026-07-28" } },
            });
            calls.insert(format!("mcp {}", tool.name), vec![("POST", "/mcp".into(), body)]);
        }
        let ask = |call: &(&str, String, Value), token: &str| {
            let method = axum::http::Method::from_bytes(call.0.as_bytes()).unwrap();
            let mut sent = request
                .method(method, &call.1)
                .add_header("authorization", format!("Bearer {token}"));
            if let Some(tool) = call.2["params"]["name"].as_str() {
                sent = sent
                    .add_header("mcp-protocol-version", "2026-07-28")
                    .add_header("mcp-method", "tools/call")
                    .add_header("mcp-name", tool.to_string());
            }
            if call.1.contains("/attachments?") {
                sent = sent
                    .content_type("application/octet-stream")
                    .bytes(axum::body::Bytes::from_static(b"matrix upload"));
            } else if !call.2.is_null() {
                sent = sent.json(&call.2);
            }
            async move {
                let answer = sent.await;
                let (status, body) = (answer.status_code().as_u16(), answer.text());
                // A tool says it was refused in an answer that is itself `200`.
                let refused = status == 200 && body.contains("\"isError\":true");
                (if refused { 422 } else { status }, body)
            }
        };

        // The service reads everything: each value is there to be found, and each route answers.
        let mut found = BTreeSet::new();
        let mut silent = Vec::new();
        let mut bare = Vec::new();
        for (path, calls) in &calls {
            let mut answered = false;
            let before = found.len();
            for call in calls {
                let (status, body) = ask(call, &service).await;
                answered |= status == 200;
                let shown = SECRETS.iter().filter(|s| body.contains(s.text));
                found.extend(shown.map(|secret| (path.as_str(), secret.field)));
            }
            if !answered {
                silent.push(path.clone());
            } else if path.starts_with("POST ") && found.len() == before {
                bare.push(path.clone());
            }
        }
        let unseen: Vec<&str> = SECRETS
            .iter()
            .map(|s| s.field)
            .filter(|field| !found.iter().any(|(_, f)| f == field))
            .collect();

        assert!(
            unseen.is_empty(),
            "planted but never read back, so not tested: {unseen:?}"
        );
        assert_eq!(
            silent, NOT_EXERCISED,
            "the reads the service got no answer from"
        );
        assert_eq!(bare, SHOWS_NOTHING_PLANTED, "shows the service nothing planted, so not tested");

        // A run and a dry run's sample name records by id: to the service, and not to one denied
        // them. Workflows are for the administrator tier, so this outsider has that too.
        let mut named = Vec::new();
        for (label, denied) in [
            ("/api/workflows/{pid}/runs", &late),
            ("POST /api/workflows/{pid}/dry-run", &contact),
        ] {
            let call = &calls[label][0];
            assert!(ask(call, &service).await.1.contains(denied), "{label}");
            let (status, body) = ask(call, &operator).await;
            assert_eq!(status, 200, "{label}: {body}");
            if body.contains(denied) {
                named.push(label);
            }
        }
        assert!(named.is_empty(), "names a record the caller is denied: {named:?}");

        // Each total of deals shows the service all of them, and the outsider those it may read.
        let outsider = &personas.last().unwrap().1;
        for (path, field) in TOTALS_OF_DEALS {
            assert!(found.contains(&(*path, *field)), "{path} shows the service no {field}");
            let readable = match *field {
                "open deal amount" => "246813578",
                "open deal weighted amount" => "123406789",
                _ => "135792468",
            };
            let (status, body) = ask(&calls[*path][0], outsider).await;
            assert_eq!(status, 200, "{path}: {body}");
            assert!(body.contains(readable), "{path} leaves out a deal the caller may read: {body}");
            // The count beside the money is of the same deals.
            let counted = match *path {
                "/api/accounts/{pid}/clv" | "/api/campaigns/{pid}/funnel" => "won_deals",
                "/api/attribution" => "deals",
                "/api/insights/executive" => "deals_won",
                "/api/dashboards/sales" | "/api/forecast" => "open_deals",
                _ => continue,
            };
            let body: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(body[counted], 1, "{path}: {body}");
        }
        // Territory revenue is for the administrator tier, so it is asked as an outsider who has that.
        let revenue = ("GET", "/api/quotas/territory-attainment".to_string(), Value::Null);
        assert!(ask(&revenue, &service).await.1.contains("736455463"));
        let (status, body) = ask(&revenue, &operator).await;
        assert_eq!(status, 200, "{body}");
        assert!(body.contains("135792468") && !body.contains("736455463"), "{body}");

        // Manager and record owner are allowed unmasked reads on the planted sensitive fields
        // (CRM-T278, CRM-R101), proving both authorized visibility and masking/denial.
        for (role, token) in [("manager", &manager), ("owner", &owner_caller)] {
            for (path, expected_fields) in [
                (
                    format!("/api/contacts/{contact}"),
                    &[
                        "\"preferred_channel\":\"phone\"",
                        "Quillfeather",
                        "918273645",
                        "Brackenridge",
                    ][..],
                ),
                (
                    format!("/api/contacts/{contact}/custom-fields"),
                    &["Thistlewick", "Nettlecombe", "Yarrowdale"][..],
                ),
                (
                    format!("/api/accounts/{account}/custom-fields"),
                    &["Harrowgrange", "Pellington"][..],
                ),
                (
                    format!("/api/accounts/{account}/attachments"),
                    &["Brambleworth"][..],
                ),
                ("/api/deals".to_string(), &["918273645", "736455463"][..]),
                (format!("/api/leads/{lead}"), &["fernhollow"][..]),
                (
                    format!("/api/tickets/{ticket}"),
                    &["Brackenridge", "Hollinsclough"][..],
                ),
                (
                    "/api/activities".to_string(),
                    &["Wexcombe", "Oxenholt", "Saltersby", "Hollinsclough"][..],
                ),
            ] {
                // The account has no owner, so the owner of the other records reads it masked.
                if role == "owner" && path.starts_with("/api/accounts/") {
                    continue;
                }
                let (status, body) = ask(&("GET", path.clone(), Value::Null), token).await;
                assert_eq!(status, 200, "{role} GET {path}: {body}");
                for needle in expected_fields {
                    assert!(
                        body.contains(needle),
                        "{role} expected to see {needle} in GET {path}: {body}"
                    );
                }
            }
        }
        // Campaigns have no record owner, so manager sees campaign cost unmasked while a plain
        // record owner falls through to the masked catch-all rule.
        let (mgr_camp_status, mgr_camp_body) =
            ask(&("GET", "/api/campaigns".to_string(), Value::Null), &manager).await;
        assert_eq!(mgr_camp_status, 200, "manager campaigns: {mgr_camp_body}");
        assert!(mgr_camp_body.contains("564738291"), "manager sees campaign cost");
        let (own_camp_status, own_camp_body) =
            ask(&("GET", "/api/campaigns".to_string(), Value::Null), &owner_caller).await;
        assert_eq!(own_camp_status, 200, "owner campaigns: {own_camp_body}");
        assert!(
            !own_camp_body.contains("564738291"),
            "plain record owner does not see unowned campaign cost"
        );

        let mut leaks = BTreeSet::new();
        for (persona, token) in &personas {
            let outsider = *persona == "outsider";
            let unapproved_supplier = *persona == "supplier support (no grant)";
            for (path, calls) in &calls {
                for call in calls {
                    let (status, body) = ask(call, token).await;
                    // Neither a throttled nor a failed read shows what it would have answered.
                    if (status == 429 || status >= 500) && !NOT_EXERCISED.contains(&path.as_str()) {
                        leaks.insert(format!("{persona}: {path} answered {status}"));
                    }
                    for secret in SECRETS.iter().filter(|s| body.contains(s.text)) {
                        let forbidden = if unapproved_supplier {
                            true
                        } else if outsider {
                            secret.denied
                        } else {
                            secret.masked
                        };
                        if forbidden {
                            leaks.insert(format!("{persona}: {path} shows the {}", secret.field));
                        }
                    }
                }
            }
        }
        assert!(leaks.is_empty(), "{} leaks: {leaks:#?}", leaks.len());

        // Writes, last, as they change the records. A persona that may write a record but reads it
        // masked is not shown, in the answer, what its read would hide. None of the bodies adds a
        // value the persona could not know but where a title or summary is sent back as it was.
        let link = json!({ "system": "other", "url": "https://example.org/2", "label": "Seen" });
        let first = &pipeline["stage_pids"][0];
        let team_member = format!("person:{}", uuid::Uuid::new_v4());
        let team_query = format!("?person_ref={team_member}");
        let defer_query = format!("?candidate_pid={other}");
        let clawback_query = format!("?owner_ref={owner}");
        let writes: [(&str, &str, &str, Value); 71] = [
            ("POST /api/accounts", "", "",
             json!({ "organization_ref": "organization:$fresh", "display_name": "Matrix Created Account" })),
            ("POST /api/contacts", "", "",
             json!({ "person_ref": "person:$fresh", "display_name": "Matrix Created Contact" })),
            ("POST /api/deals", "", "",
             json!({ "name": "Matrix Created Deal", "pipeline_pid": pipeline["pid"], "amount_minor": 100, "currency": "GBP" })),
            ("POST /api/leads", "", "",
             json!({ "display_name": "Matrix Created Lead", "source": "web" })),
            ("POST /api/tickets", "", "",
             json!({ "title": "Matrix Created Ticket" })),
            ("POST /api/campaigns", "", "",
             json!({ "name": "Matrix Created Campaign $fresh", "currency": "GBP", "cost_minor": 100,
                     "segment_pid": segment, "subject": "Hi", "body": "Hi" })),
            ("PUT /api/contacts/{pid}", &contact, "", json!({ "job_title": "Buyer" })),
            ("PUT /api/contacts/{pid}/custom-fields", &contact, "", json!({ "values": { "business": "Plain" } })),
            ("PUT /api/contacts/{pid}/stakeholder", &contact, "", json!({ "influence": null })),
            ("PUT /api/contacts/{pid}/tags", &contact, "", json!({ "tags": [] })),
            ("POST /api/contacts/{pid}/external-links", &contact, "", link.clone()),
            ("POST /api/contacts/{pid}/attachments", &contact, "?name=note.txt", Value::Null),
            ("POST /api/contacts/{pid}/consent", &contact, "", json!({ "action": "withdrawn", "source": "phone" })),
            ("POST /api/contacts/{pid}/consent/request", &contact, "", json!({ "purpose": "newsletter", "source": "form" })),
            ("POST /api/contacts/{pid}/preferences-link", &contact, "", json!({})),
            ("POST /api/contacts/{pid}/repoint", &contact, "",
             json!({ "person_ref": "person:$fresh", "reason": "Moved" })),
            ("POST /api/contacts/{pid}/merge", &contact, "",
             json!({ "into_pid": other, "reason": "Same person", "dry_run": true })),
            ("POST /api/contacts/{pid}/unmerge", &contact, "",
             json!({ "reason": "Undo matrix", "dry_run": true })),
            ("POST /api/contacts/{pid}/erase", &contact, "", Value::Null),
            ("DELETE /api/contacts/{pid}/email-suppression", &contact, "", Value::Null),
            ("POST /api/contacts/{pid}/duplicates/defer", &contact, "",
             json!({ "candidate_pid": other, "reason": "Matrix review deferral" })),
            ("DELETE /api/contacts/{pid}/duplicates/defer", &contact, &defer_query, Value::Null),
            ("PUT /api/accounts/{pid}", &account, "", json!({ "industry": "Toys" })),
            ("PUT /api/accounts/{pid}/custom-fields", &account, "", json!({ "values": { "business": "Plain" } })),
            ("POST /api/accounts/{pid}/external-links", &account, "", link.clone()),
            ("POST /api/accounts/{pid}/attachments", &account, "?name=note.txt", Value::Null),
            ("PUT /api/accounts/{pid}/membership", &account, "",
             json!({ "joined_on": "2026-01-01", "status": "active" })),
            ("POST /api/accounts/{pid}/partnerships", &account, "",
             json!({ "kind": "vendor", "summary": "Matrix partnership" })),
            ("PUT /api/accounts/{pid}/stakeholder", &account, "", json!({ "role": null })),
            ("PUT /api/accounts/{pid}/tags", &account, "", json!({ "tags": [] })),
            ("PUT /api/accounts/{pid}/team", &account, "",
             json!({ "person_ref": team_member, "role": "sponsor" })),
            ("DELETE /api/accounts/{pid}/team", &account, &team_query, Value::Null),
            ("PUT /api/deals/{pid}", &deals[0], "", json!({ "expected_close_on": "2030-01-01" })),
            ("PUT /api/deals/{pid}/custom-fields", &deals[0], "", json!({ "values": { "business": "Plain" } })),
            ("PUT /api/deals/{pid}/position", &deals[0], "", json!({ "position": 0 })),
            ("POST /api/deals/{pid}/stage", &deals[0], "", json!({ "stage_pid": first })),
            ("POST /api/deals/{pid}/reopen", &deals[1], "", json!({ "reason": "Matrix reopen check" })),
            ("PUT /api/deals/{pid}/tags", &deals[0], "", json!({ "tags": [] })),
            ("POST /api/deals/{pid}/external-links", &deals[0], "", link.clone()),
            ("POST /api/deals/{pid}/attachments", &deals[0], "?name=note.txt", Value::Null),
            ("PUT /api/leads/{pid}", &lead, "", json!({ "display_name": "Matrix Dunmallow" })),
            ("PUT /api/leads/{pid}/custom-fields", &lead, "", json!({ "values": { "business": "Plain" } })),
            ("PUT /api/leads/{pid}/position", &lead, "", json!({ "position": 0 })),
            ("POST /api/leads/{pid}/status", &lead, "", json!({ "to": "contacted" })),
            ("PUT /api/leads/{pid}/tags", &lead, "", json!({ "tags": [] })),
            ("POST /api/leads/{pid}/external-links", &lead, "", link),
            ("POST /api/leads/{pid}/attachments", &lead, "?name=note.txt", Value::Null),
            ("PUT /api/tickets/{pid}", &ticket, "", json!({ "title": "Matrix Brackenridge" })),
            ("PUT /api/tickets/{pid}/position", &ticket, "", json!({ "position": 0 })),
            ("PUT /api/tickets/{pid}/priority", &ticket, "", json!({ "priority": "high", "reason": "Urgent" })),
            ("PUT /api/tickets/{pid}/theme", &ticket, "", json!({ "theme_key": null })),
            ("POST /api/tickets/{pid}/assign", &ticket, "",
             json!({ "assignee_ref": "person:$fresh", "reason": "Theirs" })),
            // And back: whose ticket it is decides who may read it.
            ("POST /api/tickets/{pid}/assign", &ticket, "", json!({ "assignee_ref": owner, "reason": "Back" })),
            ("POST /api/tickets/{pid}/status", &ticket, "", json!({ "to": "pending" })),
            ("POST /api/tickets/{pid}/customer-reply", &ticket, "", json!({})),
            ("PUT /api/activities/{pid}", &activities[0], "", json!({ "summary": "Wexcombe" })),
            ("PUT /api/activities/{pid}/done", &task, "", json!({})),
            ("POST /api/activities", &contact, "",
             json!({ "subject_kind": "contact", "subject_pid": contact, "kind": "note", "summary": "Rang" })),
            ("PUT /api/campaigns/{pid}/unknown-outcome", &campaign, "", json!({ "unknown_outcome": "do_not_resend" })),
            ("POST /api/campaigns/{pid}/status", &campaign, "", json!({ "to": "scheduled" })),
            ("POST /api/campaigns/{pid}/run", &campaign, "", json!({})),
            ("PUT /api/quotas", "", "",
             json!({ "owner_ref": owner, "period": "2030-Q1", "target_minor": 1000, "currency": "GBP" })),
            ("DELETE /api/quotas/{pid}", &quota, "", Value::Null),
            ("PUT /api/quotas/splits/{pid}", &deals[0], "",
             json!({ "shares": [{ "owner_ref": owner, "share_bps": 10_000 }] })),
            ("DELETE /api/quotas/splits/{pid}", &deals[0], "", Value::Null),
            ("PUT /api/quotas/clawbacks/{pid}", &deals[1], "",
             json!({ "owner_ref": owner, "amount_minor": 100, "reason": "Matrix" })),
            ("DELETE /api/quotas/clawbacks/{pid}", &deals[1], &clawback_query, Value::Null),
            ("PUT /api/quotas/teams", "", "",
             json!({ "name": "Matrix Team", "members": [owner] })),
            ("DELETE /api/quotas/teams/{pid}", &team, "", Value::Null),
            ("PUT /api/quotas/territories", "", "",
             json!({ "name": "Matrix Territory", "owner_ref": owner, "account_pids": [] })),
            ("DELETE /api/quotas/territories/{pid}", &territory, "", Value::Null),
        ];
        let families = ["accounts", "activities", "campaigns", "contacts", "deals", "leads", "quotas", "tickets"];
        let mut not_asked = Vec::new();
        for (path, item) in doc["paths"].as_object().unwrap() {
            if !path.starts_with("/api/") || !families.contains(&path.split('/').nth(2).unwrap()) {
                continue;
            }
            for method in ["post", "put", "delete"].into_iter().filter(|m| item.get(m).is_some()) {
                let label = format!("{} {path}", method.to_uppercase());
                if !writes.iter().any(|(asked, _, _, _)| *asked == label) {
                    not_asked.push(label);
                }
            }
        }
        let mut shown = BTreeSet::new();
        let mut answered = BTreeSet::new();
        for (persona, token) in &personas {
            let outsider = *persona == "outsider";
            let unapproved_supplier = *persona == "supplier support (no grant)";
            let active_supplier = *persona == "supplier support (active grant)";
            for (label, record, query, body) in &writes {
                let (method, path) = label.split_once(' ').unwrap();
                let resolved_body = if body.is_null() {
                    Value::Null
                } else {
                    let s = body.to_string();
                    if s.contains("$fresh") {
                        serde_json::from_str(&s.replace("$fresh", &uuid::Uuid::new_v4().to_string()))
                            .unwrap()
                    } else {
                        body.clone()
                    }
                };
                let full_path = format!("{}{query}", path.replace("{pid}", record));
                let call = (method, full_path, resolved_body);
                let (status, body) = ask(&call, token).await;
                // A refusal is a 403: a 404 or a 500 would hide a missing authorization check.
                if (unapproved_supplier || active_supplier || WRITES_REFUSED.contains(label))
                    && status != 403
                {
                    shown.insert(format!("{persona}: {label} answered {status}, not 403"));
                }
                if status == 429 || status >= 500 {
                    shown.insert(format!("{persona}: {label} answered {status}"));
                }
                if status == 200 && !outsider {
                    answered.insert(*label);
                }
                for secret in SECRETS.iter().filter(|s| body.contains(s.text)) {
                    let forbidden = if unapproved_supplier {
                        true
                    } else if outsider {
                        secret.denied
                    } else {
                        secret.masked
                    };
                    if forbidden {
                        shown.insert(format!("{persona}: {label} shows the {}", secret.field));
                    }
                }
            }
        }
        // Revoke the temporary supplier support grant so the live in-process registry stays clean.
        let revoke_resp = request
            .post(&format!("/api/support-grants/{active_grant_pid}/revoke"))
            .add_header("authorization", format!("Bearer {service}"))
            .json(&json!({ "reason": "Matrix test complete" }))
            .await;
        assert_eq!(
            revoke_resp.status_code(),
            200,
            "revoke supplier support grant: {}",
            revoke_resp.text()
        );
        // A name is hidden from the outsider in an answer it does get, and what it is shown instead
        // is not taken back as a name.
        for (path, field) in [
            (format!("/api/contacts/{contact}"), "display_name"),
            (format!("/api/contacts/{contact}"), "given_name"),
            (format!("/api/deals/{}", deals[0]), "name"),
            (format!("/api/leads/{lead}"), "display_name"),
        ] {
            let change = if path.contains("contacts") {
                json!({ "job_title": "Seller" })
            } else if path.contains("deals") {
                json!({ "expected_close_on": "2030-01-02" })
            } else {
                json!({ "display_name": "Matrix Dunmallow" })
            };
            let (status, body) = ask(&("PUT", path.clone(), change), outsider).await;
            assert_eq!(status, 200, "{path}: {body}");
            let body: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(body[field], "\u{2022}\u{2022}\u{2022}", "{path} {field}");
            let back = json!({ field: "\u{2022}\u{2022}\u{2022}" });
            let (status, body) = ask(&("PUT", path.clone(), back), outsider).await;
            assert_eq!(status, 422, "{path} {field}: {body}");
        }
        let unanswered: Vec<&str> =
            writes.iter().map(|w| w.0).filter(|label| !answered.contains(label)).collect();
        assert_eq!(
            not_asked, WRITES_NOT_ASKED,
            "documented writes this test does not ask"
        );
        assert_eq!(
            unanswered, WRITES_REFUSED,
            "no masked persona got an answer, so not tested"
        );
        assert!(shown.is_empty(), "{} leaks in writes: {shown:#?}", shown.len());
    })
    .await;
}
