//! A write the database refuses for a reason of its own is an error of the service (`5xx`), never
//! told to the caller as a name already taken (CRM-T427).

use axa_test::prelude::*;
use contact_relationship_management::{app::App, db};
use serde_json::{Value, json};
use serial_test::serial;

/// The tables of what can be replaced by name, with their paths and a body each accepts.
fn replaceable() -> [(&'static str, &'static str, Value); 6] {
    let hours = json!({ "mon": [{ "start": "09:00", "end": "17:00" }] });
    [
        ("tags", "/api/tags", json!({ "name": "vip" })),
        (
            "saved_views",
            "/api/views",
            json!({ "kind": "lead", "name": "Mine", "filter": {} }),
        ),
        (
            "email_templates",
            "/api/email-templates",
            json!({ "name": "Welcome", "subject": "Hello", "body": "Stop: {{unsubscribe_url}}" }),
        ),
        (
            "reports",
            "/api/reports",
            json!({ "name": "Leads by source", "spec": { "kind": "lead", "group_by": "source" } }),
        ),
        (
            "business_calendars",
            "/api/business-calendars",
            json!({ "name": "Office", "timezone": "UTC", "week": hours, "holidays": [] }),
        ),
        (
            "workflows",
            "/api/workflows",
            json!({ "name": "Greet", "trigger": "contact_created", "conditions": {},
                    "enabled": false,
                    "actions": [{ "type": "create_task", "summary": "Say hello" }] }),
        ),
    ]
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_rename_the_database_fails_is_not_a_name_already_taken() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        let mut made = Vec::new();
        for (table, path, body) in replaceable() {
            let answer = request.post(path).json(&body).await;
            assert_eq!(answer.status_code(), 200, "{path}: {}", answer.text());
            let pid = answer.json::<Value>()["pid"].as_str().unwrap().to_string();
            // Another of the same name is refused as taken, and so is a rename to it.
            let mut other = body.clone();
            other["name"] = json!("Another name");
            request.post(path).json(&other).await.assert_status_ok();
            let taken = request.put(&format!("{path}/{pid}")).json(&other).await;
            assert_eq!(taken.status_code(), 422, "{path}: {}", taken.text());
            assert!(taken.text().contains("already"), "{}", taken.text());
            made.push((table, path, pid, body));
        }
        let mut answers = Vec::new();
        for (table, path, pid, body) in made {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "CREATE OR REPLACE FUNCTION test_failure() RETURNS trigger LANGUAGE plpgsql AS \
                 $$ BEGIN RAISE EXCEPTION 'the disk is full' USING ERRCODE = '53100'; END $$; \
                 CREATE TRIGGER test_failure BEFORE UPDATE ON {table} \
                 FOR EACH ROW EXECUTE FUNCTION test_failure()"
            )))
            .execute(pool)
            .await
            .unwrap();
            let failed = request.put(&format!("{path}/{pid}")).json(&body).await;
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "DROP TRIGGER test_failure ON {table}; DROP FUNCTION test_failure()"
            )))
            .execute(pool)
            .await
            .unwrap();
            answers.push((path, failed.status_code().is_server_error(), failed.text()));
        }
        // Judged once every trigger is gone, so a failure leaves none behind.
        for (path, server_error, text) in answers {
            assert!(server_error, "{path}: {text}");
            assert!(
                !text.contains("already") && !text.contains("disk"),
                "{path}: {text}"
            );
        }
    })
    .await;
}
