//! Typed custom fields (CRM-R41): declaring them, values checked against their kind, the
//! sensitivity that decides sealing, subject access and erasure, and key rotation.

use axa_test::prelude::*;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use contact_relationship_management::app::App;
use contact_relationship_management::crypto::{self, Keyring};
use contact_relationship_management::db;
use contact_relationship_management::tasks::rotate_field_keys::rotate;
use serde_json::{Value, json};
use serial_test::serial;
use sqlx::Row as _;

use super::seed_contact;

async fn texts(db: &sqlx::PgPool, sql: &str) -> Vec<String> {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_string()))
        .fetch_all(db)
        .await
        .unwrap()
        .iter()
        .map(|row| row.try_get::<String, _>("v").unwrap())
        .collect()
}

macro_rules! define {
    ($request:expr, $entity:expr, $key:expr, $kind:expr, $sensitivity:expr) => {
        define!($request, $entity, $key, $kind, $sensitivity, json!([]))
    };
    ($request:expr, $entity:expr, $key:expr, $kind:expr, $sensitivity:expr, $choices:expr) => {{
        let answer = $request
            .post("/api/custom-fields")
            .json(&json!({ "entity": $entity, "key": $key, "label": $key, "kind": $kind,
                           "sensitivity": $sensitivity, "choices": $choices }))
            .await;
        answer.assert_status_ok();
        answer.json::<Value>()["pid"].as_str().unwrap().to_string()
    }};
}

/// An unknown `entity` is invalid input, not an entity with no fields.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_unknown_entity_filter_is_refused() {
    request::<App, _, _>(|request, _ctx| async move {
        for bad in ["bogus", "", "Contact"] {
            let refused = request
                .get(&format!("/api/custom-fields?entity={bad}"))
                .await;
            refused.assert_status_unprocessable_entity();
            assert!(refused.text().contains("entity"), "{}", refused.text());
        }
        for good in [
            "",
            "?entity=contact",
            "?entity=account",
            "?entity=lead",
            "?entity=deal",
        ] {
            request
                .get(&format!("/api/custom-fields{good}"))
                .await
                .assert_status_ok();
        }
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn fields_are_declared_and_values_are_checked_against_their_kind() {
    request::<App, _, _>(|request, _ctx| async move {
        define!(&request, "contact", "notes", "text", "business");
        define!(&request, "contact", "seats", "number", "business");
        define!(&request, "contact", "renews_on", "date", "business");
        define!(&request, "contact", "tier", "choice", "business", json!(["gold", "silver"]));
        let contact = seed_contact!(&request, "Custom Subject").await;
        let url = format!("/api/contacts/{contact}/custom-fields");

        let listed: Vec<Value> = request.get("/api/custom-fields?entity=contact").await.json();
        assert_eq!(listed.len(), 4);

        let set: Vec<Value> = request
            .put(&url)
            .json(&json!({ "values": { "notes": "Likes calls", "seats": 12.5,
                                        "renews_on": "2026-12-01", "tier": "gold" } }))
            .await
            .json();
        let by = |key: &str| set.iter().find(|v| v["key"] == key).unwrap()["value"].clone();
        assert_eq!(by("notes"), "Likes calls");
        assert_eq!(by("seats"), json!(12.5));
        assert_eq!(by("renews_on"), "2026-12-01");
        assert_eq!(by("tier"), "gold");

        // Each wrong value is refused and names its field.
        for (key, value) in [
            ("seats", json!("many")),
            ("renews_on", json!("1 Dec")),
            ("tier", json!("bronze")),
            ("notes", json!(5)),
            ("nonsense", json!("x")),
        ] {
            let r = request.put(&url).json(&json!({ "values": { key: value } })).await;
            r.assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
            let body: Value = r.json();
            assert_eq!(body["errors"][0]["pointer"], format!("/{key}"), "{body}");
        }
        let after: Vec<Value> = request.get(&url).await.json();
        assert_eq!(
            after.iter().find(|v| v["key"] == "notes").unwrap()["value"],
            "Likes calls"
        );

        // null clears.
        let cleared: Vec<Value> = request
            .put(&url)
            .json(&json!({ "values": { "seats": null } }))
            .await
            .json();
        assert_eq!(
            cleared.iter().find(|v| v["key"] == "seats").unwrap()["value"],
            Value::Null
        );

        // Refused fields: a repeated key, a bad key, choices on a text field, an empty change.
        for body in [
            json!({ "entity": "contact", "key": "notes", "label": "x", "kind": "text", "sensitivity": "business" }),
            json!({ "entity": "contact", "key": "Bad Key", "label": "x", "kind": "text", "sensitivity": "business" }),
            json!({ "entity": "contact", "key": "plain", "label": "x", "kind": "text", "sensitivity": "business", "choices": ["a"] }),
            json!({ "entity": "contact", "key": "secretive", "label": "x", "kind": "text", "sensitivity": "secret" }),
        ] {
            request
                .post("/api/custom-fields")
                .json(&body)
                .await
                .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        }
        request
            .put(&url)
            .json(&json!({ "values": {} }))
            .await
            .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        request
            .get(&format!("/api/contacts/{}/custom-fields", uuid::Uuid::new_v4()))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn every_kind_of_record_can_carry_fields_and_deleting_a_field_deletes_its_values() {
    request::<App, _, _>(|request, ctx| async move {
        let account: Value = request
            .post("/api/accounts")
            .json(
                &json!({ "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                           "display_name": "Field Org" }),
            )
            .await
            .json();
        let account = account["pid"].as_str().unwrap().to_string();
        let field = define!(&request, "account", "region", "text", "business");
        request
            .put(&format!("/api/accounts/{account}/custom-fields"))
            .json(&json!({ "values": { "region": "North" } }))
            .await
            .assert_status_ok();
        // A field of another kind of record is not a field of this one.
        define!(&request, "contact", "region", "text", "business");
        let contact = seed_contact!(&request, "Other Kind").await;
        request
            .put(&format!("/api/contacts/{contact}/custom-fields"))
            .json(&json!({ "values": { "region": "South" } }))
            .await
            .assert_status_ok();
        let on_account: Vec<Value> = request
            .get(&format!("/api/accounts/{account}/custom-fields"))
            .await
            .json();
        assert_eq!(on_account.len(), 1);
        assert_eq!(on_account[0]["value"], "North");

        request
            .delete(&format!("/api/custom-fields/{field}"))
            .await
            .assert_status_ok();
        let left = texts(
            contact_relationship_management::db::pool(&ctx),
            "SELECT count(*)::text AS v FROM custom_field_values",
        )
        .await;
        assert_eq!(left, ["1"], "only the contact's value remains");
        assert!(
            request
                .get(&format!("/api/accounts/{account}/custom-fields"))
                .await
                .json::<Vec<Value>>()
                .is_empty()
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_choice_in_use_cannot_be_removed() {
    request::<App, _, _>(|request, ctx| async move {
        let field = define!(
            &request,
            "contact",
            "stage",
            "choice",
            "business",
            json!(["a", "b"])
        );
        let contact = seed_contact!(&request, "Choice Subject").await;
        request
            .put(&format!("/api/contacts/{contact}/custom-fields"))
            .json(&json!({ "values": { "stage": "a" } }))
            .await
            .assert_status_ok();
        let put = |choices: Value| {
            let request = &request;
            let url = format!("/api/custom-fields/{field}");
            async move {
                request
                    .put(&url)
                    .json(&json!({ "label": "Stage", "choices": choices, "position": 0 }))
                    .await
                    .status_code()
            }
        };
        assert_eq!(put(json!(["b"])).await, 409);
        assert_eq!(put(json!(["a", "c"])).await, 200);

        // A value written while a change to the choices is under way is checked against the
        // choices that change leaves: here the change takes `c` away, and the write of `c`, which
        // began before the change committed, is refused rather than stored.
        // The app's test pool has one connection, so the change runs on a second one.
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        let mut change = other.begin().await.unwrap();
        sqlx::query("UPDATE custom_field_defs SET choices = '[\"a\"]' WHERE pid = $1::uuid")
            .bind(&field)
            .execute(&mut *change)
            .await
            .unwrap();
        let write = async {
            request
                .put(&format!("/api/contacts/{contact}/custom-fields"))
                .json(&json!({ "values": { "stage": "c" } }))
                .await
                .status_code()
        };
        let commit = super::commit_once_blocked(&other, change);
        let (status, ()) = tokio::join!(write, commit);
        assert_eq!(status, 422, "the write saw the choices before the change");
        let stored = texts(
            db::pool(&ctx),
            &format!(
                "SELECT value AS v FROM custom_field_values WHERE field_pid = '{field}'::uuid"
            ),
        )
        .await;
        assert_eq!(
            stored,
            ["a"],
            "no value outside the field's choices is kept"
        );

        // The other order: a write of `c` is under way (it holds the definition, as the service's
        // write does) when a change that takes `c` away arrives. The change waits, sees the value,
        // and is refused.
        assert_eq!(put(json!(["a", "c"])).await, 200);
        let mut write = other.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM custom_field_defs WHERE pid = $1::uuid FOR SHARE")
            .bind(&field)
            .execute(&mut *write)
            .await
            .unwrap();
        sqlx::query("UPDATE custom_field_values SET value = 'c' WHERE field_pid = $1::uuid")
            .bind(&field)
            .execute(&mut *write)
            .await
            .unwrap();
        let commit = super::commit_once_blocked(&other, write);
        let (status, ()) = tokio::join!(put(json!(["a"])), commit);
        assert_eq!(
            status, 409,
            "the change did not see the value written meanwhile"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn sensitivity_decides_sealing_subject_access_erasure_and_rotation() {
    request::<App, _, _>(|request, ctx| async move {
        let keyring = |id: &str, byte: u8| {
            Keyring::from_spec(&format!("{id}:{}", STANDARD.encode([byte; 32]))).unwrap()
        };
        crypto::install(Some(keyring("k1", 1)));
        define!(
            &request,
            "contact",
            "account_manager_note",
            "text",
            "business"
        );
        define!(&request, "contact", "hobby", "text", "personal");
        define!(&request, "contact", "diagnosis", "text", "sensitive");
        let contact = seed_contact!(&request, "Sensitive Subject").await;
        let url = format!("/api/contacts/{contact}/custom-fields");
        request
            .put(&url)
            .json(
                &json!({ "values": { "account_manager_note": "VIP", "hobby": "sailing",
                                        "diagnosis": "private words" } }),
            )
            .await
            .assert_status_ok();

        // Only the sensitive one is sealed in the database; the API gives all three back.
        let raw = texts(
            contact_relationship_management::db::pool(&ctx),
            "SELECT v.value AS v FROM custom_field_values v JOIN custom_field_defs d \
             ON d.pid = v.field_pid WHERE d.key = 'diagnosis'",
        )
        .await;
        assert!(raw[0].starts_with("enc:v1:k1:"), "{}", raw[0]);
        let plain = texts(
            contact_relationship_management::db::pool(&ctx),
            "SELECT v.value AS v FROM custom_field_values v JOIN custom_field_defs d \
             ON d.pid = v.field_pid WHERE d.key = 'hobby'",
        )
        .await;
        assert_eq!(plain[0], "sailing");
        let read: Vec<Value> = request.get(&url).await.json();
        assert_eq!(
            read.iter().find(|v| v["key"] == "diagnosis").unwrap()["value"],
            "private words"
        );

        // Rotation re-seals the sensitive one only, and everything still reads.
        crypto::install(Some(keyring("k2", 2)));
        // k1 must still open: keep both keys.
        crypto::install(Some(
            Keyring::from_spec(&format!(
                "k2:{},k1:{}",
                STANDARD.encode([2u8; 32]),
                STANDARD.encode([1u8; 32])
            ))
            .unwrap(),
        ));
        let report = rotate(db::pool(&ctx)).await.unwrap();
        assert!(
            report
                .iter()
                .any(|(c, n)| c.starts_with("custom_field_values") && *n == 1),
            "{report:?}"
        );
        let resealed = texts(
            contact_relationship_management::db::pool(&ctx),
            "SELECT v.value AS v FROM custom_field_values v JOIN custom_field_defs d \
             ON d.pid = v.field_pid WHERE d.key = 'diagnosis'",
        )
        .await;
        assert!(resealed[0].starts_with("enc:v1:k2:"), "{}", resealed[0]);
        let plain = texts(
            contact_relationship_management::db::pool(&ctx),
            "SELECT v.value AS v FROM custom_field_values v JOIN custom_field_defs d \
             ON d.pid = v.field_pid WHERE d.key = 'hobby'",
        )
        .await;
        assert_eq!(
            plain[0], "sailing",
            "a plain field is not sealed by rotation"
        );
        let read: Vec<Value> = request.get(&url).await.json();
        assert_eq!(
            read.iter().find(|v| v["key"] == "diagnosis").unwrap()["value"],
            "private words"
        );

        // Subject access lists all three, unmasked.
        let export: Value = request
            .get(&format!("/api/contacts/{contact}/subject-access"))
            .await
            .json();
        let exported: Vec<&str> = export["custom_fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["key"].as_str().unwrap())
            .collect();
        let mut exported = exported;
        exported.sort_unstable();
        assert_eq!(exported, ["account_manager_note", "diagnosis", "hobby"]);

        // Erasure deletes the personal and sensitive values and keeps the business one.
        request
            .post(&format!("/api/contacts/{contact}/erase"))
            .await
            .assert_status_ok();
        let left = texts(
            contact_relationship_management::db::pool(&ctx),
            "SELECT d.key AS v FROM custom_field_values v JOIN custom_field_defs d \
             ON d.pid = v.field_pid",
        )
        .await;
        assert_eq!(left, ["account_manager_note"]);
        crypto::install(None);
    })
    .await;
}

/// A write and its audit row are one transaction (CRM-T206): when the request fails after both are
/// written, here because a stored value it reads back cannot be opened, neither is kept.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_write_that_fails_after_its_audit_row_keeps_neither() {
    request::<App, _, _>(|request, ctx| async move {
        crypto::install(Some(
            Keyring::from_spec(&format!("k1:{}", STANDARD.encode([1u8; 32]))).unwrap(),
        ));
        define!(&request, "contact", "hobby", "text", "personal");
        define!(&request, "contact", "diagnosis", "text", "sensitive");
        let contact = seed_contact!(&request, "Rollback Subject").await;
        let url = format!("/api/contacts/{contact}/custom-fields");
        request
            .put(&url)
            .json(&json!({ "values": { "diagnosis": "private words" } }))
            .await
            .assert_status_ok();
        // Under a key the ring does not hold, so reading it back fails.
        sqlx::query(
            "UPDATE custom_field_values SET value = 'enc:v1:k9:AAAA' WHERE field_pid = \
             (SELECT pid FROM custom_field_defs WHERE key = 'diagnosis')",
        )
        .execute(db::pool(&ctx))
        .await
        .unwrap();

        let failed = request
            .put(&url)
            .json(&json!({ "values": { "hobby": "sailing" } }))
            .await;
        assert!(failed.status_code().is_server_error(), "{}", failed.text());

        let kept = texts(
            contact_relationship_management::db::pool(&ctx),
            "SELECT v.value AS v FROM custom_field_values v JOIN custom_field_defs d \
             ON d.pid = v.field_pid WHERE d.key = 'hobby'",
        )
        .await;
        assert!(kept.is_empty(), "{kept:?}");
        let audited: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_logs \
             WHERE action = 'custom_fields_updated' AND entity_pid = $1::text::uuid",
        )
        .bind(&contact)
        .fetch_one(db::pool(&ctx))
        .await
        .unwrap();
        assert_eq!(audited, 1, "only the first write is audited");
        crypto::install(None);
    })
    .await;
}
