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
    ("mcp get_campaign_funnel", "won deal amount"),
    ("mcp get_forecast", "open deal weighted amount"),
];

/// Reads this test asks but that have nothing to answer with, as it makes no such record: they are
/// **not tested here**.
const NOT_EXERCISED: &[&str] = &[
    "/api/articles/{pid}/versions",
    "/api/attachments/{pid}/content",
    "/api/business-calendars/{pid}",
    "mcp preview_unmerge_contact",
];

/// Reads sent as `POST` that answer, but show nothing planted even to the service: the report leaves
/// out a group this small (CRM-R78), and the dry run names records by id only, asked about below.
const SHOWS_NOTHING_PLANTED: &[&str] =
    &["POST /api/reports/run", "POST /api/workflows/{pid}/dry-run"];

/// Writes that no persona with a masked read may make (`403`), so their answers are not tested.
const WRITES_REFUSED: &[&str] = &[
    "POST /api/contacts/{pid}/merge",
    "PUT /api/quotas/splits/{pid}",
];

/// Answers of writes that name the record to a caller who may write it but is denied reading it. The
/// reference policy has no such persona; what the answer should be is the owner's decision
/// (CRM-T278). A write that joins or leaves this list fails the test.
const WRITES_NAMING_A_DENIED_RECORD: &[(&str, &str)] = &[
    ("POST /api/contacts/{pid}/repoint", "contact name"),
    ("POST /api/deals/{pid}/stage", "open deal name"),
    ("PUT /api/contacts/{pid}", "contact name"),
    ("PUT /api/contacts/{pid}/stakeholder", "contact name"),
    ("PUT /api/deals/{pid}", "open deal name"),
    ("PUT /api/deals/{pid}/position", "open deal name"),
    ("PUT /api/leads/{pid}", "lead name"),
    ("PUT /api/leads/{pid}/position", "lead name"),
];

/// Documented writes on these records that the test does not ask: **not tested here**. A new one
/// fails the test until it is asked or listed.
const WRITES_NOT_ASKED: &[&str] = &[
    "POST /api/accounts",
    "POST /api/accounts/{pid}/attachments",
    "PUT /api/accounts/{pid}/custom-fields",
    "POST /api/accounts/{pid}/external-links",
    "PUT /api/accounts/{pid}/membership",
    "POST /api/accounts/{pid}/partnerships",
    "PUT /api/accounts/{pid}/tags",
    "POST /api/campaigns",
    "POST /api/campaigns/{pid}/run",
    "POST /api/contacts",
    "POST /api/contacts/{pid}/attachments",
    "POST /api/contacts/{pid}/consent/request",
    "DELETE /api/contacts/{pid}/email-suppression",
    "POST /api/contacts/{pid}/erase",
    "POST /api/contacts/{pid}/preferences-link",
    "POST /api/contacts/{pid}/unmerge",
    "POST /api/deals",
    "POST /api/deals/{pid}/attachments",
    "PUT /api/deals/{pid}/custom-fields",
    "POST /api/deals/{pid}/reopen",
    "POST /api/leads",
    "POST /api/leads/{pid}/attachments",
    "PUT /api/leads/{pid}/custom-fields",
    "PUT /api/quotas",
    "PUT /api/quotas/clawbacks/{pid}",
    "DELETE /api/quotas/clawbacks/{pid}",
    "DELETE /api/quotas/splits/{pid}",
    "PUT /api/quotas/teams",
    "DELETE /api/quotas/teams/{pid}",
    "PUT /api/quotas/territories",
    "DELETE /api/quotas/territories/{pid}",
    "DELETE /api/quotas/{pid}",
    "POST /api/tickets",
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
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(policy.to_string());
    });
    let service = sign_as(&kid, "matrix-svc", &[("svc", &["true"])]);
    let operator = sign_as(
        &kid,
        "matrix-operator",
        &[("outsider", &["true"]), ("operator", &["true"])],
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
            if !call.2.is_null() {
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

        let mut leaks = BTreeSet::new();
        let mut totals = BTreeSet::new();
        for (persona, token) in &personas {
            let outsider = *persona == "outsider";
            for (path, calls) in &calls {
                for call in calls {
                    let (status, body) = ask(call, token).await;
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

        // Writes, last, as they change the records. A persona that may write a record but reads it
        // masked is not shown, in the answer, what its read would hide. None of the bodies adds a
        // value the persona could not know but where a title or summary is sent back as it was.
        let link = json!({ "system": "other", "url": "https://example.org/2", "label": "Seen" });
        let first = &pipeline["stage_pids"][0];
        let writes = [
            ("PUT /api/contacts/{pid}", &contact, json!({ "job_title": "Buyer" })),
            ("PUT /api/contacts/{pid}/custom-fields", &contact, json!({ "values": { "business": "Plain" } })),
            ("PUT /api/contacts/{pid}/stakeholder", &contact, json!({ "influence": null })),
            ("PUT /api/contacts/{pid}/tags", &contact, json!({ "tags": [] })),
            ("POST /api/contacts/{pid}/external-links", &contact, link.clone()),
            ("POST /api/contacts/{pid}/consent", &contact, json!({ "action": "withdrawn", "source": "phone" })),
            ("POST /api/contacts/{pid}/repoint", &contact,
             json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()), "reason": "Moved" })),
            ("POST /api/contacts/{pid}/merge", &contact,
             json!({ "into_pid": other, "reason": "Same person", "dry_run": true })),
            ("PUT /api/accounts/{pid}", &account, json!({ "industry": "Toys" })),
            ("PUT /api/accounts/{pid}/stakeholder", &account, json!({ "role": null })),
            ("PUT /api/deals/{pid}", &deals[0], json!({ "expected_close_on": "2030-01-01" })),
            ("PUT /api/deals/{pid}/position", &deals[0], json!({ "position": 0 })),
            ("POST /api/deals/{pid}/stage", &deals[0], json!({ "stage_pid": first })),
            ("PUT /api/deals/{pid}/tags", &deals[0], json!({ "tags": [] })),
            ("POST /api/deals/{pid}/external-links", &deals[0], link.clone()),
            ("PUT /api/leads/{pid}", &lead, json!({ "display_name": "Matrix Dunmallow" })),
            ("PUT /api/leads/{pid}/position", &lead, json!({ "position": 0 })),
            ("POST /api/leads/{pid}/status", &lead, json!({ "to": "contacted" })),
            ("PUT /api/leads/{pid}/tags", &lead, json!({ "tags": [] })),
            ("POST /api/leads/{pid}/external-links", &lead, link),
            ("PUT /api/tickets/{pid}", &ticket, json!({ "title": "Matrix Brackenridge" })),
            ("PUT /api/tickets/{pid}/position", &ticket, json!({ "position": 0 })),
            ("PUT /api/tickets/{pid}/priority", &ticket, json!({ "priority": "high", "reason": "Urgent" })),
            ("POST /api/tickets/{pid}/assign", &ticket,
             json!({ "assignee_ref": format!("person:{}", uuid::Uuid::new_v4()), "reason": "Theirs" })),
            // And back: whose ticket it is decides who may read it.
            ("POST /api/tickets/{pid}/assign", &ticket, json!({ "assignee_ref": owner, "reason": "Back" })),
            ("POST /api/tickets/{pid}/status", &ticket, json!({ "to": "pending" })),
            ("POST /api/tickets/{pid}/customer-reply", &ticket, json!({})),
            ("PUT /api/activities/{pid}", &activities[0], json!({ "summary": "Wexcombe" })),
            ("PUT /api/activities/{pid}/done", &task, json!({})),
            ("POST /api/activities", &contact,
             json!({ "subject_kind": "contact", "subject_pid": contact, "kind": "note", "summary": "Rang" })),
            ("PUT /api/campaigns/{pid}/unknown-outcome", &campaign, json!({ "unknown_outcome": "do_not_resend" })),
            ("POST /api/campaigns/{pid}/status", &campaign, json!({ "to": "scheduled" })),
            ("PUT /api/quotas/splits/{pid}", &deals[0],
             json!({ "shares": [{ "owner_ref": owner, "share_bps": 10_000 }] })),
        ];
        let families = ["accounts", "activities", "campaigns", "contacts", "deals", "leads", "quotas", "tickets"];
        let mut not_asked = Vec::new();
        for (path, item) in doc["paths"].as_object().unwrap() {
            if !path.starts_with("/api/") || !families.contains(&path.split('/').nth(2).unwrap()) {
                continue;
            }
            for method in ["post", "put", "delete"].into_iter().filter(|m| item.get(m).is_some()) {
                let label = format!("{} {path}", method.to_uppercase());
                if !writes.iter().any(|(asked, _, _)| *asked == label) {
                    not_asked.push(label);
                }
            }
        }
        let mut shown = BTreeSet::new();
        let mut shown_to_outsider = BTreeSet::new();
        let mut answered = BTreeSet::new();
        for (persona, token) in &personas {
            for (label, record, body) in &writes {
                let (method, path) = label.split_once(' ').unwrap();
                let call = (method, path.replace("{pid}", record), body.clone());
                let (status, body) = ask(&call, token).await;
                let outsider = *persona == "outsider";
                if status == 200 && !outsider {
                    answered.insert(*label);
                }
                for secret in SECRETS.iter().filter(|s| body.contains(s.text)) {
                    if outsider && secret.denied {
                        shown_to_outsider.insert((*label, secret.field));
                    } else if !outsider && secret.masked {
                        shown.insert(format!("{persona}: {label} shows the {}", secret.field));
                    }
                }
            }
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
        assert_eq!(
            shown_to_outsider.into_iter().collect::<Vec<_>>(),
            WRITES_NAMING_A_DENIED_RECORD,
            "answers naming a record the caller is denied"
        );
        assert!(shown.is_empty(), "{} leaks in writes: {shown:#?}", shown.len());
    })
    .await;
}
