//! The persona matrix over every documented read (CRM-R101, CRM-T278).
//!
//! One record of each kind is planted with a value nobody else has in each sensitive field. Every
//! `GET` in the API document is then asked as each persona, and no answer may hold a value that
//! persona must not see. The routes come from the document, so a new one is covered, or fails here
//! until it is.
//!
//! `#[ignore]`d: boots the app (needs PostgreSQL via `config/test.yaml` / `DB_URL`).
#![cfg(feature = "paseto")]

use std::collections::{BTreeMap, BTreeSet};

use axa_test::prelude::*;
use contact_relationship_management::app::App;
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

/// Totals that include a denied deal's amount, so the outsider can read it when it is the only one.
/// Whether they should leave such deals out is the owner's decision (CRM-T321). A route that joins
/// or leaves this list fails the test.
const TOTALS_WITH_DENIED_DEALS: &[(&str, &str)] = &[
    ("/api/accounts/{pid}/clv", "won deal amount"),
    ("/api/attribution", "won deal amount"),
    ("/api/campaigns/{pid}/funnel", "won deal amount"),
    ("/api/dashboards/sales", "open deal amount"),
    ("/api/forecast", "open deal weighted amount"),
    ("/api/insights/executive", "won deal amount"),
];

/// Reads this test asks but that have nothing to answer with, as it makes no such record: they are
/// **not tested here**.
const NOT_EXERCISED: &[&str] = &[
    "/api/articles/{pid}/versions",
    "/api/attachments/{pid}/content",
    "/api/business-calendars/{pid}",
];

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
        json!({ "effect": "allow", "actions": ["read"], "when": { "outsider": ["true"] } }),
    );
    rules.insert(
        0,
        json!({ "effect": "deny", "actions": ["read"],
                "when": { "outsider": ["true"], "resource.owner": [hidden] } }),
    );
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(policy.to_string());
    });
    let service = sign_as(&kid, "matrix-svc", &[("svc", &["true"])]);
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
            "outsider",
            sign_as(&kid, "matrix-outsider", &[("outsider", &["true"])]),
        ),
    ];
    request::<App, _, _>(|request, ctx| async move {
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
        send(
            "PUT",
            format!("/api/contacts/{contact}/custom-fields"),
            json!({ "values": { "business": "Thistlewick", "personal": "Nettlecombe",
                                "sensitive": "Yarrowdale" } }),
        )
        .await;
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
        send(
            "POST",
            format!("/api/deals/{}/stage", deals[1]),
            json!({ "stage_pid": pipeline["stage_pids"][1] }),
        )
        .await;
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
        for (kind, subject, summary) in [
            ("contact", &contact, "Wexcombe"),
            ("deal", &deals[0], "Oxenholt"),
            ("lead", &lead, "Saltersby"),
            ("ticket", &ticket, "Hollinsclough"),
        ] {
            send(
                "POST",
                "/api/activities".into(),
                json!({ "subject_kind": kind, "subject_pid": subject, "kind": "note",
                        "summary": summary, "sentiment": "negative" }),
            )
            .await;
        }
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
        let mut reports = Vec::new();
        for spec in [
            json!({ "kind": "deal", "group_by": "state", "measure": "sum_amount" }),
            json!({ "kind": "contact", "group_by": "status" }),
        ] {
            let name = format!("Matrix report {}", reports.len());
            let body = json!({ "name": name, "spec": spec, "shared": true });
            reports.push(pid(&send("POST", "/api/reports".into(), body).await));
        }

        // Every documented read, with each record the path can name.
        let doc: Value = request.get("/api-docs/openapi.json").await.json();
        let mut asked: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (path, item) in doc["paths"].as_object().unwrap() {
            if !path.starts_with("/api/") || item.get("get").is_none() {
                continue;
            }
            let records: Vec<&String> = match path.split('/').nth(2).unwrap() {
                "accounts" => vec![&account],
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
        let ask = |url: String, token: String| {
            let request = &request;
            async move {
                let answer = request
                    .get(&url)
                    .add_header("authorization", format!("Bearer {token}"))
                    .await;
                (answer.status_code().as_u16(), answer.text())
            }
        };

        // The service reads everything: each value is there to be found, and each route answers.
        let mut found = BTreeSet::new();
        let mut silent = Vec::new();
        for (path, urls) in &asked {
            let mut answered = false;
            for url in urls {
                let (status, body) = ask(url.clone(), service.clone()).await;
                answered |= status == 200;
                for secret in SECRETS.iter().filter(|s| body.contains(s.text)) {
                    found.insert(secret.field);
                }
            }
            if !answered {
                silent.push(path.clone());
            }
        }
        let unseen: Vec<&str> = SECRETS
            .iter()
            .map(|s| s.field)
            .filter(|f| !found.contains(f))
            .collect();

        assert!(
            unseen.is_empty(),
            "planted but never read back, so not tested: {unseen:?}"
        );
        assert_eq!(
            silent, NOT_EXERCISED,
            "the reads the service got no answer from"
        );

        let mut leaks = BTreeSet::new();
        let mut totals = BTreeSet::new();
        for (persona, token) in &personas {
            let outsider = *persona == "outsider";
            for (path, urls) in &asked {
                for url in urls {
                    let (status, body) = ask(url.clone(), token.clone()).await;
                    // Neither a throttled nor a failed read shows what it would have answered.
                    if (status == 429 || status >= 500) && !NOT_EXERCISED.contains(&path.as_str()) {
                        leaks.insert(format!("{persona}: {path} answered {status}"));
                    }
                    for secret in SECRETS.iter().filter(|s| body.contains(s.text)) {
                        if outsider
                            && TOTALS_WITH_DENIED_DEALS.contains(&(path.as_str(), secret.field))
                        {
                            totals.insert((path.as_str(), secret.field));
                        } else if if outsider {
                            secret.denied
                        } else {
                            secret.masked
                        } {
                            leaks.insert(format!("{persona}: {path} shows the {}", secret.field));
                        }
                    }
                }
            }
        }
        assert!(leaks.is_empty(), "{} leaks: {leaks:#?}", leaks.len());
        assert_eq!(
            totals.into_iter().collect::<Vec<_>>(),
            TOTALS_WITH_DENIED_DEALS,
            "a total no longer shows a denied deal: take it off the list"
        );
    })
    .await;
}
