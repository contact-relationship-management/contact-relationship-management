//! Tamper-evident audit chain (CRM-T31): audited writes extend a verified
//! chain; the append-only trigger refuses edits and deletes; and a chain
//! altered behind the trigger's back is reported at the altered row.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use serde_json::Value;
use serial_test::serial;

use super::seed_contact;

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn audit_chain_detects_tampering() {
    request::<App, _, _>(|request, ctx| async move {
        seed_contact!(&request, "Chain Subject One").await;
        seed_contact!(&request, "Chain Subject Two").await;

        let verdict: Value = request.get("/api/audits/verify").await.json();
        assert_eq!(verdict["ok"], true, "{verdict}");
        assert!(verdict["rows"].as_u64().unwrap() >= 2);
        assert!(verdict["head"].is_string());

        // The append-only trigger refuses edits and deletes.
        let edit = sqlx::raw_sql("UPDATE audit_logs SET action = 'tampered'")
            .execute(contact_relationship_management::db::pool(&ctx))
            .await;
        assert!(edit.is_err(), "audit edit must be refused");
        let delete = sqlx::raw_sql("DELETE FROM audit_logs")
            .execute(contact_relationship_management::db::pool(&ctx))
            .await;
        assert!(delete.is_err(), "audit delete must be refused");

        // Behind the trigger's back (an owner who disables it), the chain
        // still reveals the change.
        sqlx::raw_sql("ALTER TABLE audit_logs DISABLE TRIGGER audit_logs_append_only")
            .execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            "UPDATE audit_logs SET action = 'tampered' \
                 WHERE id = (SELECT min(id) FROM audit_logs)",
        ))
        .execute(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();
        sqlx::raw_sql("ALTER TABLE audit_logs ENABLE TRIGGER audit_logs_append_only")
            .execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        let broken: Value = request.get("/api/audits/verify").await.json();
        assert_eq!(broken["ok"], false, "{broken}");
        assert!(broken["first_break"]["id"].is_i64());
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn personal_data_reads_are_audited() {
    request::<App, _, _>(|request, _ctx| async move {
        let pid = seed_contact!(&request, "Read Audit Subject").await;
        request
            .get(&format!("/api/contacts/{pid}"))
            .await
            .assert_status_ok();
        request.get("/api/contacts").await.assert_status_ok();

        let trail: Value = request.get(&format!("/api/audits/{pid}")).await.json();
        let actions: Vec<&str> = trail
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["action"].as_str())
            .collect();
        assert!(actions.contains(&"contact_read"), "{actions:?}");

        let recent: Value = request.get("/api/audits/recent").await.json();
        let listed = recent
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["action"] == "contact_list_read");
        assert!(listed, "a list read writes one summary row");

        // Read audits join the chain rather than breaking it.
        let verdict: Value = request.get("/api/audits/verify").await.json();
        assert_eq!(verdict["ok"], true, "{verdict}");
    })
    .await;
}

/// What is held about a record beside its own row is audited when read (CRM-R104, CRM-T281):
/// its files, custom-field values, tags, outside links, merge history, and a group's roster.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn reads_of_what_hangs_off_a_record_are_audited() {
    request::<App, _, _>(|request, _ctx| async move {
        let pid = seed_contact!(&request, "Sub-read Subject").await;
        for part in [
            "attachments",
            "custom-fields",
            "tags",
            "external-links",
            "merges",
        ] {
            request
                .get(&format!("/api/contacts/{pid}/{part}"))
                .await
                .assert_status_ok();
        }
        let trail: Value = request.get(&format!("/api/audits/{pid}")).await.json();
        let rows = trail.as_array().unwrap();
        for action in [
            "attachment_list_read",
            "custom_fields_read",
            "tags_read",
            "external_links_read",
            "contact_merges_read",
        ] {
            let row = rows
                .iter()
                .find(|row| row["action"] == action)
                .unwrap_or_else(|| panic!("no {action} in {trail}"));
            assert_eq!(row["entity"], "contact", "{row}");
        }
        // A count, never the rows.
        let files = rows
            .iter()
            .find(|row| row["action"] == "attachment_list_read")
            .unwrap();
        assert_eq!(files["snapshot"], serde_json::json!({ "count": 0 }));

        let group: Value = request
            .post("/api/groups")
            .json(&serde_json::json!({ "name": "Audited group", "purpose": "A roster to read" }))
            .await
            .json();
        let group_pid = group["pid"].as_str().unwrap();
        request
            .post(&format!("/api/groups/{group_pid}/members"))
            .json(&serde_json::json!({ "contact_pid": pid }))
            .await
            .assert_status_ok();
        request
            .get(&format!("/api/groups/{group_pid}"))
            .await
            .assert_status_ok();
        let trail: Value = request
            .get(&format!("/api/audits/{group_pid}"))
            .await
            .json();
        let read = trail
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["action"] == "group_read")
            .unwrap_or_else(|| panic!("no group_read in {trail}"));
        assert_eq!(read["snapshot"], serde_json::json!({ "members": 1 }));

        // A read about one record that the middleware audits is written on that record.
        request
            .get(&format!("/api/contacts/{pid}/consents"))
            .await
            .assert_status_ok();
        let trail: Value = request.get(&format!("/api/audits/{pid}")).await.json();
        let read = trail
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["action"] == "consent_purposes_read")
            .unwrap_or_else(|| panic!("no consent_purposes_read in {trail}"));
        assert_eq!(read["entity"], "contact");
        assert_eq!(
            read["snapshot"],
            serde_json::json!({ "view": "/api/contacts/{pid}/consents" })
        );
        // A read that fails writes nothing: there is no such contact.
        let nobody = uuid::Uuid::from_u128(1);
        assert_eq!(
            request
                .get(&format!("/api/contacts/{nobody}/consents"))
                .await
                .status_code(),
            404
        );
        let none: Value = request.get(&format!("/api/audits/{nobody}")).await.json();
        assert_eq!(none.as_array().unwrap().len(), 0, "{none}");

        // A segment preview answers a sample of names.
        let segment: Value = request
            .post("/api/segments")
            .json(&serde_json::json!({ "name": "Audited segment", "filter": {} }))
            .await
            .json();
        let segment_pid = segment["pid"].as_str().unwrap();
        let preview: Value = request
            .get(&format!("/api/segments/{segment_pid}/preview"))
            .await
            .json();
        assert_eq!(preview["sample"][0], "Sub-read Subject", "{preview}");
        let trail: Value = request
            .get(&format!("/api/audits/{segment_pid}"))
            .await
            .json();
        let read = trail
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["action"] == "segment_preview_read")
            .unwrap_or_else(|| panic!("no segment_preview_read in {trail}"));
        assert_eq!(
            read["snapshot"],
            serde_json::json!({ "count": 1, "sampled": 1 })
        );

        let verdict: Value = request.get("/api/audits/verify").await.json();
        assert_eq!(verdict["ok"], true, "{verdict}");
    })
    .await;
}

/// Deal-list and insight reads are audited (CRM-T47 remainder).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn deal_and_insight_reads_are_audited() {
    request::<App, _, _>(|request, _ctx| async move {
        assert_eq!(request.get("/api/deals").await.status_code(), 200);
        assert_eq!(
            request.get("/api/insights/stale-deals").await.status_code(),
            200
        );
        let recent: Value = request.get("/api/audits/recent").await.json();
        let has = |action: &str| {
            recent
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["action"] == action)
        };
        assert!(has("deal_list_read"), "{recent}");
        assert!(has("insight_read"), "{recent}");
    })
    .await;
}

/// `GET /api/audits?owner=&since=` returns the entries whose snapshot names that owner, and no
/// one else's.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_owner_query_returns_only_that_owners_entries() {
    use contact_relationship_management::models::audit_logs::Model as Audit;
    request::<App, _, _>(|request, ctx| async move {
        let mine = format!("person:{}", uuid::Uuid::new_v4());
        let theirs = format!("person:{}", uuid::Uuid::new_v4());
        let pool = contact_relationship_management::db::pool(&ctx);
        let mut txn = pool.begin().await.unwrap();
        for (owner, action) in [(&mine, "mine"), (&theirs, "theirs"), (&mine, "mine-again")] {
            Audit::record_on(
                &mut txn,
                "contact",
                uuid::Uuid::new_v4(),
                action,
                Some("test"),
                Some(serde_json::json!({ "owner": owner })),
            )
            .await
            .unwrap();
        }
        txn.commit().await.unwrap();

        let found: Vec<Value> = request
            .get("/api/audits")
            .add_query_param("owner", &mine)
            .add_query_param("since", "2000-01-01T00:00:00Z")
            .await
            .json();
        let actions: Vec<&str> = found
            .iter()
            .map(|e| e["action"].as_str().unwrap())
            .collect();
        assert_eq!(actions.len(), 2, "{found:?}");
        assert!(actions.contains(&"mine") && actions.contains(&"mine-again"));
        assert!(
            found
                .iter()
                .all(|e| e["snapshot"]["owner"] == mine.as_str())
        );

        // Entries from before `since` are not returned.
        let none: Vec<Value> = request
            .get("/api/audits")
            .add_query_param("owner", &mine)
            .add_query_param("since", "2999-01-01T00:00:00Z")
            .await
            .json();
        assert!(none.is_empty(), "{none:?}");
    })
    .await;
}

/// CRM-T371: another owner's later entries do not hide this owner's.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_owner_query_filters_before_it_limits() {
    request::<App, _, _>(|request, ctx| async move {
        let mine = format!("person:{}", uuid::Uuid::new_v4());
        let theirs = format!("person:{}", uuid::Uuid::new_v4());
        // Unchained rows, written directly: only their owners and order matter here.
        for (owner, rows) in [(&mine, 1_i32), (&theirs, 2_000)] {
            sqlx::query(
                "INSERT INTO audit_logs (entity, entity_pid, action, actor, snapshot) \
                 SELECT 'contact', gen_random_uuid(), 'changed', 'test', \
                 jsonb_build_object('owner', $1::text) FROM generate_series(1, $2)",
            )
            .bind(owner)
            .bind(rows)
            .execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        }
        let found: Vec<Value> = request
            .get("/api/audits")
            .add_query_param("owner", &mine)
            .add_query_param("since", "2000-01-01T00:00:00Z")
            .await
            .json();
        assert_eq!(found.len(), 1, "{found:?}");
        // The page is still capped, at 200.
        let page: Vec<Value> = request
            .get("/api/audits")
            .add_query_param("owner", &theirs)
            .add_query_param("since", "2000-01-01T00:00:00Z")
            .await
            .json();
        assert_eq!(page.len(), 200);
    })
    .await;
}

/// `db truncate` empties the database whole, audit rows included: before, it stopped at the
/// append-only trigger with some tables already emptied.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn truncate_empties_a_database_that_holds_audit_rows() {
    request::<App, _, _>(|request, ctx| async move {
        seed_contact!(&request, "Truncate Me").await;
        let pool = contact_relationship_management::db::pool(&ctx);
        App::truncate(&ctx).await.expect("truncate succeeds");
        for table in ["contacts", "audit_logs"] {
            let left: i64 =
                sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
                    .fetch_one(pool)
                    .await
                    .unwrap();
            assert_eq!(left, 0, "{table}");
        }
    })
    .await;
}
