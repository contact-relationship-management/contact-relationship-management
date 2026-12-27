//! Retention for the delivery and event logs (CRM-R81): rows that are finished with go once they
//! are old enough, and nothing that something may still act on is touched.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use contact_relationship_management::settings;
use serde_json::Value;
use serial_test::serial;
use sqlx::Row as _;
use uuid::Uuid;

async fn exec(db: &sqlx::PgPool, sql: String) {
    sqlx::query(sqlx::AssertSqlSafe(sql.clone()))
        .execute(db)
        .await
        .unwrap_or_else(|e| panic!("{e}: {sql}"));
}

async fn count(db: &sqlx::PgPool, table: &str, filter: &str) -> i64 {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) AS n FROM {table} WHERE {filter}"
    )))
    .fetch_optional(db)
    .await
    .unwrap()
    .unwrap()
    .try_get("n")
    .unwrap()
}

fn past(report: &Value, table: &str) -> i64 {
    report["logs_past_horizon"][table].as_i64().unwrap_or(0)
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn finished_delivery_and_event_rows_go_by_age_and_nothing_still_owed_does() {
    request::<App, _, _>(|request, ctx| async move {
        let db = contact_relationship_management::db::pool(&ctx);
        let (done, live, unknown) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let tag = Uuid::new_v4().simple().to_string();
        for (pid, status) in [(done, "completed"), (live, "running")] {
            exec(
                db,
                format!(
                    "INSERT INTO campaigns (pid, kind, name, status, currency) \
                     VALUES ('{pid}', 'email', 'c-{tag}', '{status}', 'GBP')"
                ),
            )
            .await;
        }
        // (campaign, state, attempts, days old): a delivery is judged by what it is and its campaign.
        let deliveries = [
            (done, "sent", 1, 800),    // 1  goes
            (live, "sent", 1, 800),    // 2  stays: a running campaign
            (done, "failed", 5, 800),  // 3  goes: failed for good
            (done, "failed", 2, 800),  // 4  goes: a completed campaign retries nothing (CRM-T426)
            (done, "pending", 0, 800), // 5  goes: nor does it send what it had not (CRM-T426)
            (done, "sent", 1, 10),     // 6  stays: too recent
            (unknown, "sent", 1, 800), // 7  goes: a nurture step has no campaign
            (live, "pending", 0, 800), // 8  stays: still to send
        ];
        for (campaign, state, attempts, days) in deliveries {
            exec(
                db,
                format!(
                    "INSERT INTO email_deliveries (pid, campaign_pid, contact_pid, state, attempts, \
                     sent_at, updated_at) VALUES ('{}', '{campaign}', '{}', '{state}', {attempts}, \
                     now() - interval '{days} days', now() - interval '{days} days')",
                    Uuid::new_v4(),
                    Uuid::new_v4()
                ),
            )
            .await;
        }
        for days in [800, 10] {
            exec(
                db,
                format!(
                    "INSERT INTO email_events (message_id, event, received_at) \
                     VALUES ('m-{tag}-{days}', 'opened', now() - interval '{days} days')"
                ),
            )
            .await;
        }
        // (published days ago or never, fanned out): only published and handed on, long ago, goes.
        let outbox = [
            (Some(40), true),  // goes
            (Some(40), false), // stays: still owed to the webhooks
            (None, false),     // stays: never published
            (Some(5), true),   // stays: too recent
        ];
        for (published, fanned) in outbox {
            let when = published.map_or("NULL".to_string(), |d| format!("now() - interval '{d} days'"));
            let fan = if fanned { "now()" } else { "NULL" };
            exec(
                db,
                format!(
                    "INSERT INTO event_outbox (event_id, entity, entity_pid, kind, occurred_at, \
                     schema_version, payload, published_at, webhook_fanned_out_at) \
                     VALUES ('{}', 'deal', '{}', 'k-{tag}', now() - interval '40 days', 1, '{{}}', {when}, {fan})",
                    Uuid::new_v4(),
                    Uuid::new_v4()
                ),
            )
            .await;
        }
        exec(
            db,
            format!(
                "INSERT INTO webhook_subscriptions (pid, url, events, secret) \
                 VALUES ('{}', 'https://example.test/{tag}', '[]', 'x')",
                Uuid::new_v4()
            ),
        )
        .await;
        let sub: i32 = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT id FROM webhook_subscriptions WHERE url = 'https://example.test/{tag}'"))).fetch_optional(db)
            .await
            .unwrap()
            .unwrap()
            .try_get("id")
            .unwrap();
        for (status, days) in [("delivered", 40), ("pending", 40), ("failed", 40), ("delivered", 3)] {
            exec(
                db,
                format!(
                    "INSERT INTO webhook_deliveries (subscription_id, event_id, entity_pid, status, \
                     updated_at) VALUES ({sub}, '{}', '{}', '{status}', now() - interval '{days} days')",
                    Uuid::new_v4(),
                    Uuid::new_v4()
                ),
            )
            .await;
        }

        // The report says what would go, and which horizons it used.
        let report: Value = request.get("/api/retention").await.json();
        assert_eq!(report["event_horizon_days"], 30, "{report}");
        assert_eq!(report["mail_horizon_days"], 730, "{report}");
        for (table, want) in [
            ("email_deliveries", 5),
            ("email_events", 1),
            ("event_outbox", 1),
            ("webhook_deliveries", 2),
        ] {
            assert!(past(&report, table) >= want, "{table}: {report}");
        }

        let swept: Value = request.post("/api/retention/sweep").await.json();
        for table in ["email_deliveries", "email_events", "event_outbox", "webhook_deliveries"] {
            assert!(swept["logs_deleted"][table].as_u64().unwrap_or(0) >= 1, "{table}: {swept}");
        }

        // What stayed is exactly what something may still act on or what is recent.
        let mine = format!("campaign_pid IN ('{done}', '{live}', '{unknown}')");
        assert_eq!(count(db, "email_deliveries", &mine).await, 3);
        assert_eq!(
            count(db, "email_deliveries", &format!("{mine} AND state = 'pending'")).await,
            1
        );
        assert_eq!(count(db, "email_events", &format!("message_id LIKE 'm-{tag}-%'")).await, 1);
        assert_eq!(count(db, "event_outbox", &format!("kind = 'k-{tag}'")).await, 3);
        assert_eq!(
            count(db, "event_outbox", &format!("kind = 'k-{tag}' AND published_at IS NULL")).await,
            1
        );
        assert_eq!(
            count(db, "webhook_deliveries", &format!("subscription_id = {sub}")).await,
            2
        );
        assert_eq!(
            count(
                db,
                "webhook_deliveries",
                &format!("subscription_id = {sub} AND status = 'pending'")
            )
            .await,
            1
        );

        // Run again: nothing more is old enough and finished.
        let again: Value = request.post("/api/retention/sweep").await.json();
        for table in ["email_deliveries", "email_events", "event_outbox", "webhook_deliveries"] {
            assert!(again["logs_deleted"][table].is_null(), "{table}: {again}");
        }

        // A horizon below its floor is invalid, never raised to it (RCA-IN-2): a day is under a week,
        // and a month is not enough for mail (attribution reaches back a year). Start-up refuses it
        // (`Settings::unusable`); the report, reached after the settings were changed, is an error.
        for (event, mail) in [("1", None), ("junk", None), ("", None), ("7", Some("30"))] {
            settings::update(|s| {
                s.event_retention_days = Some(event.into());
                s.mail_retention_days = mail.map(Into::into);
            });
            request
                .get("/api/retention")
                .await
                .assert_status(axum::http::StatusCode::INTERNAL_SERVER_ERROR);
        }
        // At the floors exactly, the floors are the horizons.
        settings::update(|s| {
            s.event_retention_days = Some("7".into());
            s.mail_retention_days = Some("400".into());
        });
        let floored: Value = request.get("/api/retention").await.json();
        assert_eq!(floored["event_horizon_days"], 7, "{floored}");
        assert_eq!(floored["mail_horizon_days"], 400, "{floored}");
        settings::update(|s| {
            s.event_retention_days = None;
            s.mail_retention_days = None;
        });
    })
    .await;
}

/// CRM-T426: once a campaign has completed or been cancelled none of its deliveries can be sent again, so
/// they all go by age, whatever state they ended in; so does a nurture step's delivery that failed
/// for good or was suppressed. A nurture step still to be sent stays.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn every_delivery_of_a_finished_campaign_goes_by_age() {
    request::<App, _, _>(|request, ctx| async move {
        let db = contact_relationship_management::db::pool(&ctx);
        let (done, cancelled, live) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        for (pid, status) in [(done, "completed"), (cancelled, "cancelled"), (live, "running")] {
            exec(
                db,
                format!(
                    "INSERT INTO campaigns (pid, kind, name, status, currency) \
                     VALUES ('{pid}', 'email', 'c', '{status}', 'GBP')"
                ),
            )
            .await;
        }
        let step = Uuid::new_v4();
        exec(
            db,
            format!(
                "INSERT INTO nurture_steps (pid, sequence_pid, position, delay_hours, template_ref) \
                 VALUES ('{step}', '{}', 0, 0, 't')",
                Uuid::new_v4()
            ),
        )
        .await;
        let states = ["pending", "sending", "failed", "no_address", "suppressed", "sent"];
        let mut rows: Vec<(Uuid, &str, &str, i64)> = Vec::new();
        for owner in [done, cancelled, live, step] {
            rows.extend(states.map(|state| (owner, state, "transient: x", 800)));
        }
        rows.push((step, "failed", "permanent: x", 800));
        rows.push((live, "failed", "permanent: x", 800));
        rows.push((done, "no_address", "x", 10));
        for (owner, state, error, days) in rows {
            exec(
                db,
                format!(
                    "INSERT INTO email_deliveries (pid, campaign_pid, contact_pid, state, attempts, \
                     error, failure_kind, updated_at) VALUES (gen_random_uuid(), '{owner}', gen_random_uuid(), \
                     '{state}', 1, 'diagnostic changed', '{kind}', now() - interval '{days} days')",
                    kind = if error == "permanent: x" { "permanent" } else { "transient" }
                ),
            )
            .await;
        }
        request
            .post("/api/retention/sweep")
            .await
            .assert_status_ok();
        let left = |owner: Uuid| async move {
            sqlx::query_scalar::<_, String>(
                "SELECT state FROM email_deliveries WHERE campaign_pid = $1 ORDER BY id",
            )
            .bind(owner)
            .fetch_all(db)
            .await
            .unwrap()
        };
        assert_eq!(left(done).await, ["no_address"], "only the recent one");
        assert!(left(cancelled).await.is_empty());
        assert_eq!(left(live).await.len(), 7, "a running campaign may still send");
        assert_eq!(
            left(step).await,
            ["pending", "sending", "failed", "no_address"],
            "what a sweep may still act on"
        );
    })
    .await;
}
