//! Field-level encryption (CRM-T41): the database holds ciphertext, every API
//! surface returns plaintext, legacy plaintext still reads, key rotation
//! re-seals, and a retired key fails loudly instead of returning garbage.

use axa_test::prelude::*;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use contact_relationship_management::app::App;
use contact_relationship_management::crypto::{self, Keyring};
use contact_relationship_management::db;
use contact_relationship_management::models::encrypted::EncryptedText;
use contact_relationship_management::tasks::rotate_field_keys::rotate;
use serde_json::{Value, json};
use serial_test::serial;
use sqlx::Row as _;

use super::seed_contact;

fn keyring(ids: &[(&str, u8)]) -> Keyring {
    let spec = ids
        .iter()
        .map(|(id, byte)| format!("{id}:{}", STANDARD.encode([*byte; 32])))
        .collect::<Vec<_>>()
        .join(",");
    Keyring::from_spec(&spec).unwrap()
}

async fn stored(db: &sqlx::PgPool, sql: &str) -> Vec<String> {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_string()))
        .fetch_all(db)
        .await
        .unwrap()
        .iter()
        .map(|row| row.try_get::<String, _>("v").unwrap())
        .collect()
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn fields_are_encrypted_at_rest_and_plaintext_in_the_api() {
    request::<App, _, _>(|request, ctx| async move {
        crypto::install(Some(keyring(&[("k1", 1)])));

        let pid = seed_contact!(&request, "Encrypted Subject").await;
        request
            .post("/api/activities")
            .json(&json!({ "subject_kind": "contact", "subject_pid": pid,
                           "kind": "note", "summary": "Prefers afternoon calls" }))
            .await
            .assert_status_ok();

        // At rest: ciphertext, never the plaintext.
        let summaries = stored(
            contact_relationship_management::db::pool(&ctx),
            &format!("SELECT summary AS v FROM activities WHERE subject_pid = '{pid}'"),
        )
        .await;
        assert_eq!(summaries.len(), 1);
        assert!(summaries[0].starts_with("enc:v1:k1:"), "{}", summaries[0]);
        assert!(!summaries[0].contains("afternoon"));
        let channels = stored(
            contact_relationship_management::db::pool(&ctx),
            &format!("SELECT preferred_channel AS v FROM contacts WHERE pid = '{pid}'"),
        )
        .await;
        assert!(channels[0].starts_with("enc:v1:k1:"), "{}", channels[0]);

        // Through the API and the subject-access export: plaintext.
        let detail: Value = request.get(&format!("/api/contacts/{pid}")).await.json();
        assert_eq!(detail["activities"][0]["summary"], "Prefers afternoon calls");
        assert!(!detail["contact"]["preferred_channel"].as_str().unwrap().starts_with("enc:"));
        let export: Value = request
            .get(&format!("/api/contacts/{pid}/subject-access"))
            .await
            .json();
        assert_eq!(export["activities"][0]["summary"], "Prefers afternoon calls");

        // Legacy plaintext (a raw write) still reads, and is reported for sealing.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "UPDATE activities SET summary = 'legacy plaintext' WHERE subject_pid = '{pid}'"
            ))).execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        let legacy: Value = request.get(&format!("/api/contacts/{pid}")).await.json();
        assert_eq!(legacy["activities"][0]["summary"], "legacy plaintext");

        // Rotation: new first key, old key kept for reading; everything is
        // re-sealed under the new key and still reads.
        crypto::install(Some(keyring(&[("k2", 2), ("k1", 1)])));
        let report = rotate(db::pool(&ctx)).await.unwrap();
        assert!(report.iter().any(|(_, n)| *n > 0), "{report:?}");
        let after = stored(
            contact_relationship_management::db::pool(&ctx),
            &format!("SELECT summary AS v FROM activities WHERE subject_pid = '{pid}'"),
        )
        .await;
        assert!(after[0].starts_with("enc:v1:k2:"), "{}", after[0]);
        let reread: Value = request.get(&format!("/api/contacts/{pid}")).await.json();
        assert_eq!(reread["activities"][0]["summary"], "legacy plaintext");
        // Idempotent: a second run changes nothing.
        assert!(rotate(db::pool(&ctx)).await.unwrap().iter().all(|(_, n)| *n == 0));

        // Retire k2 without rotating: the data is unreadable, loudly.
        crypto::install(Some(keyring(&[("k3", 3)])));
        let blocked = request.get(&format!("/api/contacts/{pid}")).await;
        assert!(blocked.status_code().is_server_error(), "{}", blocked.status_code());

        // Put the world back for the other tests in this process.
        crypto::install(Some(keyring(&[("k2", 2)])));
        rotate(db::pool(&ctx)).await.ok();
        crypto::install(None);
        sqlx::raw_sql("UPDATE activities SET summary = 'x' WHERE summary LIKE 'enc:v1:%'").execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        sqlx::raw_sql("UPDATE contacts SET preferred_channel = 'email' WHERE preferred_channel LIKE 'enc:v1:%'").execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
    })
    .await;
}

/// An activity's summary edited through the board (`PUT /api/activities/{pid}`, on `sqlx` since
/// CRM-T208) is sealed at rest and reads back as plaintext.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_edited_summary_is_sealed_at_rest() {
    request::<App, _, _>(|request, ctx| async move {
        crypto::install(Some(keyring(&[("k1", 1)])));
        let pid = seed_contact!(&request, "Edited Summary").await;
        let created: Value = request
            .post("/api/activities")
            .json(&json!({ "subject_kind": "contact", "subject_pid": pid,
                           "kind": "note", "summary": "First words" }))
            .await
            .json();
        let activity = created["pid"].as_str().unwrap().to_string();
        let edited = request
            .put(&format!("/api/activities/{activity}"))
            .json(&json!({ "summary": "Second thoughts" }))
            .await;
        edited.assert_status_ok();
        assert_eq!(edited.json::<Value>()["summary"], "Second thoughts");
        let at_rest = stored(
            contact_relationship_management::db::pool(&ctx),
            &format!("SELECT summary AS v FROM activities WHERE pid = '{activity}'"),
        )
        .await;
        assert!(at_rest[0].starts_with("enc:v1:k1:"), "{}", at_rest[0]);
        assert!(!at_rest[0].contains("thoughts"));
        crypto::install(None);
        sqlx::raw_sql("UPDATE activities SET summary = 'x' WHERE summary LIKE 'enc:v1:%'").execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        sqlx::raw_sql("UPDATE contacts SET preferred_channel = 'email' WHERE preferred_channel LIKE 'enc:v1:%'").execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
    })
    .await;
}

/// A contact made by a CSV import (`POST /api/contact-imports`, on `sqlx` since CRM-T210) has its
/// channel sealed at rest, and reads back as plaintext.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_imported_contact_s_channel_is_sealed_at_rest() {
    request::<App, _, _>(|request, ctx| async move {
        crypto::install(Some(keyring(&[("k1", 1)])));
        let done: Value = request
            .post("/api/contact-imports")
            .json(&json!({
                "csv": "Name,Email\nSeal Edimport,seal.edimport@import.test\n",
                "mapping": { "display_name": "Name", "email": "Email" },
                "source_note": "Sealing", "obtained_on": "2026-10-01" }))
            .await
            .json();
        assert_eq!(done["created_count"], 1, "{done}");
        let at_rest = stored(
            contact_relationship_management::db::pool(&ctx),
            "SELECT preferred_channel AS v FROM contacts WHERE display_name = 'Seal Edimport'",
        )
        .await;
        assert!(at_rest[0].starts_with("enc:v1:k1:"), "{}", at_rest[0]);
        let pid = stored(
            contact_relationship_management::db::pool(&ctx),
            "SELECT pid::text AS v FROM contacts WHERE display_name = 'Seal Edimport'",
        )
        .await;
        let detail: Value = request.get(&format!("/api/contacts/{}", pid[0])).await.json();
        assert_eq!(detail["contact"]["preferred_channel"], "email");
        crypto::install(None);
        sqlx::raw_sql("UPDATE activities SET summary = 'x' WHERE summary LIKE 'enc:v1:%'").execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        sqlx::raw_sql("UPDATE contacts SET preferred_channel = 'email' WHERE preferred_channel LIKE 'enc:v1:%'").execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
    })
    .await;
}

/// A contact's channel changed by `PUT /api/contacts/{pid}` (on `sqlx` since CRM-T212) is sealed at
/// rest, and the answer carries the plaintext.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_edited_channel_is_sealed_at_rest() {
    request::<App, _, _>(|request, ctx| async move {
        crypto::install(Some(keyring(&[("k1", 1)])));
        let pid = seed_contact!(&request, "Edited Channel").await;
        let edited = request
            .put(&format!("/api/contacts/{pid}"))
            .json(&json!({ "preferred_channel": "phone" }))
            .await;
        edited.assert_status_ok();
        assert_eq!(edited.json::<Value>()["preferred_channel"], "phone");
        let at_rest = stored(
            contact_relationship_management::db::pool(&ctx),
            &format!("SELECT preferred_channel AS v FROM contacts WHERE pid = '{pid}'"),
        )
        .await;
        assert!(at_rest[0].starts_with("enc:v1:k1:"), "{}", at_rest[0]);
        assert!(!at_rest[0].contains("phone"));
        crypto::install(None);
        sqlx::raw_sql("UPDATE activities SET summary = 'x' WHERE summary LIKE 'enc:v1:%'").execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        sqlx::raw_sql("UPDATE contacts SET preferred_channel = 'email' WHERE preferred_channel LIKE 'enc:v1:%'").execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
    })
    .await;
}

/// `sqlx` seals and opens as `SeaORM` does: each reads what the other wrote, and a value that cannot
/// be opened is an error, never ciphertext shown as text (CRM-D24).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn sqlx_seals_and_opens_the_same_columns() {
    request::<App, _, _>(|request, ctx| async move {
        crypto::install(Some(keyring(&[("k1", 1)])));
        let pool = db::pool(&ctx);
        let pid = seed_contact!(&request, "Sealed By Sqlx").await;
        let subject = uuid::Uuid::parse_str(&pid).unwrap();
        request
            .post("/api/activities")
            .json(&json!({ "subject_kind": "contact", "subject_pid": pid,
                           "kind": "note", "summary": "Written by SeaORM" }))
            .await
            .assert_status_ok();
        let summary = "SELECT summary FROM activities WHERE subject_pid = $1";

        // SeaORM wrote it, sqlx opens it.
        let read: EncryptedText = sqlx::query_scalar(summary)
            .bind(subject)
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(read.as_str(), "Written by SeaORM");

        // sqlx writes it: sealed at rest, and SeaORM opens it.
        sqlx::query("UPDATE activities SET summary = $1 WHERE subject_pid = $2")
            .bind(EncryptedText::from("Written by sqlx"))
            .bind(subject)
            .execute(pool)
            .await
            .unwrap();
        let at_rest: String = sqlx::query_scalar(summary)
            .bind(subject)
            .fetch_one(pool)
            .await
            .unwrap();
        assert!(at_rest.starts_with("enc:v1:k1:"), "{at_rest}");
        assert!(!at_rest.contains("sqlx"), "{at_rest}");
        let detail: Value = request.get(&format!("/api/contacts/{pid}")).await.json();
        assert_eq!(detail["activities"][0]["summary"], "Written by sqlx");

        // Both columns take it, as `contacts.preferred_channel` is the other one sealed.
        sqlx::query("UPDATE contacts SET preferred_channel = $1 WHERE pid = $2")
            .bind(EncryptedText::from("email"))
            .bind(subject)
            .execute(pool)
            .await
            .unwrap();
        let channel: String =
            sqlx::query_scalar("SELECT preferred_channel FROM contacts WHERE pid = $1")
                .bind(subject)
                .fetch_one(pool)
                .await
                .unwrap();
        assert!(channel.starts_with("enc:v1:k1:"), "{channel}");

        // A retired key fails loudly, the same as on SeaORM.
        crypto::install(Some(keyring(&[("k3", 3)])));
        let refused = sqlx::query_scalar::<_, EncryptedText>(summary)
            .bind(subject)
            .fetch_one(pool)
            .await;
        crypto::install(None);
        assert!(refused.is_err(), "{refused:?}");

        // With no keys, legacy plaintext is written and read as it stands.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "UPDATE activities SET summary = 'legacy' WHERE subject_pid = '{pid}'"
        )))
        .execute(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();
        let legacy: EncryptedText = sqlx::query_scalar(summary)
            .bind(subject)
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(legacy.as_str(), "legacy");
    })
    .await;
}

/// The `rotate_field_keys` task (CRM-T41): listed, re-seals through the task runner, refuses with no
/// keyring, and stops with the row named when a stored value is under a key the ring no longer has,
/// in a sealed column and in a sensitive custom field.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_rotation_task_re_seals_and_stops_on_a_value_it_cannot_open() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        let mut tasks = axa::task::Tasks::default();
        App::register_tasks(&mut tasks);
        assert!(tasks.list().iter().any(|t| t.name == "rotate_field_keys"));
        let vars = axa::task::Vars::default();

        // No keyring: refused, by the function and the task.
        crypto::install(None);
        assert!(rotate(pool).await.unwrap_err().contains("no field keys"));
        assert!(tasks.run("rotate_field_keys", &ctx, &vars).await.is_err());

        // Sealed under k1, re-sealed under k2 by the task.
        crypto::install(Some(keyring(&[("k1", 1)])));
        let pid = seed_contact!(&request, "Rotated Subject").await;
        request
            .post("/api/activities")
            .json(&json!({ "subject_kind": "contact", "subject_pid": pid,
                           "kind": "note", "summary": "Re-sealed by the task" }))
            .await
            .assert_status_ok();
        crypto::install(Some(keyring(&[("k2", 2), ("k1", 1)])));
        tasks.run("rotate_field_keys", &ctx, &vars).await.unwrap();
        let summary = stored(
            pool,
            &format!("SELECT summary AS v FROM activities WHERE subject_pid = '{pid}'"),
        )
        .await;
        assert!(summary[0].starts_with("enc:v1:k2:"), "{}", summary[0]);

        // A sensitive custom value under a key that is gone: the rotation names its row and stops.
        let field = request
            .post("/api/custom-fields")
            .json(
                &json!({ "entity": "contact", "key": "diagnosis", "label": "Diagnosis",
                           "kind": "text", "sensitivity": "sensitive", "choices": [] }),
            )
            .await;
        field.assert_status_ok();
        request
            .put(&format!("/api/contacts/{pid}/custom-fields"))
            .json(&json!({ "values": { "diagnosis": "private words" } }))
            .await
            .assert_status_ok();
        let gone = keyring(&[("k9", 9)]).seal("private words").unwrap();
        sqlx::query("UPDATE custom_field_values SET value = $1")
            .bind(&gone)
            .execute(pool)
            .await
            .unwrap();
        let stopped = rotate(pool).await.unwrap_err();
        assert!(stopped.starts_with("custom_field_values row "), "{stopped}");

        // A sealed column under a key that is gone: the same, naming the column.
        sqlx::query("UPDATE activities SET summary = $1 WHERE subject_pid = $2::uuid")
            .bind(keyring(&[("k9", 9)]).seal("lost words").unwrap())
            .bind(&pid)
            .execute(pool)
            .await
            .unwrap();
        let stopped = rotate(pool).await.unwrap_err();
        assert!(stopped.starts_with("activities.summary row "), "{stopped}");

        // Put the world back for the other tests in this process.
        sqlx::raw_sql(
            "UPDATE activities SET summary = 'x' WHERE summary LIKE 'enc:v1:%'; \
                       DELETE FROM custom_field_values",
        )
        .execute(pool)
        .await
        .unwrap();
        crypto::install(None);
    })
    .await;
}

/// Give up on a stored answer no longer needed, so the next test starts without it.
async fn forget_keys(pool: &sqlx::PgPool) {
    sqlx::raw_sql("DELETE FROM idempotency_keys")
        .execute(pool)
        .await
        .unwrap();
}

/// CRM-T427: the answer kept for an `Idempotency-Key` repeats what the request's caller was shown,
/// so it is sealed like the columns it came from: it replays, a row stored before this still
/// replays, rotation re-seals it, and one whose key is gone is refused rather than run again.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_stored_idempotent_answer_is_sealed_at_rest() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        forget_keys(pool).await;
        crypto::install(Some(keyring(&[("k1", 1)])));
        let pid = seed_contact!(&request, "Sealed Answer").await;
        let body = json!({ "subject_kind": "contact", "subject_pid": pid,
                           "kind": "note", "summary": "Prefers afternoon calls" });
        let send = || {
            request
                .post("/api/activities")
                .add_header("idempotency-key", "sealed-answer")
                .json(&body)
        };
        let first = send().await;
        first.assert_status_ok();
        let kept = "SELECT body AS v FROM idempotency_keys WHERE key = 'sealed-answer'";
        let at_rest = stored(pool, kept).await;
        assert!(at_rest[0].starts_with("enc:v1:k1:"), "{}", at_rest[0]);

        let again = send().await;
        assert_eq!(again.headers()["idempotent-replayed"], "true");
        assert_eq!(again.text(), first.text());

        // Rotated: sealed under the new key, and it still replays.
        crypto::install(Some(keyring(&[("k2", 2), ("k1", 1)])));
        let report = rotate(pool).await.unwrap();
        assert!(
            report.contains(&("idempotency_keys.body".to_string(), 1)),
            "{report:?}"
        );
        assert!(stored(pool, kept).await[0].starts_with("enc:v1:k2:"));
        assert_eq!(send().await.text(), first.text());

        // A row kept in the clear by an earlier version replays as it is.
        sqlx::query("UPDATE idempotency_keys SET body = $1")
            .bind(first.text())
            .execute(pool)
            .await
            .unwrap();
        assert_eq!(send().await.text(), first.text());

        // Its key is gone: refused, neither run again nor answered with the sealed text.
        sqlx::query("UPDATE idempotency_keys SET body = $1")
            .bind(keyring(&[("k9", 9)]).seal(&first.text()).unwrap())
            .execute(pool)
            .await
            .unwrap();
        let lost = send().await;
        assert_eq!(lost.status_code(), 409, "{}", lost.text());
        assert!(!lost.text().contains("enc:v1:"), "{}", lost.text());

        // Put the world back for the other tests in this process.
        forget_keys(pool).await;
        crypto::install(None);
        sqlx::raw_sql(
            "UPDATE activities SET summary = 'x' WHERE summary LIKE 'enc:v1:%'; \
             UPDATE contacts SET preferred_channel = 'email' WHERE preferred_channel LIKE 'enc:v1:%'",
        )
        .execute(pool)
        .await
        .unwrap();
    })
    .await;
}
