//! The sales journey (CRM-R3–R5): capture → score → convert →
//! pipeline → won, with the forecast reflecting every move, plus the
//! unknown-pid 404 pins.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use serde_json::{Value, json};
use serial_test::serial;
use sqlx::Row as _;

use super::{a_person, seed_pipeline};

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
// Lead: scored on capture with breakdown; the state machine refuses a
// skip to converted; conversion creates the contact + deal in-tx;
// the deal moves through stages to Won; the forecast follows.
async fn sales_journey_end_to_end() {
    request::<App, _, _>(|request, _ctx| async move {
        let (pipeline_pid, stage_pids) = seed_pipeline!(&request).await;
        // Capture a referral lead with a corporate domain: 20+10 = 30.
        let captured: Value = request
            .post("/api/leads")
            .json(&json!({
                "display_name": "Test Prospect",
                "source": "referral",
                "email": "prospect@initech.example",
            }))
            .await
            .json();
        let lead_pid = captured["pid"].as_str().unwrap().to_string();
        assert_eq!(captured["score"]["score"], 30);
        assert_eq!(captured["score"]["label"], "cold");
        let rules = captured["score"]["rules"].as_array().unwrap();
        assert_eq!(rules.len(), 8, "every rule listed in the breakdown");
        // Skip to converted is refused by the machine.
        let skip = request
            .post(&format!("/api/leads/{lead_pid}/status"))
            .json(&json!({ "to": "converted" }))
            .await;
        assert_eq!(skip.status_code(), 422);
        // Walk: contacted → qualified → converted (creates contact + deal).
        for to in ["contacted", "qualified"] {
            request
                .post(&format!("/api/leads/{lead_pid}/status"))
                .json(&json!({ "to": to }))
                .await
                .assert_status_ok();
        }
        let converted: Value = request
            .post(&format!("/api/leads/{lead_pid}/status"))
            .json(&json!({
                "to": "converted",
                "person_ref": a_person(),
                "deal": {
                    "name": "Prospect Deal", "pipeline_pid": pipeline_pid,
                    "amount_minor": 1_000_000, "currency": "GBP",
                },
            }))
            .await
            .json();
        let deal_pid = converted["deal_pid"]
            .as_str()
            .expect("deal opened")
            .to_string();
        assert!(converted["contact_pid"].is_string(), "contact created");
        // Forecast at the first stage (10%): 100,000.
        let forecast: Value = request.get("/api/forecast").await.json();
        assert_eq!(forecast["totals_minor"]["GBP"], 100_000);
        // Move to Proposal (50%): 500,000.
        request
            .post(&format!("/api/deals/{deal_pid}/stage"))
            .json(&json!({ "stage_pid": stage_pids[1] }))
            .await
            .assert_status_ok();
        let forecast: Value = request.get("/api/forecast").await.json();
        assert_eq!(forecast["totals_minor"]["GBP"], 500_000);
        // Lost without a reason is refused; Won closes the deal.
        let lost_no_reason = request
            .post(&format!("/api/deals/{deal_pid}/stage"))
            .json(&json!({ "stage_pid": stage_pids[3] }))
            .await;
        assert_eq!(lost_no_reason.status_code(), 422);
        request
            .post(&format!("/api/deals/{deal_pid}/stage"))
            .json(&json!({ "stage_pid": stage_pids[2] }))
            .await
            .assert_status_ok();
        // Closed deals leave the forecast; further moves are refused.
        let forecast: Value = request.get("/api/forecast").await.json();
        assert!(forecast["totals_minor"].as_object().unwrap().is_empty());
        let move_closed = request
            .post(&format!("/api/deals/{deal_pid}/stage"))
            .json(&json!({ "stage_pid": stage_pids[1] }))
            .await;
        assert_eq!(move_closed.status_code(), 422, "closed deals are immutable");
        // Reasoned reopen returns it to an open stage.
        request
            .post(&format!("/api/deals/{deal_pid}/reopen"))
            .json(&json!({ "reason": "signature fell through" }))
            .await
            .assert_status_ok();
        let forecast: Value = request.get("/api/forecast").await.json();
        assert_eq!(
            forecast["totals_minor"]["GBP"], 500_000,
            "reopened at Proposal"
        );
        // The sales dashboard reports the honest win rate parts.
        let dashboard: Value = request.get("/api/dashboards/sales").await.json();
        assert_eq!(dashboard["win_rate"]["denominator"], 0);
        assert!(
            dashboard["win_rate"]["value"].is_null(),
            "0/0 is null, not 0%"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
// Unknown-pid reads are honest 404s (family lesson); a stage from a
// different pipeline is refused.
async fn contracts_404_and_pipeline_membership() {
    request::<App, _, _>(|request, _ctx| async move {
        let ghost = uuid::Uuid::new_v4();
        for path in [
            format!("/api/contacts/{ghost}"),
            format!("/api/leads/{ghost}"),
            format!("/api/tickets/{ghost}"),
            "/api/contacts/not-a-uuid".to_string(),
        ] {
            assert_eq!(request.get(&path).await.status_code(), 404, "{path}");
        }
        // A stage from another pipeline is refused on a move.
        let (pipeline_a, _stages_a) = seed_pipeline!(&request).await;
        let (_pipeline_b, stages_b) = seed_pipeline!(&request).await;
        let deal: Value = request
            .post("/api/deals")
            .json(&json!({
                "name": "Cross-pipeline", "pipeline_pid": pipeline_a,
                "amount_minor": 100, "currency": "GBP",
            }))
            .await
            .json();
        let cross = request
            .post(&format!(
                "/api/deals/{}/stage",
                deal["pid"].as_str().unwrap()
            ))
            .json(&json!({ "stage_pid": stages_b[1] }))
            .await;
        assert_eq!(
            cross.status_code(),
            422,
            "stage from another pipeline refused"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
// CRM-R4, CRM-D20: an open deal is stalled after the organization's N days with no stage move
// and no activity on it; a move or an activity that has happened clears it; a closed deal never is.
async fn a_deal_with_no_move_or_activity_for_n_days_is_stalled() {
    request::<App, _, _>(|request, ctx| async move {
        let (pipeline, stages) = seed_pipeline!(&request).await;
        let mut pids = Vec::new();
        for name in ["Stalled quiet", "Stalled called", "Stalled planned", "Stalled moved", "Stalled won"] {
            let deal: Value = request
                .post("/api/deals")
                .json(&json!({
                    "name": name, "pipeline_pid": pipeline,
                    "amount_minor": 100, "currency": "GBP",
                }))
                .await
                .json();
            pids.push(deal["pid"].as_str().unwrap().to_string());
        }
        let listed = |all: &Value, pid: &str| -> Value {
            all.as_array()
                .unwrap()
                .iter()
                .find(|d| d["pid"] == pid)
                .cloned()
                .unwrap_or_else(|| panic!("{pid} listed"))
        };
        // Just made: nothing is stalled, and the last touch is the creation.
        let all: Value = request.get(&format!("/api/deals?pipeline={pipeline}")).await.json();
        for pid in &pids {
            let deal = listed(&all, pid);
            assert_eq!(deal["stalled"], false, "{deal}");
            assert_eq!(deal["last_touched_at"], deal["stage_moved_at"], "{deal}");
        }
        // Twenty days without a move, for all five.
        for pid in &pids {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                    "UPDATE deals SET stage_moved_at = now() - interval '20 days' WHERE pid = '{pid}'"
                ))).execute(contact_relationship_management::db::pool(&ctx))
                .await
                .unwrap();
        }
        // An activity five days ago on the second, a planned one next week on the third; the
        // first stays quiet.
        let five_days_ago = (contact_relationship_management::clock::now() - contact_relationship_management::time::test_operators::test_days(5)).to_rfc3339();
        let next_week = (contact_relationship_management::clock::now() + contact_relationship_management::time::test_operators::test_days(7)).to_rfc3339();
        for (pid, at) in [(&pids[1], &five_days_ago), (&pids[2], &next_week)] {
            request
                .post("/api/activities")
                .json(&json!({
                    "subject_kind": "deal", "subject_pid": pid, "kind": "call",
                    "summary": "Spoke about the order", "occurred_at": at,
                }))
                .await
                .assert_status_success();
        }
        // The fourth moves stage; the fifth is won.
        request
            .post(&format!("/api/deals/{}/stage", pids[3]))
            .json(&json!({ "stage_pid": stages[1] }))
            .await
            .assert_status_ok();
        let won_stage = &stages[2];
        let won = request
            .post(&format!("/api/deals/{}/stage", pids[4]))
            .json(&json!({ "stage_pid": won_stage }))
            .await;
        assert_eq!(won.status_code(), 200, "{}", won.text());
        let all: Value = request.get(&format!("/api/deals?pipeline={pipeline}")).await.json();
        let flags: Vec<bool> = pids
            .iter()
            .map(|pid| listed(&all, pid)["stalled"].as_bool().unwrap())
            .collect();
        assert_eq!(flags, [true, false, true, false, false], "{all}");
        let called = listed(&all, &pids[1]);
        let touched = contact_relationship_management::time::Timestamp::parse_rfc3339(called["last_touched_at"].as_str().unwrap())
            .unwrap();
        let expected = contact_relationship_management::time::Timestamp::parse_rfc3339(&five_days_ago).unwrap();
        assert!((touched - expected).as_secs().abs() <= 1, "{called}");

        // N is the organization's: at 30 days the quiet deal is not stalled; at 5 the one
        // called five days ago is.
        let settings: Value = request.get("/api/settings/organization").await.json();
        assert_eq!(settings["stalled_after_days"], 14);
        for (bad, why) in [(0, "0"), (366, "366")] {
            let refused = request
                .put("/api/settings/organization")
                .json(&json!({ "time_zone": "UTC", "fiscal_year_start_month": 1, "stalled_after_days": bad }))
                .await;
            assert_eq!(refused.status_code(), 422, "{why}");
            assert!(refused.text().contains("stalled_after_days"), "{why}");
        }
        let set: Value = request
            .put("/api/settings/organization")
            .json(&json!({ "time_zone": "UTC", "fiscal_year_start_month": 1, "stalled_after_days": 30 }))
            .await
            .json();
        assert_eq!(set["stalled_after_days"], 30);
        // A PUT without it keeps it.
        let kept: Value = request
            .put("/api/settings/organization")
            .json(&json!({ "time_zone": "UTC", "fiscal_year_start_month": 1 }))
            .await
            .json();
        assert_eq!(kept["stalled_after_days"], 30);
        let all: Value = request.get(&format!("/api/deals?pipeline={pipeline}")).await.json();
        assert_eq!(listed(&all, &pids[0])["stalled"], false, "{all}");
        request
            .put("/api/settings/organization")
            .json(&json!({ "time_zone": "UTC", "fiscal_year_start_month": 1, "stalled_after_days": 5 }))
            .await
            .assert_status_ok();
        let all: Value = request.get(&format!("/api/deals?pipeline={pipeline}")).await.json();
        assert_eq!(listed(&all, &pids[1])["stalled"], true, "{all}");
        // The change is audited with the value.
        let audited = sqlx::query("SELECT count(*) AS n FROM audit_logs WHERE entity = 'organization_settings' \
                 AND (snapshot ->> 'stalled_after_days') = '5'").fetch_optional(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap()
            .unwrap()
            .try_get::<i64, _>("n")
            .unwrap();
        assert_eq!(audited, 1);
        // Put the starting value back for the other tests.
        request
            .put("/api/settings/organization")
            .json(&json!({ "time_zone": "UTC", "fiscal_year_start_month": 1, "stalled_after_days": 14 }))
            .await
            .assert_status_ok();
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_deal_closes_on_the_database_clock() {
    // Attribution compares a close with sends, provider events and leads, which the database
    // stamps; a close on the service's estimate of that clock could fall before a click made just
    // before it (CRM-T248). The trigger sets `updated_at` to the transaction's `now()`, so a close
    // stamped by the database is exactly equal to it.
    request::<App, _, _>(|request, ctx| async move {
        let (pipeline, stages) = seed_pipeline!(&request).await;
        let deal: Value = request
            .post("/api/deals")
            .json(
                &json!({ "name": "Closes", "pipeline_pid": pipeline, "amount_minor": 100,
                           "currency": "GBP" }),
            )
            .await
            .json();
        let pid = deal["pid"].as_str().unwrap();
        request
            .post(&format!("/api/deals/{pid}/stage"))
            .json(&json!({ "stage_pid": stages[2] }))
            .await
            .assert_status_ok();
        let row = sqlx::query(
            "SELECT closed_at = updated_at AS closed, stage_moved_at = updated_at AS moved \
               FROM deals WHERE pid = $1::uuid",
        )
        .bind(pid)
        .fetch_one(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();
        assert!(
            row.try_get::<bool, _>("closed").unwrap(),
            "closed_at is not the database's"
        );
        assert!(
            row.try_get::<bool, _>("moved").unwrap(),
            "stage_moved_at is not the database's"
        );
    })
    .await;
}

/// What the sales routes refuse, each with nothing made: a deal on an account or a lead on a
/// contact that is not there, a pipeline whose stages cannot be, and a reopen with no reason or of a
/// deal that is not closed.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_sales_routes_refuse_what_cannot_be() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let count = |table: &'static str| async move {
            sqlx::query(sqlx::AssertSqlSafe(format!("SELECT count(*) AS n FROM {table}")))
                .fetch_one(pool)
                .await
                .unwrap()
                .get::<i64, _>("n")
        };
        let (pipeline, stages) = seed_pipeline!(&request).await;
        let (deals, leads, pipelines) = (count("deals").await, count("leads").await, count("pipelines").await);

        let unknown = uuid::Uuid::new_v4();
        let deal = request
            .post("/api/deals")
            .json(&json!({ "name": "Nowhere", "pipeline_pid": pipeline, "amount_minor": 1_i64,
                           "currency": "GBP", "account_pid": unknown }))
            .await;
        assert_eq!(deal.status_code(), 404, "a deal on an account that is not there");
        let lead = request
            .post("/api/leads")
            .json(&json!({ "display_name": "Nobody", "source": "web", "contact_pid": unknown }))
            .await;
        assert_eq!(lead.status_code(), 404, "a lead on a contact that is not there");
        for (stages_sent, why) in [
            (
                json!([{ "name": "Only", "probability_percent": 10 }]),
                "a pipeline needs 2-20 stages",
            ),
            (
                json!([{ "name": "Open", "probability_percent": 101 },
                       { "name": "Won", "probability_percent": 100, "is_won": true }]),
                "probability 101 out of range 0-100",
            ),
            (
                json!([{ "name": "Open", "probability_percent": 10 },
                       { "name": "Both", "probability_percent": 50, "is_won": true, "is_lost": true }]),
                "a stage cannot be both won and lost",
            ),
            (
                json!([{ "name": " ", "probability_percent": 10 },
                       { "name": "Won", "probability_percent": 100, "is_won": true }]),
                "stages[].name is required",
            ),
        ] {
            let refused = request
                .post("/api/pipelines")
                .json(&json!({ "name": "Broken", "stages": stages_sent }))
                .await;
            assert_eq!(refused.status_code(), 422, "{why}");
            assert!(refused.text().contains(why), "{why}: {}", refused.text());
        }

        let open: Value = request
            .post("/api/deals")
            .json(&json!({ "name": "Open", "pipeline_pid": pipeline, "amount_minor": 1_i64,
                           "currency": "GBP" }))
            .await
            .json();
        let open = open["pid"].as_str().unwrap().to_string();
        let blank = request
            .post(&format!("/api/deals/{open}/reopen"))
            .json(&json!({ "reason": "  " }))
            .await;
        assert_eq!(blank.status_code(), 422, "a reopen with no reason");
        let not_closed = request
            .post(&format!("/api/deals/{open}/reopen"))
            .json(&json!({ "reason": "changed our mind" }))
            .await;
        assert_eq!(not_closed.status_code(), 422, "a reopen of a deal that is open");
        assert!(not_closed.text().contains("deal is not closed"), "{}", not_closed.text());
        let stage: String = sqlx::query_scalar("SELECT stage_pid::text FROM deals WHERE pid = $1::uuid")
            .bind(&open)
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(stage, stages[0], "the refused reopens moved it");

        assert_eq!(count("deals").await, deals + 1, "only the open deal was made");
        assert_eq!(count("leads").await, leads);
        assert_eq!(count("pipelines").await, pipelines);
    })
    .await;
}

/// CRM-T427: a deal opened by converting a lead is checked and tidied as one opened by
/// `POST /api/deals` is, and the contact and the deal it makes each have their audit row and event.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_conversion_checks_its_deal_and_records_what_it_made() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let (pipeline, _) = seed_pipeline!(&request).await;
        let captured: Value = request
            .post("/api/leads")
            .json(&json!({ "display_name": "Recorded Prospect", "source": "referral" }))
            .await
            .json();
        let lead = captured["pid"].as_str().unwrap().to_string();
        for to in ["contacted", "qualified"] {
            request
                .post(&format!("/api/leads/{lead}/status"))
                .json(&json!({ "to": to }))
                .await
                .assert_status_ok();
        }
        let owner = super::a_user();
        let convert = |deal: Value| {
            let mut body = json!({ "to": "converted", "person_ref": a_person(),
                "deal": { "name": "Prospect deal", "pipeline_pid": pipeline,
                          "amount_minor": 1_000, "currency": "GBP" } });
            for (key, value) in deal.as_object().unwrap() {
                body["deal"][key] = value.clone();
            }
            request
                .post(&format!("/api/leads/{lead}/status"))
                .json(&body)
        };
        for (bad, member) in [
            (json!({ "name": "  " }), "/deal/name"),
            (json!({ "owner_ref": "contact:x" }), "/deal/owner_ref"),
            (json!({ "amount_minor": -1 }), "amount_minor"),
        ] {
            let refused = convert(bad).await;
            assert_eq!(refused.status_code(), 422, "{}", refused.text());
            assert!(refused.text().contains(member), "{}", refused.text());
        }
        let done: Value = convert(json!({ "owner_ref": owner.replacen("person:", "worker:", 1) }))
            .await
            .json();
        let (contact, deal) = (
            done["contact_pid"].as_str().unwrap(),
            done["deal_pid"].as_str().unwrap(),
        );
        let held: String = sqlx::query_scalar("SELECT owner_ref FROM deals WHERE pid = $1::uuid")
            .bind(deal)
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(held, owner, "a worker: reference is read as person:");
        for (entity, pid, action) in [
            ("contact", contact, "created"),
            ("deal", deal, "deal_opened"),
        ] {
            let audited: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM audit_logs \
                 WHERE entity = $1 AND entity_pid = $2::uuid AND action = $3",
            )
            .bind(entity)
            .bind(pid)
            .bind(action)
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(audited, 1, "{entity} {action}");
        }
    })
    .await;
}

/// The open-deal and open-ticket gauges are read for each scrape, not only when someone opens a
/// dashboard or the forecast.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_scrape_counts_the_open_deals_and_tickets() {
    request::<App, _, _>(|request, _ctx| async move {
        let (pipeline_pid, _stages) = seed_pipeline!(&request).await;
        for name in ["A", "B", "C"] {
            request
                .post("/api/deals")
                .json(&json!({ "name": name, "pipeline_pid": pipeline_pid,
                                "amount_minor": 1_i64, "currency": "GBP" }))
                .await
                .assert_status_ok();
        }
        for title in ["x", "y"] {
            request
                .post("/api/tickets")
                .json(&json!({ "title": title }))
                .await
                .assert_status_ok();
        }
        let scrape = request.get("/metrics.prom").await.text();
        for line in ["record_counts_read 1", "deals_open 3", "tickets_open 2"] {
            assert!(scrape.lines().any(|l| l == line), "{line}:\n{scrape}");
        }
    })
    .await;
}

/// One deal of any amount the service takes never makes the forecast refuse: before, one above
/// about 9.2e16 minor units did.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_forecast_answers_for_the_largest_amount_a_deal_holds() {
    request::<App, _, _>(|request, _ctx| async move {
        let (pipeline_pid, _stages) = seed_pipeline!(&request).await;
        request
            .post("/api/deals")
            .json(&json!({ "name": "Largest", "pipeline_pid": pipeline_pid,
                            "amount_minor": i64::MAX, "currency": "GBP" }))
            .await
            .assert_status_ok();
        let forecast = request.get("/api/forecast").await;
        forecast.assert_status_ok();
        // The first stage is at 10%.
        assert_eq!(
            forecast.json::<Value>()["totals_minor"]["GBP"],
            i64::MAX / 10
        );
    })
    .await;
}
