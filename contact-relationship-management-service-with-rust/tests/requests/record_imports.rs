//! Contact and account import (CRM-R43): the preview, the person and organization lookups, the
//! rows left out, no consent, no workflows, and undo.

use std::fmt::Write as _;

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use contact_relationship_management::clients::Mode;
use serde_json::{Value, json};
use serial_test::serial;
use sqlx::Row as _;

use super::seed_contact;
use crate::scoped_auth::scoped;

async fn count(db: &sqlx::PgPool, sql: &str) -> i64 {
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_optional(db)
        .await
        .unwrap()
        .unwrap()
        .try_get("n")
        .unwrap()
}

const CONTACTS: &str = "Name,Email,Job title\n\
    Imp Ortone,imp.ortone@import.test,Buyer\n\
    Imp Ortwo,imp.ortwo@import.test,\n\
    ,nobody@import.test,\n\
    Bad Address,not-an-address,\n\
    Imp Ortone Again,IMP.ORTONE@import.test,\n";

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn repeated_mapped_headers_are_refused_before_an_import_is_created() {
    request::<App, _, _>(|request, ctx| async move {
        let db = contact_relationship_management::db::pool(&ctx);
        let imports = "SELECT (SELECT count(*) FROM lead_imports) + (SELECT count(*) FROM record_imports) AS n";
        let before = count(db, imports).await;
        for kind in ["lead", "contact", "account"] {
            let path = format!("/api/{kind}-imports");
            let mut mapping = json!({ "display_name": "Name" });
            if kind == "contact" {
                mapping["email"] = json!("Email");
            }
            let csv = "Name, Email, Name ,Full name\nA,a@example.test,B,Full Name";
            let preview: Value = request.post(&format!("{path}/preview")).json(&json!({ "csv": csv })).await.json();
            assert_eq!(preview["suggested_mapping"]["display_name"], "Full name");
            request.post(&format!("{path}/preview")).json(&json!({ "csv": csv, "mapping": mapping }))
                .await.assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
            request.post(&path).json(&json!({ "csv": csv, "mapping": mapping, "source_note": "Test file", "obtained_on": "2026-01-01" }))
                .await.assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        }
        assert_eq!(count(db, imports).await, before);
    }).await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn contacts_are_previewed_then_imported_with_no_consent_and_undone() {
    request::<App, _, _>(|request, ctx| async move {
        // Someone the file looks like, and a workflow an import must not start.
        let known = seed_contact!(&request, "Imp Ortone").await;
        request
            .post("/api/workflows")
            .json(&json!({ "name": "On create", "trigger": "contact_created",
                           "actions": [{ "type": "create_task", "summary": "Hello" }] }))
            .await
            .assert_status_ok();

        let columns: Value = request
            .post("/api/contact-imports/preview")
            .json(&json!({ "csv": CONTACTS }))
            .await
            .json();
        assert_eq!(columns["rows"], 5);
        assert_eq!(columns["suggested_mapping"]["display_name"], "Name");
        assert_eq!(columns["suggested_mapping"]["email"], "Email");
        assert_eq!(columns["suggested_mapping"]["job_title"], "Job title");

        let mapping = columns["suggested_mapping"].clone();
        let preview: Value = request
            .post("/api/contact-imports/preview")
            .json(&json!({ "csv": CONTACTS, "mapping": mapping }))
            .await
            .json();
        assert_eq!((preview["valid"].as_i64(), preview["invalid"].as_i64()), (Some(3), Some(2)));
        let report = preview["report"].as_array().unwrap();
        assert!(report[2]["reason"].as_str().unwrap().contains("no name"));
        assert!(report[3]["reason"].as_str().unwrap().contains("email"));
        let advice = report[0]["likely_duplicates"].as_array().unwrap();
        assert!(advice.iter().any(|d| d["pid"] == json!(known)), "{advice:?}");
        assert_eq!(count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM contacts").await, 1, "a preview saves nothing");

        // A missing required column, a bad date, a missing note.
        for body in [
            json!({ "csv": CONTACTS, "mapping": { "display_name": "Name" },
                    "source_note": "x", "obtained_on": "2026-01-01" }),
            json!({ "csv": CONTACTS, "mapping": mapping, "source_note": " ", "obtained_on": "2026-01-01" }),
            json!({ "csv": CONTACTS, "mapping": mapping, "source_note": "x", "obtained_on": "2999-01-01" }),
        ] {
            request
                .post("/api/contact-imports")
                .json(&body)
                .await
                .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        }

        let done: Value = request
            .post("/api/contact-imports")
            .json(&json!({ "csv": CONTACTS, "mapping": mapping, "source_note": "Trade show",
                           "obtained_on": "2026-10-01" }))
            .await
            .json();
        // Three valid rows, but the first and the last are one address: one contact is made for it.
        assert_eq!(done["created_count"], 2, "{done}");
        assert_eq!(done["invalid_count"], 2);
        assert_eq!(done["skipped_count"], 1, "the repeated address");
        assert_eq!(done["status"], "completed");
        let consents = count(
            contact_relationship_management::db::pool(&ctx),
            "SELECT count(*) AS n FROM contacts WHERE display_name LIKE 'Imp Ort%' \
             AND marketing_consent <> 'never' AND id > (SELECT min(id) FROM contacts)",
        )
        .await;
        assert_eq!(consents, 0, "an imported contact has no consent");
        assert_eq!(
            count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM activities WHERE kind = 'task'").await,
            0,
            "an import starts no workflow"
        );
        let job = count(
            contact_relationship_management::db::pool(&ctx),
            "SELECT count(*) AS n FROM contacts WHERE job_title = 'Buyer'",
        )
        .await;
        assert_eq!(job, 1);

        // Undo: one of the two has been worked since, so it stays.
        let ids = sqlx::query(sqlx::AssertSqlSafe("SELECT pid::text AS p FROM contacts WHERE display_name IN ('Imp Ortone', 'Imp Ortwo') \
                 AND id > (SELECT min(id) FROM contacts) ORDER BY id"
                    .to_string())).fetch_all(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        let first: String = ids[0].try_get("p").unwrap();
        request
            .post("/api/activities")
            .json(&json!({ "subject_kind": "contact", "subject_pid": first,
                           "kind": "note", "summary": "Spoke at the show" }))
            .await
            .assert_status_ok();
        let import = done["pid"].as_str().unwrap();
        let undone: Value = request
            .post(&format!("/api/contact-imports/{import}/undo"))
            .await
            .json();
        assert_eq!((undone["removed"].as_i64(), undone["kept"].as_i64()), (Some(1), Some(1)));
        request
            .post(&format!("/api/contact-imports/{import}/undo"))
            .await
            .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        let listed: Vec<Value> = request.get("/api/contact-imports").await.json();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["status"], "undone");
        // An account import is not found under the contact route.
        request
            .get(&format!("/api/account-imports/{import}"))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
    })
    .await;
}

/// The register can change between preview and commit, and during a person lookup.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn mapped_jurisdictions_are_checked_before_lookup_and_at_insert() {
    let _scope = scoped(|s| s.upstream_mode = Mode::Http);
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        sqlx::query(
            "INSERT INTO consent_jurisdictions (code, layer) VALUES \
             ('XA','national'),('XB','national'),('XC','national')",
        )
        .execute(pool)
        .await
        .unwrap();
        let (tx, mut lookups) = tokio::sync::mpsc::unbounded_channel();
        let db = pool.clone();
        let lookup = move |axum::Json(body): axum::Json<Value>| {
            let (db, tx) = (db.clone(), tx.clone());
            async move {
                if body["name"] == "Retired" {
                    sqlx::query("DELETE FROM consent_jurisdictions WHERE code = 'XB'")
                        .execute(&db)
                        .await
                        .unwrap();
                }
                tx.send(body).unwrap();
                axum::Json(json!({"pid":uuid::Uuid::new_v4()}))
            }
        };
        let router = axum::Router::new().route("/api/persons", axum::routing::post(lookup));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let mut env = crate::scoped_env::ScopedEnv::default();
        env.set("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL", &url);

        let csv = "Name,Email,Zone\nAda,a@x.test, XA \nGrace,g@x.test,\nRetired,r@x.test,XB\n\
                   Gone,c@x.test,XC\nUnknown,z@x.test,ZZ\nInvalid,i@x.test,private-value";
        let mapping = json!({"display_name":"Name","email":"Email","consent_jurisdiction":"Zone"});
        let preview: Value = request
            .post("/api/contact-imports/preview")
            .json(&json!({"csv":csv,"mapping":mapping}))
            .await
            .json();
        assert_eq!(preview["valid"], 4, "{preview}");
        assert_eq!(preview["invalid"], 2);
        assert!(preview["suggested_mapping"]["consent_jurisdiction"].is_null());
        assert_eq!(
            preview["report"][4]["reason"],
            "unregistered consent jurisdiction code"
        );
        assert!(!preview.to_string().contains("private-value"));
        assert!(lookups.try_recv().is_err());
        sqlx::query("DELETE FROM consent_jurisdictions WHERE code = 'XC'")
            .execute(pool)
            .await
            .unwrap();
        let done: Value = request
            .post("/api/contact-imports")
            .json(&json!({
                "csv":csv,"mapping":mapping,"source_note":"Test","obtained_on":"2026-01-01"
            }))
            .await
            .json();
        server.abort();
        assert_eq!(done["created_count"], 2, "{done}");
        assert_eq!(done["invalid_count"], 3);
        assert_eq!(done["failed_count"], 1);
        let mut names = Vec::new();
        while let Ok(body) = lookups.try_recv() {
            assert_eq!(body, json!({"name":body["name"],"email":body["email"]}));
            names.push(body["name"].as_str().unwrap().to_owned());
        }
        names.sort();
        assert_eq!(names, ["Ada", "Grace", "Retired"]);
        let rows: Vec<(String, Option<String>, String, Value)> = sqlx::query_as(
            "SELECT c.display_name, c.consent_jurisdiction, c.marketing_consent, a.snapshot \
             FROM contacts c JOIN audit_logs a ON a.entity_pid = c.pid \
             WHERE a.action = 'created' ORDER BY c.id",
        )
        .fetch_all(pool)
        .await
        .unwrap();
        assert_eq!(
            rows,
            vec![
                (
                    "Ada".into(),
                    Some("XA".into()),
                    "never".into(),
                    json!({"import":done["pid"],"fields":["consent_jurisdiction"]})
                ),
                (
                    "Grace".into(),
                    None,
                    "never".into(),
                    json!({"import":done["pid"]})
                ),
            ]
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_person_service_that_cannot_answer_fails_the_row_not_the_import() {
    let _scope = scoped(|s| s.upstream_mode = Mode::Http);
    request::<App, _, _>(|request, _ctx| async move {
        let done: Value = request
            .post("/api/contact-imports")
            .json(&json!({
                "csv": "Name,Email\nAda Lovelace,ada@import.test\n",
                "mapping": { "display_name": "Name", "email": "Email" },
                "source_note": "Test", "obtained_on": "2026-10-01" }))
            .await
            .json();
        assert_eq!(done["created_count"], 0);
        assert_eq!(done["failed_count"], 1);
        assert_eq!(done["status"], "completed");
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn accounts_are_imported_with_tiers_and_duplicates_by_name_and_undone() {
    request::<App, _, _>(|request, ctx| async move {
        request
            .post("/api/accounts")
            .json(&json!({ "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                           "display_name": "Engine Co" }))
            .await
            .assert_status_ok();
        let urn = format!("organization:{}", uuid::Uuid::new_v4());
        let csv = format!(
            "Company,Ref,Tier,Sector\n\
             engine  co,,customer,Machines\n\
             Foundry Ltd,{urn},,Metal\n\
             Foundry Ltd,,,\n\
             Badtier Inc,,vip,\n"
        );
        let columns: Value = request
            .post("/api/account-imports/preview")
            .json(&json!({ "csv": csv }))
            .await
            .json();
        let mapping = json!({ "display_name": "Company", "organization_ref": "Ref",
                              "tier": "Tier", "industry": "Sector" });
        assert_eq!(columns["suggested_mapping"]["industry"], "Sector");
        let preview: Value = request
            .post("/api/account-imports/preview")
            .json(&json!({ "csv": csv, "mapping": mapping }))
            .await
            .json();
        assert_eq!((preview["valid"].as_i64(), preview["invalid"].as_i64()), (Some(3), Some(1)));
        let report = preview["report"].as_array().unwrap();
        assert_eq!(report[0]["likely_duplicates"][0]["kind"], "account");
        assert_eq!(report[2]["likely_duplicates"][0]["kind"], "row");
        assert!(report[3]["reason"].as_str().unwrap().contains("tier"));

        let done: Value = request
            .post("/api/account-imports")
            .json(&json!({ "csv": csv, "mapping": mapping, "source_note": "Register",
                           "obtained_on": "2026-10-01", "skip_likely_duplicates": true }))
            .await
            .json();
        // Engine Co is already here and the second Foundry Ltd repeats the first: both left out.
        assert_eq!(done["created_count"], 1, "{done}");
        assert_eq!(done["skipped_count"], 2);
        assert_eq!(
            count(
                contact_relationship_management::db::pool(&ctx),
                &format!("SELECT count(*) AS n FROM accounts WHERE organization_ref = '{urn}' AND industry = 'Metal'")
            )
            .await,
            1
        );
        // Undo keeps an account a contact has been attached to.
        let pid = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT pid::text AS p FROM accounts WHERE organization_ref = '{urn}'"))).fetch_optional(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap()
            .unwrap()
            .try_get::<String, _>("p")
            .unwrap();
        let contact: Value = request
            .post("/api/contacts")
            .json(&json!({ "person_ref": format!("person:{}", uuid::Uuid::new_v4()),
                           "display_name": "Works There", "account_pid": pid }))
            .await
            .json();
        assert!(contact["pid"].is_string());
        let undone: Value = request
            .post(&format!("/api/account-imports/{}/undo", done["pid"].as_str().unwrap()))
            .await
            .json();
        assert_eq!((undone["removed"].as_i64(), undone["kept"].as_i64()), (Some(0), Some(1)));
    })
    .await;
}

/// A note written on an imported contact while the import is being undone is waited for, and the
/// contact it names is kept: the undo locks the contacts before it decides which were used, so it
/// never removes one a concurrent write is attaching to (CRM-T410).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_note_written_during_an_undo_keeps_its_contact() {
    request::<App, _, _>(|request, ctx| async move {
        let done: Value = request
            .post("/api/contact-imports")
            .json(&json!({ "csv": "Name,Email\nRace Undo,race.undo@import.test\n",
                           "mapping": { "display_name": "Name", "email": "Email" },
                           "source_note": "Trade show", "obtained_on": "2026-10-01" }))
            .await
            .json();
        assert_eq!(done["created_count"], 1, "{done}");
        let import = done["pid"].as_str().unwrap().to_string();
        let contact: String = sqlx::query("SELECT pid::text AS p FROM contacts WHERE display_name = 'Race Undo'")
            .fetch_one(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap()
            .try_get("p")
            .unwrap();

        // A writer on a second connection: it holds the contact as the API's writes do, and
        // adds a note it has not yet committed.
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        let mut write = other.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM contacts WHERE pid = $1::uuid AND deleted_at IS NULL FOR KEY SHARE")
            .bind(&contact)
            .execute(&mut *write)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO activities (pid, subject_kind, subject_pid, kind, occurred_at, summary) \
             VALUES (gen_random_uuid(), 'contact', $1::uuid, 'note', now(), 'Called during the undo')",
        )
        .bind(&contact)
        .execute(&mut *write)
        .await
        .unwrap();

        let undo = async { request.post(&format!("/api/contact-imports/{import}/undo")).await };
        let commit = super::commit_once_blocked(&other, write);
        let (undone, ()) = tokio::join!(undo, commit);
        let undone: Value = undone.json();
        assert_eq!((undone["removed"].as_i64(), undone["kept"].as_i64()), (Some(0), Some(1)), "{undone}");
        let live = count(
            contact_relationship_management::db::pool(&ctx),
            "SELECT count(*) AS n FROM contacts WHERE display_name = 'Race Undo' AND deleted_at IS NULL",
        )
        .await;
        assert_eq!(live, 1, "the contact with a note is kept");
    })
    .await;
}

/// An account a write names while its import is being undone is waited for and kept: the undo
/// locks the accounts before it decides which were used (CRM-T410).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_account_named_during_an_undo_is_kept() {
    request::<App, _, _>(|request, ctx| async move {
        let done: Value = request
            .post("/api/account-imports")
            .json(&json!({ "csv": "Company\nRace Undo Ltd\n", "mapping": { "display_name": "Company" },
                           "source_note": "Register", "obtained_on": "2026-10-01" }))
            .await
            .json();
        assert_eq!(done["created_count"], 1, "{done}");
        let import = done["pid"].as_str().unwrap().to_string();
        let account: String = sqlx::query("SELECT pid::text AS p FROM accounts WHERE display_name = 'Race Undo Ltd'")
            .fetch_one(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap()
            .try_get("p")
            .unwrap();

        // A writer on a second connection holds the account as the API's writes do, and opens a
        // partnership it has not yet committed.
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        let mut write = other.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM accounts WHERE pid = $1::uuid AND deleted_at IS NULL FOR KEY SHARE")
            .bind(&account)
            .execute(&mut *write)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO partnerships (pid, account_pid, kind, stage, summary) \
             VALUES (gen_random_uuid(), $1::uuid, 'university', 'scouting', 'Opened during the undo')",
        )
        .bind(&account)
        .execute(&mut *write)
        .await
        .unwrap();

        let undo = async { request.post(&format!("/api/account-imports/{import}/undo")).await };
        let commit = super::commit_once_blocked(&other, write);
        let (undone, ()) = tokio::join!(undo, commit);
        let undone: Value = undone.json();
        assert_eq!((undone["removed"].as_i64(), undone["kept"].as_i64()), (Some(0), Some(1)), "{undone}");
        let live = count(
            contact_relationship_management::db::pool(&ctx),
            "SELECT count(*) AS n FROM accounts WHERE display_name = 'Race Undo Ltd' AND deleted_at IS NULL",
        )
        .await;
        assert_eq!(live, 1, "the account with a partnership is kept");
    })
    .await;
}

/// A write naming an account that an import's undo is removing at that moment waits for the undo
/// and is refused (`404`), so nothing is kept naming a removed account (CRM-T410). The undo is
/// played on a second connection: it locks the account and removes it, then commits once the
/// request has blocked on it.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_write_naming_an_account_being_removed_is_refused() {
    request::<App, _, _>(|request, ctx| async move {
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let (pipeline_pid, _) = super::seed_pipeline!(&request).await;
        request
            .post("/api/custom-fields")
            .json(&json!({ "entity": "account", "key": "region", "label": "Region", "kind": "text",
                           "sensitivity": "business", "choices": [] }))
            .await
            .assert_status_ok();
        let writes: [(&str, &str, Value); 8] = [
            (
                "post",
                "/api/contacts",
                json!({ "person_ref": super::a_person(), "display_name": "Ann" }),
            ),
            (
                "post",
                "/api/accounts/{a}/partnerships",
                json!({ "kind": "university", "summary": "Lab" }),
            ),
            (
                "put",
                "/api/accounts/{a}/membership",
                json!({ "joined_on": "2026-01-01" }),
            ),
            (
                "post",
                "/api/activities",
                json!({ "subject_kind": "account", "kind": "note", "summary": "Hi" }),
            ),
            ("put", "/api/accounts/{a}/tags", json!({ "tags": ["vip"] })),
            ("post", "/api/deals", json!({ "name": "Renewal", "pipeline_pid": pipeline_pid,
                                           "amount_minor": 1, "currency": "GBP" })),
            ("put", "/api/accounts/{a}/custom-fields", json!({ "values": { "region": "North" } })),
            ("post", "/api/accounts/{a}/external-links",
             json!({ "system": "hubspot", "url": "https://app.hubspot.com/contacts/1/record/0-2/2" })),
        ];
        for (method, path, mut body) in writes {
            let created: Value = request
                .post("/api/accounts")
                .json(
                    &json!({ "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                               "display_name": "Going Ltd" }),
                )
                .await
                .json();
            let account = created["pid"].as_str().unwrap().to_string();
            if path == "/api/contacts" || path == "/api/deals" {
                body["account_pid"] = json!(account);
            }
            if path == "/api/activities" {
                body["subject_pid"] = json!(account);
            }
            let path = path.replace("{a}", &account);

            let other = sqlx::PgPool::connect(&uri).await.unwrap();
            let mut removal = other.begin().await.unwrap();
            sqlx::query("SELECT 1 FROM accounts WHERE pid = $1::uuid FOR UPDATE")
                .bind(&account)
                .execute(&mut *removal)
                .await
                .unwrap();
            sqlx::query("UPDATE accounts SET deleted_at = now() WHERE pid = $1::uuid")
                .bind(&account)
                .execute(&mut *removal)
                .await
                .unwrap();
            let write = async {
                if method == "put" {
                    request.put(&path).json(&body).await
                } else {
                    request.post(&path).json(&body).await
                }
            };
            let commit = super::commit_once_blocked(&other, removal);
            let (answer, ()) = tokio::join!(write, commit);
            answer.assert_status(axum::http::StatusCode::NOT_FOUND);
        }
        let named = count(
            contact_relationship_management::db::pool(&ctx),
            "SELECT (SELECT count(*) FROM contacts c JOIN accounts a ON a.pid = c.account_pid \
               WHERE a.deleted_at IS NOT NULL) \
             + (SELECT count(*) FROM partnerships) + (SELECT count(*) FROM memberships) \
             + (SELECT count(*) FROM activities WHERE subject_kind = 'account') \
             + (SELECT count(*) FROM taggings) + (SELECT count(*) FROM deals) \
             + (SELECT count(*) FROM custom_field_values) + (SELECT count(*) FROM external_links) AS n",
        )
        .await;
        assert_eq!(named, 0, "nothing names a removed account");
    })
    .await;
}

/// CRM-T331: an account import's preview compares every account, read 5,000 at a time: one on the
/// second page is found, and the search is never limited.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_account_past_the_first_page_is_found() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let preview = |name: &'static str| {
            request
                .post("/api/account-imports/preview")
                .json(&json!({ "csv": format!("Company\n{name}\n"), "mapping": { "display_name": "Company" } }))
        };
        let accounts = |names: &'static str, from: i32, to: i32| {
            sqlx::query(
                "INSERT INTO accounts (pid, organization_ref, display_name, tier) \
                 SELECT gen_random_uuid(), 'organization:' || gen_random_uuid(), \
                 CASE WHEN $1 = '' THEN 'Filler ' || n ELSE $1 END, 'prospect' \
                 FROM generate_series($2, $3) n",
            )
            .bind(names)
            .bind(from)
            .bind(to)
            .execute(pool)
        };
        // The oldest, then 4,999 more: exactly one page.
        accounts("Early Ltd", 1, 1).await.unwrap();
        accounts("", 1, 4999).await.unwrap();
        let within: Value = preview("Early Ltd").await.json();
        assert_eq!(within["duplicates_partial"], false, "{within}");
        assert_eq!(within["likely_duplicates"], 1, "{within}");
        // One more, the newest: alone on the second page.
        accounts("Late Ltd", 1, 1).await.unwrap();
        let beyond: Value = preview("Late Ltd").await.json();
        assert_eq!(beyond["likely_duplicates"], 1, "{beyond}");
        assert_eq!(beyond["duplicates_partial"], false, "{beyond}");
        let early: Value = preview("Early Ltd").await.json();
        assert_eq!(early["likely_duplicates"], 1, "the oldest is still compared: {early}");
    })
    .await;
}

/// CRM-T410: a lead converted into a deal on an account, and a file uploaded to an account, while
/// an import's undo is removing that account, each wait for the undo and are refused (`404`), and
/// nothing is kept: no deal, the lead still qualified, no attachment row and no stored file.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_conversion_or_a_file_naming_an_account_being_removed_is_refused() {
    let dir = std::env::temp_dir().join(format!("crm-t410-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir_text = dir.to_string_lossy().to_string();
    let _scope = scoped(|s| s.attachment_dir = Some(dir_text));
    request::<App, _, _>(|request, ctx| async move {
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        let (pipeline_pid, _) = super::seed_pipeline!(&request).await;
        let lead: Value = request
            .post("/api/leads")
            .json(&json!({ "display_name": "Prospect", "source": "referral" }))
            .await
            .json();
        let lead_pid = lead["pid"].as_str().unwrap().to_string();
        for to in ["contacted", "qualified"] {
            request
                .post(&format!("/api/leads/{lead_pid}/status"))
                .json(&json!({ "to": to }))
                .await
                .assert_status_ok();
        }
        for case in ["conversion", "file"] {
            let created: Value = request
                .post("/api/accounts")
                .json(
                    &json!({ "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                               "display_name": "Going Ltd" }),
                )
                .await
                .json();
            let account = created["pid"].as_str().unwrap().to_string();
            let mut removal = other.begin().await.unwrap();
            sqlx::query("SELECT 1 FROM accounts WHERE pid = $1::uuid FOR UPDATE")
                .bind(&account)
                .execute(&mut *removal)
                .await
                .unwrap();
            sqlx::query("UPDATE accounts SET deleted_at = now() WHERE pid = $1::uuid")
                .bind(&account)
                .execute(&mut *removal)
                .await
                .unwrap();
            let write = async {
                if case == "conversion" {
                    request
                        .post(&format!("/api/leads/{lead_pid}/status"))
                        .json(&json!({ "to": "converted", "person_ref": super::a_person(),
                                       "deal": { "name": "Won", "pipeline_pid": pipeline_pid,
                                                 "amount_minor": 1, "currency": "GBP",
                                                 "account_pid": account } }))
                        .await
                } else {
                    request
                        .post(&format!(
                            "/api/accounts/{account}/attachments?name=terms.pdf"
                        ))
                        .content_type("application/octet-stream")
                        .bytes(axum::body::Bytes::from_static(b"%PDF-1.7\n%%EOF\n"))
                        .await
                }
            };
            let (answer, ()) = tokio::join!(write, super::commit_once_blocked(&other, removal));
            answer.assert_status(axum::http::StatusCode::NOT_FOUND);
        }
        let still: Value = request.get(&format!("/api/leads/{lead_pid}")).await.json();
        assert_eq!(still["lead"]["status"], "qualified", "{still}");
        let kept = count(
            contact_relationship_management::db::pool(&ctx),
            "SELECT (SELECT count(*) FROM deals) + (SELECT count(*) FROM attachments) AS n",
        )
        .await;
        assert_eq!(kept, 0, "no deal and no attachment row");
    })
    .await;
    let stored = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name() != "incoming")
        .flat_map(|e| std::fs::read_dir(e.path()).into_iter().flatten())
        .count();
    assert_eq!(stored, 0, "the stored file was removed");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// CRM-T427: as for leads, an import undone while it runs stops at its next batch and stays undone.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_import_undone_while_it_runs_stops_and_stays_undone() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        // The undo lands as the first batch is saved.
        sqlx::raw_sql(
            "CREATE OR REPLACE FUNCTION test_undo() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN NEW.status := 'undone'; NEW.undone_at := now(); NEW.undone_count := 0; \
             RETURN NEW; END $$; \
             CREATE OR REPLACE TRIGGER test_undo BEFORE UPDATE OF created_pids ON record_imports \
             FOR EACH ROW EXECUTE FUNCTION test_undo()",
        )
        .execute(pool)
        .await
        .unwrap();
        let mut answers = Vec::new();
        for (path, header, mapping) in [
            (
                "/api/contact-imports",
                "Name,Email",
                json!({ "display_name": "Name", "email": "Email" }),
            ),
            (
                "/api/account-imports",
                "Name,Tier",
                json!({ "display_name": "Name" }),
            ),
        ] {
            let mut file = format!("{header}\n");
            for n in 0..120 {
                let second = if path == "/api/contact-imports" {
                    format!("stopped{n}@import.test")
                } else {
                    String::new()
                };
                writeln!(file, "Stopped Mid Way {n},{second}").unwrap();
            }
            answers.push(
                request
                    .post(path)
                    .json(
                        &json!({ "csv": file, "mapping": mapping, "source_note": "Show",
                                   "obtained_on": "2026-10-01" }),
                    )
                    .await,
            );
        }
        sqlx::raw_sql("DROP TRIGGER test_undo ON record_imports; DROP FUNCTION test_undo()")
            .execute(pool)
            .await
            .unwrap();
        for answer in answers {
            assert_eq!(answer.status_code(), 200, "{}", answer.text());
            let done: Value = answer.json();
            assert_eq!(done["status"], "undone", "{done}");
            assert_eq!(done["created_count"], 50, "{done}");
        }
        for sql in [
            "SELECT count(*) AS n FROM contacts WHERE display_name LIKE 'Stopped Mid Way %'",
            "SELECT count(*) AS n FROM accounts WHERE display_name LIKE 'Stopped Mid Way %'",
        ] {
            assert_eq!(count(pool, sql).await, 50, "{sql}");
        }
    })
    .await;
}

/// Each use is on its own record. Only the untouched record in each import can go.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn undo_keeps_tagged_linked_and_group_member_records() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        for kind in ["contact", "account"] {
            let (csv, mapping, kept) = if kind == "contact" {
                ("Name,Email\nTagged,t@example.test\nLinked,l@example.test\nMember,m@example.test\nUnused,u@example.test\n",
                 json!({"display_name":"Name", "email":"Email"}), 3)
            } else {
                ("Name\nTagged\nLinked\nUnused\n", json!({"display_name":"Name"}), 2)
            };
            let imported: Value = request.post(&format!("/api/{kind}-imports"))
                .json(&json!({"csv":csv, "mapping":mapping, "source_note":"Test", "obtained_on":"2026-01-01"}))
                .await.json();
            assert_eq!(imported["created_count"], kept + 1, "{imported}");
            let pid = imported["pid"].as_str().unwrap();
            let ids: Value = sqlx::query_scalar("SELECT created_pids FROM record_imports WHERE pid = $1::uuid")
                .bind(pid).fetch_one(pool).await.unwrap();
            let record = |i: usize| format!("/api/{kind}s/{}", ids[i].as_str().unwrap());
            request.put(&format!("{}/tags", record(0))).json(&json!({"tags":["vip"]})).await.assert_status_ok();
            request.post(&format!("{}/external-links", record(1)))
                .json(&json!({"system":"hubspot", "url":"https://app.hubspot.com/contacts/1/record/0-2/2"}))
                .await.assert_status_ok();
            if kind == "contact" {
                let group: Value = request.post("/api/groups").json(&json!({"name":"Roster", "purpose":"Test"})).await.json();
                request.post(&format!("/api/groups/{}/members", group["pid"].as_str().unwrap()))
                    .json(&json!({"contact_pid":ids[2]})).await.assert_status_ok();
            }
            let result: Value = request.post(&format!("/api/{kind}-imports/{pid}/undo")).await.json();
            assert_eq!(result, json!({"kept":kept, "removed":1}), "{kind}");
            for i in 0..kept {
                request.get(&record(i)).await.assert_status_ok();
            }
            request.get(&record(kept)).await.assert_status(axum::http::StatusCode::NOT_FOUND);
        }
    }).await;
}

/// C-05. Concurrent lookups overlap (peak >= 2) while still keeping the first row for a shared reference.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn slow_import_lookups_overlap_but_keep_the_first_row_for_a_shared_reference() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use tokio::sync::{Barrier, Notify};
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(Barrier::new(2));
    let second_done = Arc::new(Notify::new());
    let high = peak.clone();
    let shared = uuid::Uuid::new_v4();
    let lookup = move |axum::Json(body): axum::Json<Value>| {
        let (active, high, barrier, second_done) = (
            active.clone(),
            high.clone(),
            barrier.clone(),
            second_done.clone(),
        );
        async move {
            high.fetch_max(active.fetch_add(1, SeqCst) + 1, SeqCst);
            let name = body["name"].as_str().unwrap();
            if name == "First" {
                barrier.wait().await;
                second_done.notified().await;
            } else if name == "Second" {
                barrier.wait().await;
                second_done.notify_one();
            }
            active.fetch_sub(1, SeqCst);
            let pid = if matches!(name, "First" | "Second") {
                shared
            } else {
                uuid::Uuid::new_v4()
            };
            axum::Json(json!({"pid":pid}))
        }
    };
    let router = axum::Router::new()
        .route("/api/persons", axum::routing::post(lookup.clone()))
        .route("/api/organizations", axum::routing::post(lookup));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let mut env = crate::scoped_env::ScopedEnv::default();
    env.set("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL", &url);
    env.set(
        "CONTACT_RELATIONSHIP_MANAGEMENT_ORGANIZATION_SERVICE_URL",
        &url,
    );
    let _scope = scoped(|s| s.upstream_mode = Mode::Http);
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let mut contacts = String::from("Name,Email\nFirst,a@example.test\nSecond,b@example.test\n");
        for i in 2..500 {
            writeln!(contacts, "Contact {i},user{i}@example.test").unwrap();
        }
        for (kind, csv, mapping, count) in [
            ("contact", contacts.as_str(), json!({"display_name":"Name","email":"Email"}), 499),
            ("account", "Name\nFirst\nSecond\nThird\n", json!({"display_name":"Name"}), 2),
        ] {
            peak.store(0, SeqCst);
            let done: Value = request.post(&format!("/api/{kind}-imports"))
                .json(&json!({"csv":csv,"mapping":mapping,"source_note":"Test","obtained_on":"2026-01-01"}))
                .await.json();
            assert_eq!(done["status"], "completed", "{done}");
            assert_eq!(done["created_count"], count, "{done}");
            assert_eq!(done["skipped_count"], 1);
            assert_eq!(done["failed_count"], 0);
            assert!((2..=8).contains(&peak.load(SeqCst)), "{kind}");
            let table = if kind == "contact" { "contacts" } else { "accounts" };
            let first: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT display_name FROM {table} ORDER BY id LIMIT 1"
            ))).fetch_one(pool).await.unwrap();
            assert_eq!(first, "First");
        }
    }).await;
    server.abort();
}
