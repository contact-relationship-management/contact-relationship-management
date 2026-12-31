//! Lead import (CRM-R34): mapping, a bad row, duplicate advice, commit in batches, undo, no
//! consent, and the audit rows.

use std::fmt::Write as _;

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use serde_json::{Value, json};
use serial_test::serial;
use sqlx::Row as _;

use super::a_person;

async fn count(db: &sqlx::PgPool, sql: &str) -> i64 {
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_optional(db)
        .await
        .unwrap()
        .unwrap()
        .try_get("n")
        .unwrap()
}

const FILE: &str = "Full Name,E-mail,Organisation,Notes\n\
    Ada Lovelace,ada@engine.test,Analytical Engines,met at stand 4\n\
    \"Hopper, Grace\",grace@navy.test,US Navy,\n\
    ,nobody@x.test,,no name\n\
    Alan Turing,not-an-address,Bletchley,\n\
    Margaret Hamilton,margaret@apollo.test,MIT\n\
    Ada Lovelace,ada2@engine.test,Analytical Engines,again\n";

fn mapping() -> Value {
    json!({ "display_name": "Full Name", "email": "E-mail", "company": "Organisation" })
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_preview_maps_columns_reports_each_row_and_gives_duplicate_advice_only() {
    request::<App, _, _>(|request, ctx| async move {
        // Someone already known: a contact and an earlier lead.
        request
            .post("/api/contacts")
            .json(&json!({ "person_ref": a_person(), "display_name": "Grace Hopper" }))
            .await
            .assert_status_ok();
        request
            .post("/api/contacts")
            .json(&json!({
                "person_ref": a_person(), "display_name": "The Admiral",
                "given_name": "Grace", "family_name": "Hopper"
            }))
            .await
            .assert_status_ok();
        request
            .post("/api/leads")
            .json(&json!({ "display_name": "Alan Turing", "source": "web" }))
            .await
            .assert_status_ok();
        let leads_before = count(
            contact_relationship_management::db::pool(&ctx),
            "SELECT count(*) AS n FROM leads",
        )
        .await;

        // Step one: columns and a suggestion, no report.
        let first: Value = request
            .post("/api/lead-imports/preview")
            .json(&json!({ "csv": FILE }))
            .await
            .json();
        assert_eq!(
            first["columns"],
            json!(["Full Name", "E-mail", "Organisation", "Notes"])
        );
        assert_eq!(first["rows"], 6);
        assert_eq!(first["suggested_mapping"], mapping());
        assert!(first["report"].is_null());

        // Step two: the report.
        let second: Value = request
            .post("/api/lead-imports/preview")
            .json(&json!({ "csv": FILE, "mapping": mapping() }))
            .await
            .json();
        let report = second["report"].as_array().unwrap();
        assert_eq!(report.len(), 6);
        assert_eq!(report[0]["status"], "valid");
        assert_eq!(report[1]["name"], "Hopper, Grace");
        assert_eq!(report[2]["status"], "invalid");
        assert!(report[2]["reason"].as_str().unwrap().contains("no name"));
        assert_eq!(report[3]["status"], "invalid", "a bad address");
        assert!(report[3]["reason"].as_str().unwrap().contains("email"));
        assert_eq!(report[4]["status"], "invalid", "a short row");
        assert!(report[4]["reason"].as_str().unwrap().contains("columns"));
        assert_eq!(second["valid"], 3);
        assert_eq!(second["invalid"], 3);
        // Advice: the surname-first row matches the contact; the repeated name matches row 1.
        let grace = report[1]["likely_duplicates"].as_array().unwrap();
        for name in ["Grace Hopper", "The Admiral"] {
            assert!(
                grace
                    .iter()
                    .any(|d| d["kind"] == "contact" && d["name"] == name),
                "{grace:?}"
            );
        }
        let again = report[5]["likely_duplicates"].as_array().unwrap();
        assert!(
            again.iter().any(|d| d["kind"] == "row" && d["row"] == 1),
            "{again:?}"
        );
        // Nothing was saved.
        assert_eq!(
            count(
                contact_relationship_management::db::pool(&ctx),
                "SELECT count(*) AS n FROM leads"
            )
            .await,
            leads_before
        );

        // Refusals: no name column, an unknown column, an empty file.
        for body in [
            json!({ "csv": FILE, "mapping": { "email": "E-mail" } }),
            json!({ "csv": FILE, "mapping": { "display_name": "Nope" } }),
            json!({ "csv": "" }),
        ] {
            assert_eq!(
                request
                    .post("/api/lead-imports/preview")
                    .json(&body)
                    .await
                    .status_code(),
                422
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_commit_saves_valid_rows_without_consent_and_can_be_undone() {
    request::<App, _, _>(|request, ctx| async move {
        let today = contact_relationship_management::clock::now().date_utc().to_string();
        let body = |skip: bool| {
            json!({ "csv": FILE, "mapping": mapping(), "source_note": "Trade show 2026",
                    "obtained_on": today, "skip_likely_duplicates": skip })
        };
        // The source and the date are required, and the date is not in the future.
        for bad in [
            json!({ "csv": FILE, "mapping": mapping(), "obtained_on": today }),
            json!({ "csv": FILE, "mapping": mapping(), "source_note": "x", "obtained_on": "2999-01-01" }),
            json!({ "csv": FILE, "mapping": mapping(), "source_note": " ", "obtained_on": today }),
        ] {
            assert_eq!(
                request.post("/api/lead-imports").json(&bad).await.status_code(),
                422
            );
        }

        let done: Value = request.post("/api/lead-imports").json(&body(false)).await.json();
        assert_eq!(done["status"], "completed");
        assert_eq!(done["row_count"], 6);
        assert_eq!(done["invalid_count"], 3);
        assert_eq!(done["created_count"], 3);
        let import = done["pid"].as_str().unwrap().to_string();
        assert_eq!(
            count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM leads WHERE source = 'import' AND deleted_at IS NULL").await,
            3
        );
        // Domains only: no address, no contact, no consent of any kind.
        assert_eq!(
            count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM leads WHERE source = 'import' AND email IS NOT NULL").await,
            0
        );
        assert_eq!(
            count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM leads WHERE source = 'import' AND email_domain = 'engine.test'").await,
            2
        );
        assert_eq!(
            count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM leads WHERE source = 'import' AND contact_pid IS NOT NULL").await,
            0
        );
        assert_eq!(
            count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM consent_events WHERE source ILIKE '%import%'").await,
            0
        );

        // The audit rows: committed (with the source and date, no names), one per lead.
        let committed = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT snapshot::text AS s FROM audit_logs WHERE entity_pid = '{import}' AND action = 'lead_import_committed'"))).fetch_optional(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap()
            .expect("an audit row");
        let snapshot: String = committed.try_get("s").unwrap();
        assert!(snapshot.contains("Trade show 2026") && snapshot.contains(&today));
        assert!(!snapshot.contains("Lovelace") && !snapshot.contains("engine.test"));
        let chain: Value = request.get("/api/audits/verify").await.json();
        assert_eq!(chain["ok"], true, "{chain}");

        // The record is listed and readable.
        let listed: Vec<Value> = request.get("/api/lead-imports").await.json();
        assert!(listed.iter().any(|r| r["pid"] == import.as_str()));
        let one: Value = request.get(&format!("/api/lead-imports/{import}")).await.json();
        assert_eq!(one["source_note"], "Trade show 2026");

        // One lead has been worked; undo removes the others and keeps that one.
        let kept: String = sqlx::query("SELECT pid::text AS p FROM leads WHERE source = 'import' ORDER BY id LIMIT 1").fetch_optional(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap()
            .unwrap()
            .try_get("p")
            .unwrap();
        request
            .post("/api/activities")
            .json(&json!({ "subject_kind": "lead", "subject_pid": kept, "kind": "call", "summary": "rang" }))
            .await
            .assert_status_ok();
        let undone: Value = request
            .post(&format!("/api/lead-imports/{import}/undo"))
            .await
            .json();
        assert_eq!(undone, json!({ "removed": 2, "kept": 1 }));
        assert_eq!(
            count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM leads WHERE source = 'import' AND deleted_at IS NULL").await,
            1
        );
        let again = request.post(&format!("/api/lead-imports/{import}/undo")).await;
        assert_eq!(again.status_code(), 422, "undone once");
        let one: Value = request.get(&format!("/api/lead-imports/{import}")).await.json();
        assert_eq!(one["status"], "undone");
        assert_eq!(one["undone_count"], 2);
        assert_eq!(
            count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM audit_logs WHERE action = 'import_undone'").await,
            2
        );
        request
            .post(&format!("/api/lead-imports/{}/undo", uuid::Uuid::new_v4()))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn likely_duplicates_can_be_left_out_and_a_long_file_goes_in_batches() {
    request::<App, _, _>(|request, ctx| async move {
        let today = contact_relationship_management::clock::now()
            .date_utc()
            .to_string();
        let skipped: Value = request
            .post("/api/lead-imports")
            .json(
                &json!({ "csv": FILE, "mapping": mapping(), "source_note": "again",
                           "obtained_on": today, "skip_likely_duplicates": true }),
            )
            .await
            .json();
        // Row 6 repeats row 1, so it is left out; the others have no advice.
        assert_eq!(skipped["skipped_count"], 1);
        assert_eq!(skipped["created_count"], 2);

        // 250 rows are saved in three batches and all are recorded for undo.
        let mut csv = String::from("Name\n");
        for n in 0..250 {
            csv.push_str(&format!("Batch Person{n:03} Zxq{n}\n"));
        }
        let big: Value = request
            .post("/api/lead-imports")
            .json(&json!({ "csv": csv, "mapping": { "display_name": "Name" },
                           "source_note": "big", "obtained_on": today }))
            .await
            .json();
        assert_eq!(big["created_count"], 250);
        let undone: Value = request
            .post(&format!(
                "/api/lead-imports/{}/undo",
                big["pid"].as_str().unwrap()
            ))
            .await
            .json();
        assert_eq!(undone["removed"], 250);
        let too_many = format!("Name\n{}", "x y\n".repeat(501));
        assert_eq!(
            request
                .post("/api/lead-imports/preview")
                .json(&json!({ "csv": too_many }))
                .await
                .status_code(),
            422
        );
        assert!(
            count(
                contact_relationship_management::db::pool(&ctx),
                "SELECT count(*) AS n FROM lead_imports"
            )
            .await
                >= 2
        );
    })
    .await;
}

/// CRM-T331: a preview looks through 50,000 contacts: the last of them is found and nothing is said to
/// be left out; one contact past them is not found, and every preview says the search was limited.
/// The contact's own duplicate search is complete at its pool of 5,000 others.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_search_cut_off_by_the_pool_says_so() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let fill = |from: i32, to: i32| {
            sqlx::query(
                "INSERT INTO contacts (pid, person_ref, display_name, status, preferred_channel, \
                 marketing_consent) SELECT gen_random_uuid(), 'person:' || gen_random_uuid(), \
                 'Filler' || n, 'active', 'email', 'unknown' FROM generate_series($1, $2) n",
            )
            .bind(from)
            .bind(to)
            .execute(pool)
        };
        let add = |name: &'static str| {
            request
                .post("/api/contacts")
                .json(&json!({ "person_ref": a_person(), "display_name": name }))
        };
        let preview = |name: &'static str| {
            request
                .post("/api/lead-imports/preview")
                .json(&json!({ "csv": format!("Full Name\n{name}\n"), "mapping": { "display_name": "Full Name" } }))
        };
        let first: Value = add("Katherine Johnson").await.json();
        fill(1, 5000).await.unwrap();
        let own: Value = request
            .get(&format!("/api/contacts/{}/duplicates", first["pid"].as_str().unwrap()))
            .await
            .json();
        assert_eq!(own["truncated"], false, "5000 others is the pool: {own}");

        fill(5001, 49_998).await.unwrap();
        add("Dorothy Vaughan").await.assert_status_ok();
        let within: Value = preview("Dorothy Vaughan").await.json();
        assert_eq!(within["likely_duplicates"], 1, "the 50,000th: {within}");
        assert_eq!(within["duplicates_partial"], false, "{within}");

        add("Mary Jackson").await.assert_status_ok();
        let beyond: Value = preview("Mary Jackson").await.json();
        assert_eq!(beyond["likely_duplicates"], 0, "the known limit: {beyond}");
        assert_eq!(beyond["duplicates_partial"], true, "{beyond}");
        let contacts: Value = request
            .post("/api/contact-imports/preview")
            .json(&json!({
                "csv": "Name,Email\nMary Jackson,m@x.test\n",
                "mapping": { "display_name": "Name", "email": "Email" }
            }))
            .await
            .json();
        assert_eq!(contacts["duplicates_partial"], true, "{contacts}");
    })
    .await;
}

/// The undo and a note on one of its leads take turns (CRM-T411): a note being written makes the
/// undo wait and keep the lead, and a note written while the undo is removing the lead waits for it
/// and is refused (`404`).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_note_and_an_undo_on_one_lead_take_turns() {
    request::<App, _, _>(|request, ctx| async move {
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let import_one = |name: &'static str| {
            let request = &request;
            async move {
                let done: Value = request
                    .post("/api/lead-imports")
                    .json(&json!({ "csv": format!("Full Name,E-mail,Organisation\n{name},,\n"),
                                   "mapping": mapping(), "source_note": "Show", "obtained_on": "2026-10-01" }))
                    .await
                    .json();
                assert_eq!(done["created_count"], 1, "{done}");
                done["pid"].as_str().unwrap().to_string()
            }
        };
        let lead_named = |name: &'static str| {
            let pool = contact_relationship_management::db::pool(&ctx).clone();
            async move {
                sqlx::query("SELECT pid::text AS p FROM leads WHERE display_name = $1")
                    .bind(name)
                    .fetch_one(&pool)
                    .await
                    .unwrap()
                    .try_get::<String, _>("p")
                    .unwrap()
            }
        };

        // A note under way on a second connection: the undo waits for it and keeps the lead.
        let import = import_one("Race Kept").await;
        let lead = lead_named("Race Kept").await;
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        let mut write = other.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM leads WHERE pid = $1::uuid AND deleted_at IS NULL FOR KEY SHARE")
            .bind(&lead)
            .execute(&mut *write)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO activities (pid, subject_kind, subject_pid, kind, occurred_at, summary) \
             VALUES (gen_random_uuid(), 'lead', $1::uuid, 'note', now(), 'Called during the undo')",
        )
        .bind(&lead)
        .execute(&mut *write)
        .await
        .unwrap();
        let undo = async { request.post(&format!("/api/lead-imports/{import}/undo")).await };
        let (undone, ()) = tokio::join!(undo, super::commit_once_blocked(&other, write));
        let undone: Value = undone.json();
        assert_eq!(undone, json!({ "removed": 0, "kept": 1 }));

        // The undo under way on a second connection: the note waits for it and is refused.
        let _ = import_one("Race Gone").await;
        let lead = lead_named("Race Gone").await;
        let mut removal = other.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM leads WHERE pid = $1::uuid FOR UPDATE")
            .bind(&lead)
            .execute(&mut *removal)
            .await
            .unwrap();
        sqlx::query("UPDATE leads SET deleted_at = now() WHERE pid = $1::uuid")
            .bind(&lead)
            .execute(&mut *removal)
            .await
            .unwrap();
        let note = async {
            request
                .post("/api/activities")
                .json(&json!({ "subject_kind": "lead", "subject_pid": lead, "kind": "note", "summary": "Too late" }))
                .await
        };
        let (answer, ()) = tokio::join!(note, super::commit_once_blocked(&other, removal));
        answer.assert_status(axum::http::StatusCode::NOT_FOUND);
        let kept = count(
            contact_relationship_management::db::pool(&ctx),
            "SELECT count(*) AS n FROM activities WHERE summary IS NOT NULL AND subject_kind = 'lead' \
             AND subject_pid IN (SELECT pid FROM leads WHERE deleted_at IS NOT NULL)",
        )
        .await;
        assert_eq!(kept, 0, "no note on a removed lead");
    })
    .await;
}

/// CRM-T331: the lead pool (the newest 2,000) and the per-row limit (200 candidates sharing a word of
/// the name) each say so when they cut the search off, and only then.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_lead_pool_and_the_per_row_limit_say_when_they_cut_off() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let preview = |name: &'static str| {
            request
                .post("/api/lead-imports/preview")
                .json(&json!({ "csv": format!("Full Name\n{name}\n"), "mapping": { "display_name": "Full Name" } }))
        };
        let leads = |from: i32, to: i32| {
            sqlx::query(
                "INSERT INTO leads (pid, source, display_name, status) \
                 SELECT gen_random_uuid(), 'import', 'Filler' || n, 'new' FROM generate_series($1, $2) n",
            )
            .bind(from)
            .bind(to)
            .execute(pool)
        };
        // The oldest lead, then 49,999 newer: all are looked through, so she is found.
        sqlx::query(
            "INSERT INTO leads (pid, source, display_name, status) \
             VALUES (gen_random_uuid(), 'import', 'Mary Jackson', 'new')",
        )
        .execute(pool)
        .await
        .unwrap();
        leads(1, 49_999).await.unwrap();
        let within: Value = preview("Mary Jackson").await.json();
        assert_eq!(within["duplicates_partial"], false, "{within}");
        assert_eq!(within["likely_duplicates"], 1, "{within}");
        // One more, newer: the oldest is past the limit, and the preview says it was cut off.
        leads(50_000, 50_000).await.unwrap();
        let beyond: Value = preview("Mary Jackson").await.json();
        assert_eq!(beyond["likely_duplicates"], 0, "the known limit: {beyond}");
        assert_eq!(beyond["duplicates_partial"], true, "{beyond}");

        // The per-row limit, on contacts, well inside their pool: 200 sharing a word is complete,
        // 201 is not.
        sqlx::query("DELETE FROM leads").execute(pool).await.unwrap();
        let contacts = |from: i32, to: i32| {
            sqlx::query(
                "INSERT INTO contacts (pid, person_ref, display_name, status, preferred_channel, \
                 marketing_consent) SELECT gen_random_uuid(), 'person:' || gen_random_uuid(), \
                 'Hopper ' || n, 'active', 'email', 'unknown' FROM generate_series($1, $2) n",
            )
            .bind(from)
            .bind(to)
            .execute(pool)
        };
        contacts(1, 200).await.unwrap();
        let full: Value = preview("Grace Hopper").await.json();
        assert_eq!(full["duplicates_partial"], false, "{full}");
        contacts(201, 201).await.unwrap();
        let cut: Value = preview("Grace Hopper").await.json();
        assert_eq!(cut["duplicates_partial"], true, "{cut}");
        // Someone sharing both words is compared before the 201 sharing one, though added last.
        request
            .post("/api/contacts")
            .json(&json!({ "person_ref": a_person(), "display_name": "Grace Hopper" }))
            .await
            .assert_status_ok();
        let both: Value = preview("Grace Hopper").await.json();
        assert_eq!(both["report"][0]["likely_duplicates"][0]["name"], "Grace Hopper", "{both}");
    })
    .await;
}

/// CRM-T331: the time a 500-row preview takes with every pool full (5,001 contacts, 2,001 leads), in
/// process against PostgreSQL, for `BENCHMARKS.md`. It checks what the preview answers and prints
/// the times; it asserts none, as a time depends on the machine. Common names: 30 given names and
/// 30 family names, so each word is shared by about 170 contacts and 70 leads, and a row's two words
/// together already reach the 200-candidate cap. Worst case: every row shares one word with half the
/// contacts, so each row is compared with the cap on a single word.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_full_size_preview_is_timed() {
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
             ({given})[1 + n % 30] || ' ' || ({family})[1 + (n / 30) % 30], 'active', 'email', 'unknown' \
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
        let common: String = (0..500)
            .map(|i| format!("{} {}\n", givens[i % 10], families[(i / 10) % 10]))
            .collect();
        sqlx::query("UPDATE contacts SET display_name = display_name || ' Worst' WHERE id % 2 = 0")
            .execute(pool)
            .await
            .unwrap();
        let worst: String = (0..500).map(|i| format!("Worst Case{i}\n")).collect();
        // Every row a name of its own, so each costs a lookup past the pools.
        let different: String = (0..500)
            .map(|i| {
                format!(
                    "{}{} {}{}\n",
                    givens[i % 10],
                    ["", "n", "lyn", "bel", "ric"][i / 100],
                    families[(i / 10) % 10],
                    ["", "s", "ton", "ley", "man"][i / 100]
                )
            })
            .collect();
        for (label, rows, more) in [
            ("common names", common, 0),
            ("worst case", worst, 0),
            ("500 different names, 20,000 contacts and 10,000 leads", different, 1),
        ] {
            if more == 1 {
                sqlx::query(sqlx::AssertSqlSafe(format!(
                    "INSERT INTO contacts (pid, person_ref, display_name, status, preferred_channel, marketing_consent) \
                     SELECT gen_random_uuid(), 'person:' || gen_random_uuid(), \
                     ({given})[1 + n % 30] || ' ' || ({family})[1 + (n / 30) % 30], 'active', 'email', 'unknown' \
                     FROM generate_series(1, 14999) n"
                )))
                .execute(pool)
                .await
                .unwrap();
                sqlx::query(sqlx::AssertSqlSafe(format!(
                    "INSERT INTO leads (pid, source, display_name, status) SELECT gen_random_uuid(), 'import', \
                     ({given})[1 + (n * 7) % 30] || ' ' || ({family})[1 + n % 30], 'new' \
                     FROM generate_series(1, 7999) n"
                )))
                .execute(pool)
                .await
                .unwrap();
            }
            let csv = format!("Full Name\n{rows}");
            let mut times = Vec::new();
            for _ in 0..5 {
                let started = std::time::Instant::now();
                let answer: Value = request
                    .post("/api/lead-imports/preview")
                    .json(&json!({ "csv": csv, "mapping": { "display_name": "Full Name" } }))
                    .await
                    .json();
                times.push(started.elapsed().as_millis());
                assert_eq!(answer["rows"], 500, "{label}");
                assert_eq!(answer["duplicates_partial"], true, "some word is shared by more than 200");
            }
            times.sort_unstable();
            println!("preview of 500 rows, {label}: ms {times:?} (median {})", times[2]);
        }
    })
    .await;
}

/// CRM-T427: an import undone while it runs stops at its next batch and stays undone; without this it
/// went on adding leads that no undo could then remove, and ended `completed`.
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
             CREATE OR REPLACE TRIGGER test_undo BEFORE UPDATE OF lead_pids ON lead_imports \
             FOR EACH ROW EXECUTE FUNCTION test_undo()",
        )
        .execute(pool)
        .await
        .unwrap();
        let mut file = String::from("Full Name,E-mail,Organisation\n");
        for n in 0..250 {
            writeln!(file, "Undone Mid Way {n},,").unwrap();
        }
        let answer = request
            .post("/api/lead-imports")
            .json(
                &json!({ "csv": file, "mapping": mapping(), "source_note": "Show",
                           "obtained_on": "2026-10-01" }),
            )
            .await;
        sqlx::raw_sql("DROP TRIGGER test_undo ON lead_imports; DROP FUNCTION test_undo()")
            .execute(pool)
            .await
            .unwrap();
        assert_eq!(answer.status_code(), 200, "{}", answer.text());
        let done: Value = answer.json();
        assert_eq!(done["status"], "undone", "{done}");
        assert_eq!(done["created_count"], 100, "{done}");
        let made = count(
            pool,
            "SELECT count(*) AS n FROM leads WHERE display_name LIKE 'Undone Mid Way %'",
        )
        .await;
        assert_eq!(made, 100, "one batch, and none after the undo");
        let audited = count(
            pool,
            "SELECT count(*) AS n FROM audit_logs WHERE action = 'lead_import_stopped'",
        )
        .await;
        assert_eq!(audited, 1);
    })
    .await;
}

/// CRM-T506: an undo keeps a lead that holds anything of its own, and the retention sweep removes
/// what is attached to the rows it removes.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_undo_keeps_a_lead_with_things_of_its_own_and_the_sweep_leaves_nothing_behind() {
    let dir = std::env::temp_dir().join(format!("crm-lead-undo-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.to_string_lossy().to_string();
    let _scope = crate::scoped_auth::scoped(|s| s.attachment_dir = Some(path));
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let done: Value = request
            .post("/api/lead-imports")
            .json(&json!({
                "csv": "Full Name\nHas File\nHas Value\nHas Tag\nHas Link\nHas Nothing\n",
                "mapping": { "display_name": "Full Name" },
                "source_note": "Show", "obtained_on": "2026-10-01",
            }))
            .await
            .json();
        assert_eq!(done["created_count"], 5, "{done}");
        let import = done["pid"].as_str().unwrap().to_string();
        let lead = async |name: &str| -> String {
            sqlx::query_scalar("SELECT pid::text FROM leads WHERE display_name = $1")
                .bind(name)
                .fetch_one(pool)
                .await
                .unwrap()
        };
        let with_file = lead("Has File").await;
        let with_value = lead("Has Value").await;
        let with_tag = lead("Has Tag").await;
        let with_link = lead("Has Link").await;
        request
            .post(&format!("/api/leads/{with_file}/attachments?name=a.txt"))
            .content_type("application/octet-stream")
            .bytes(b"notes".to_vec().into())
            .await
            .assert_status_ok();
        request
            .post("/api/custom-fields")
            .json(
                &json!({ "entity": "lead", "key": "stand", "label": "Stand", "kind": "text",
                           "sensitivity": "personal" }),
            )
            .await
            .assert_status_ok();
        request
            .put(&format!("/api/leads/{with_value}/custom-fields"))
            .json(&json!({ "values": { "stand": "4" } }))
            .await
            .assert_status_ok();
        request
            .put(&format!("/api/leads/{with_tag}/tags"))
            .json(&json!({ "tags": ["warm"] }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/leads/{with_link}/external-links"))
            .json(&json!({ "system": "other", "url": "https://example.test/lead/1" }))
            .await
            .assert_status_ok();

        let undone: Value = request
            .post(&format!("/api/lead-imports/{import}/undo"))
            .await
            .json();
        assert_eq!(undone, json!({ "removed": 1, "kept": 4 }));

        // Once those leads are deleted and past the horizon, nothing of theirs is left.
        sqlx::query("UPDATE leads SET deleted_at = now() - interval '400 days'")
            .execute(pool)
            .await
            .unwrap();
        let swept: Value = request.post("/api/retention/sweep").await.json();
        assert_eq!(swept["deleted"]["leads"], 5, "{swept}");
        for table in [
            "attachments",
            "custom_field_values",
            "taggings",
            "external_links",
            "attachment_removals",
        ] {
            let left = count(pool, &format!("SELECT count(*) AS n FROM {table}")).await;
            assert_eq!(left, 0, "{table}: {swept}");
        }
        for table in [
            "attachments",
            "custom_field_values",
            "taggings",
            "external_links",
        ] {
            assert_eq!(swept["deleted"][table], 1, "{table}: {swept}");
        }
        // Rows left by a sweep made before this are removed by the next one.
        sqlx::query(
            "INSERT INTO taggings (tag_pid, subject_kind, subject_pid) \
             SELECT pid, 'lead', gen_random_uuid() FROM tags LIMIT 1",
        )
        .execute(pool)
        .await
        .unwrap();
        let again: Value = request.post("/api/retention/sweep").await.json();
        assert_eq!(again["deleted"]["taggings"], 1, "{again}");
    })
    .await;
    let files = std::fs::read_dir(&dir).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter(|e| e.path().is_file())
            .count()
    });
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(files, 0, "no file left on disk");
}
