//! The break-glass review list (CRM-T44, CRM-T427): what is left to review, and one review per grant.
//! Who may take, list and review a grant is in `enforcement.rs`, which runs with sign-in required.

use axa_test::prelude::*;
use contact_relationship_management::{app::App, db};
use serde_json::{Value, json};
use serial_test::serial;
use sqlx::PgPool;

/// `n` grants, each `reviewed` or not, the first the oldest.
async fn grants(pool: &PgPool, n: i32, reviewed: bool) {
    sqlx::query(
        "INSERT INTO break_glass_grants (pid, subject, reason, granted_at, expires_at, \
         reviewed_at, reviewed_by, review_note) \
         SELECT gen_random_uuid(), $3, 'An incident drill, supervised', now(), now(), \
         CASE WHEN $2 THEN now() END, CASE WHEN $2 THEN 'person:reviewer' END, \
         CASE WHEN $2 THEN 'Checked against the log' END FROM generate_series(1, $1)",
    )
    .bind(n)
    .bind(reviewed)
    .bind(super::a_user())
    .execute(pool)
    .await
    .unwrap();
}

/// A grant nobody has reviewed is counted and listed first however many came after it.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_old_unreviewed_grant_is_counted_and_listed_first() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        sqlx::raw_sql("DELETE FROM break_glass_grants")
            .execute(pool)
            .await
            .unwrap();
        grants(pool, 1, false).await;
        grants(pool, 205, true).await;
        let listing: Value = request.get("/api/break-glass").await.json();
        assert_eq!(listing["unreviewed"], 1, "{}", listing["unreviewed"]);
        let listed = listing["grants"].as_array().unwrap();
        assert_eq!(listed.len(), 200);
        assert!(listed[0]["reviewed_at"].is_null(), "{}", listed[0]);
        assert!(listed[1]["reviewed_at"].is_string(), "{}", listed[1]);
        // More unreviewed than the list holds: all are counted.
        grants(pool, 201, false).await;
        let listing: Value = request.get("/api/break-glass").await.json();
        assert_eq!(listing["unreviewed"], 202);
        sqlx::raw_sql("DELETE FROM break_glass_grants")
            .execute(pool)
            .await
            .unwrap();
    })
    .await;
}

/// Two reviews at once: the second waits, is refused, and does not replace the first.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_review_made_during_another_does_not_replace_it() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        grants(pool, 1, false).await;
        let pid: uuid::Uuid = sqlx::query_scalar(
            "SELECT pid FROM break_glass_grants WHERE reviewed_at IS NULL ORDER BY id DESC LIMIT 1",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = PgPool::connect(&uri).await.unwrap();
        let mut first = other.begin().await.unwrap();
        sqlx::query(
            "UPDATE break_glass_grants SET reviewed_at = now(), reviewed_by = 'person:first', \
             review_note = 'Not justified by the log' WHERE pid = $1",
        )
        .bind(pid)
        .execute(&mut *first)
        .await
        .unwrap();
        let second = async {
            request
                .post(&format!("/api/break-glass/{pid}/review"))
                .json(&json!({ "note": "Confirmed against the incident log" }))
                .await
        };
        let (answer, ()) = tokio::join!(second, super::commit_once_blocked(&other, first));
        assert_eq!(answer.status_code(), 422, "{}", answer.text());
        let by: String =
            sqlx::query_scalar("SELECT reviewed_by FROM break_glass_grants WHERE pid = $1")
                .bind(pid)
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(by, "person:first");
    })
    .await;
}
