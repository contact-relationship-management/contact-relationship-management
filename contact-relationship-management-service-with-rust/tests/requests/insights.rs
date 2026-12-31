//! The insight-view round-trip: stale-deal aging, follow-ups,
//! pipeline hygiene, the executive pack, forecast trends, the SLA
//! register, and the DPO view — over a seeded estate.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use serde_json::{Value, json};
use serial_test::serial;

use super::{a_person, a_user, seed_contact, seed_pipeline};

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
#[allow(clippy::too_many_lines)] // one seeded estate, seven views
async fn insight_views_round_trip() {
    request::<App, _, _>(|request, _ctx| async move {
        let (pipeline_pid, stages) = seed_pipeline!(&request).await;
        let contact_pid = seed_contact!(&request, "Prime Contact").await;

        // A duplicate CRM row for the same person URN (hygiene case).
        let shared_person = a_person();
        for name in ["Row One", "Row Two"] {
            request
                .post("/api/contacts")
                .json(&json!({ "person_ref": shared_person, "display_name": name }))
                .await
                .assert_status_ok();
        }

        // Deals: one moved (fresh stage clock), one never moved with
        // no amount and no expected close (hygiene findings), one won.
        let moved: Value = request
            .post("/api/deals")
            .json(&json!({ "name": "Moved deal", "pipeline_pid": pipeline_pid,
                            "amount_minor": 400_000_i64, "currency": "GBP" }))
            .await
            .json();
        let moved_pid = moved["pid"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/deals/{moved_pid}/stage"))
            .json(&json!({ "stage_pid": stages[1] }))
            .await
            .assert_status_ok();
        request
            .post("/api/deals")
            .json(
                &json!({ "name": "Neglected deal", "pipeline_pid": pipeline_pid,
                            "amount_minor": 0_i64, "currency": "GBP" }),
            )
            .await
            .assert_status_ok();
        let won: Value = request
            .post("/api/deals")
            .json(&json!({ "name": "Won deal", "pipeline_pid": pipeline_pid,
                            "amount_minor": 250_000_i64, "currency": "GBP" }))
            .await
            .json();
        let won_pid = won["pid"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/deals/{won_pid}/stage"))
            .json(&json!({ "stage_pid": stages[2] }))
            .await
            .assert_status_ok();

        // Activities: an overdue follow-up on the moved deal.
        request
            .post("/api/activities")
            .json(&json!({ "subject_kind": "deal", "subject_pid": moved_pid,
                            "kind": "call", "summary": "Chase the proposal",
                            "actor_ref": a_user(), "due_on": "2026-07-01" }))
            .await
            .assert_status_ok();

        // Support: a policy then a ticket whose deadlines are derived.
        request
            .post("/api/sla-policies")
            .json(&json!({ "priority": "high", "first_response_minutes": 1,
                            "resolution_minutes": 2 }))
            .await
            .assert_status_ok();
        request
            .post("/api/tickets")
            .json(&json!({ "title": "Login broken", "priority": "high",
                            "contact_pid": contact_pid,
                            "assignee_ref": a_user() }))
            .await
            .assert_status_ok();

        // A forecast snapshot for the trend series.
        request
            .post("/api/forecast/snapshot")
            .await
            .assert_status_ok();

        // One withdrawal for the DPO window.
        request
            .post(&format!("/api/contacts/{contact_pid}/consent"))
            .json(&json!({ "action": "withdrawn", "source": "email link" }))
            .await
            .assert_status_ok();

        // ── Stale deals: both open deals reported; the never-moved one
        // ages from creation (0 days today), so nothing is stale yet.
        let stale: Value = request.get("/api/insights/stale-deals?days=1").await.json();
        assert_eq!(stale["open_deals"], 2);
        assert_eq!(stale["stale_deals"], 0);
        assert!(
            stale["derivation"]
                .as_str()
                .unwrap()
                .contains("deal_stage_changed")
        );

        // ── Follow-ups: the overdue call shows with its age.
        let followups: Value = request.get("/api/insights/followups").await.json();
        assert_eq!(followups["overdue"].as_array().unwrap().len(), 1);
        assert!(followups["overdue"][0]["overdue_days"].as_i64().unwrap() > 0);
        assert_eq!(followups["overdue"][0]["summary"], "Chase the proposal");

        // ── Hygiene: the neglected deal fires amount + close + activity
        // rules; the moved deal only the recent-activity rule is spared
        // (it has an activity logged today via occurred_at default).
        let hygiene: Value = request
            .get("/api/insights/pipeline-hygiene?days=1")
            .await
            .json();
        let rules: Vec<&str> = hygiene["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|f| f["rule"].as_str())
            .collect();
        assert!(rules.contains(&"open_deal_without_amount"));
        assert!(rules.contains(&"open_deal_without_expected_close"));
        assert!(rules.contains(&"open_deal_without_recent_activity"));

        // ── Executive pack: the won deal + its value; the withdrawal.
        let pack: Value = request.get("/api/insights/executive").await.json();
        assert_eq!(pack["deals_won"], 1);
        assert_eq!(pack["deals_lost"], 0);
        assert_eq!(pack["won_value_by_currency_minor"]["GBP"], 250_000);
        assert_eq!(pack["tickets_opened"], 1);
        assert_eq!(pack["consent_withdrawals"], 1);
        assert!(pack["activities_logged"].as_u64().unwrap() >= 1);

        // ── Forecast trends: the stored snapshot only.
        let trends: Value = request.get("/api/insights/forecast-trends").await.json();
        assert_eq!(trends["series"].as_array().unwrap().len(), 1);
        assert!(
            trends["note"]
                .as_str()
                .unwrap()
                .contains("no interpolated history")
        );

        // ── SLA register: the 1-minute first-response deadline may or
        // may not have passed yet; workload always reports the open
        // ticket under its assignee.
        let sla: Value = request.get("/api/insights/sla").await.json();
        let workload = sla["workload"].as_array().unwrap();
        assert_eq!(workload.len(), 1);
        assert_eq!(workload[0]["open"], 1);

        // ── DPO: coverage counts, the withdrawal, the duplicate pair.
        let dpo: Value = request.get("/api/insights/dpo").await.json();
        assert_eq!(dpo["contacts"], 3);
        assert_eq!(dpo["consent_coverage"]["withdrawn"], 1);
        assert_eq!(dpo["withdrawals_in_window"], 1);
        assert_eq!(dpo["consent_events_by_source"]["web form"], 1);
        let dupes = dpo["duplicate_person_refs"].as_array().unwrap();
        assert_eq!(dupes.len(), 1);
        assert_eq!(dupes[0]["contacts"].as_array().unwrap().len(), 2);

        // ── ETag replay on one view.
        let first = request.get("/api/insights/dpo").await;
        let etag = first
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        let replay = request
            .get("/api/insights/dpo")
            .add_header("if-none-match", etag.clone())
            .await;
        assert_eq!(replay.status_code(), 304);
        // axa's stack (CRM-T222) also answers a list holding the tag, which the handler's own
        // comparison does not.
        let listed = request
            .get("/api/insights/dpo")
            .add_header("if-none-match", format!("\"other\", {etag}"))
            .await;
        assert_eq!(listed.status_code(), 304);
        assert_eq!(listed.headers()["etag"], etag.as_str());
    })
    .await;
}

/// The insight cache serves a repeat read from cache, and a write through
/// the API makes the next read fresh at once (generation bump).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn insight_cache_hits_then_write_invalidates() {
    request::<App, _, _>(|request, ctx| async move {
        let (pipeline_pid, _stages) = seed_pipeline!(&request).await;
        for name in ["Cached one", "Cached two"] {
            request
                .post("/api/deals")
                .json(&json!({ "name": name, "pipeline_pid": pipeline_pid,
                                "amount_minor": 1_i64, "currency": "GBP" }))
                .await
                .assert_status_ok();
        }
        let count = |v: &Value| v["open_deals"].as_u64().unwrap_or(99);
        let first: Value = request.get("/api/insights/stale-deals?days=1").await.json();
        assert_eq!(count(&first), 2, "{first}");

        // Behind the API's back (no generation bump) the cached body stays.
        sqlx::raw_sql("UPDATE deals SET deleted_at = now()")
            .execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        let second: Value = request.get("/api/insights/stale-deals?days=1").await.json();
        assert_eq!(count(&second), 2, "second read must come from cache");

        // A write through the API bumps the generation: fresh again.
        request
            .post("/api/deals")
            .json(&json!({ "name": "Fresh", "pipeline_pid": pipeline_pid,
                            "amount_minor": 1_i64, "currency": "GBP" }))
            .await
            .assert_status_ok();
        let third: Value = request.get("/api/insights/stale-deals?days=1").await.json();
        assert_eq!(count(&third), 1, "write must invalidate: {third}");
    })
    .await;
}

/// CRM-T207: a view of one record answers `404` for a record that is not there.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_view_of_a_missing_record_is_not_found() {
    request::<App, _, _>(|request, _ctx| async move {
        let missing = uuid::Uuid::new_v4();
        request
            .get(&format!("/api/insights/funnel?pipeline={missing}"))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
        request
            .get(&format!("/api/accounts/{missing}/clv"))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
    })
    .await;
}

/// The SLA register (CRM-R14, CRM-R55): late tickets most-overdue first, each under its worst
/// deadline; at-risk counts for what falls due within four hours; a paused ticket's clock stopped
/// when it paused, so it is not at risk but stays late if it was already late.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_sla_register_lists_late_tickets_worst_first_and_counts_what_is_at_risk() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let agent = a_user();
        let ticket = |title: &'static str, assignee: Option<String>| {
            let request = &request;
            async move {
                let made: Value = request
                    .post("/api/tickets")
                    .json(&json!({ "title": title, "assignee_ref": assignee }))
                    .await
                    .json();
                made["pid"].as_str().unwrap().to_string()
            }
        };
        let set = |pid: String, sql: &'static str| async move {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE tickets SET {sql} WHERE pid = '{pid}'::uuid"
            )))
            .execute(pool)
            .await
            .unwrap();
        };
        let both_late = ticket("Both late", Some(agent.clone())).await;
        // A minute over the whole hours: the stamps are the database's `now()` and the register
        // reads the service's clock, which can trail it by milliseconds, and overdue hours are whole
        // (10 h less a millisecond is 9; seen 2026-11-26).
        set(
            both_late.clone(),
            "first_response_due_at = now() - interval '3 hours 1 minute', \
             resolution_due_at = now() - interval '10 hours 1 minute'",
        )
        .await;
        let at_risk = ticket("Due soon", Some(agent.clone())).await;
        set(
            at_risk.clone(),
            "first_response_due_at = now() + interval '2 hours', \
             resolution_due_at = now() + interval '2 days'",
        )
        .await;
        let paused_soon = ticket("Paused, due soon", Some(agent.clone())).await;
        set(
            paused_soon.clone(),
            "paused_at = now(), first_response_due_at = now() + interval '1 hour', \
             resolution_due_at = NULL",
        )
        .await;
        let paused_late = ticket("Paused after it was late", None).await;
        set(
            paused_late.clone(),
            "paused_at = now() - interval '5 hours', \
             first_response_due_at = now() - interval '7 hours', resolution_due_at = NULL",
        )
        .await;
        let no_deadline = ticket("No deadline", None).await;
        set(
            no_deadline,
            "first_response_due_at = NULL, resolution_due_at = NULL",
        )
        .await;

        let sla: Value = request.get("/api/insights/sla").await.json();
        let breaches = sla["breaches"].as_array().unwrap();
        let listed: Vec<(&str, &str, i64)> = breaches
            .iter()
            .map(|b| {
                (
                    b["pid"].as_str().unwrap(),
                    b["breached"].as_str().unwrap(),
                    b["overdue_hours"].as_i64().unwrap(),
                )
            })
            .collect();
        // Worst first; the paused one is late by the 2 hours before it paused, not 7.
        assert_eq!(
            listed,
            [
                (both_late.as_str(), "resolution", 10),
                (paused_late.as_str(), "first_response", 2)
            ],
            "{sla}"
        );
        let workload = sla["workload"].as_array().unwrap();
        let of = |who: &str| {
            workload
                .iter()
                .find(|w| w["assignee_ref"] == who)
                .cloned()
                .unwrap()
        };
        let theirs = of(&agent);
        assert_eq!(
            (
                theirs["open"].as_i64(),
                theirs["breached"].as_i64(),
                theirs["at_risk_4h"].as_i64()
            ),
            (Some(3), Some(1), Some(1)),
            "{theirs}"
        );
        let unassigned = of("unassigned");
        assert_eq!(
            (
                unassigned["open"].as_i64(),
                unassigned["breached"].as_i64(),
                unassigned["at_risk_4h"].as_i64()
            ),
            (Some(2), Some(1), Some(0)),
            "{unassigned}"
        );
    })
    .await;
}

/// The hygiene findings the first estate does not reach (a deal past its expected close, leads nobody
/// has worked) and the executive pack's lost reasons, counted per reason (CRM-T292, round 16).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn hygiene_flags_a_deal_past_its_close_and_leads_nobody_worked_and_lost_reasons_are_counted()
{
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let (pipeline_pid, stages) = seed_pipeline!(&request).await;

        // An open deal with an amount and a close date that has gone by.
        let overdue: Value = request
            .post("/api/deals")
            .json(
                &json!({ "name": "Overdue close", "pipeline_pid": pipeline_pid,
                           "amount_minor": 90_000_i64, "currency": "GBP",
                           "expected_close_on": "2020-01-31" }),
            )
            .await
            .json();
        let overdue_pid = overdue["pid"].as_str().unwrap().to_string();

        // Three leads, all made forty days ago: one never touched, one touched a month and a half
        // ago, one touched today.
        let mut leads = Vec::new();
        for name in ["Never touched", "Touched long ago", "Touched today"] {
            let made = request
                .post("/api/leads")
                .json(&json!({ "display_name": name, "source": "web" }))
                .await;
            let text = made.text();
            let lead: Value = serde_json::from_str(&text).unwrap();
            leads.push(
                lead["pid"]
                    .as_str()
                    .unwrap_or_else(|| panic!("{text}"))
                    .to_string(),
            );
        }
        sqlx::query("UPDATE leads SET created_at = now() - interval '40 days'")
            .execute(pool)
            .await
            .unwrap();
        for (pid, days_ago) in [(&leads[1], 45_i64), (&leads[2], 0)] {
            request
                .post("/api/activities")
                .json(&json!({ "subject_kind": "lead", "subject_pid": pid,
                               "kind": "call", "summary": "Rang them", "actor_ref": a_user() }))
                .await
                .assert_status_ok();
            sqlx::query(
                "UPDATE activities SET occurred_at = now() - make_interval(days => $2::int) \
                 WHERE subject_pid = $1::uuid",
            )
            .bind(pid)
            .bind(days_ago as i32)
            .execute(pool)
            .await
            .unwrap();
        }

        let hygiene: Value = request
            .get("/api/insights/pipeline-hygiene?days=30")
            .await
            .json();
        let findings = hygiene["findings"].as_array().unwrap();
        let by_rule =
            |rule: &str| -> Vec<&Value> { findings.iter().filter(|f| f["rule"] == rule).collect() };
        let past = by_rule("open_deal_past_expected_close");
        assert_eq!(past.len(), 1, "{hygiene}");
        assert_eq!(past[0]["deal"]["pid"], overdue_pid);
        assert_eq!(past[0]["expected_close_on"], "2020-01-31");
        assert!(by_rule("open_deal_without_expected_close").is_empty());
        let unworked: Vec<&str> = by_rule("unworked_lead")
            .iter()
            .map(|f| f["lead_pid"].as_str().unwrap())
            .collect();
        assert!(
            unworked.contains(&leads[0].as_str()),
            "never touched: {hygiene}"
        );
        assert!(
            unworked.contains(&leads[1].as_str()),
            "touched long ago: {hygiene}"
        );
        assert!(
            !unworked.contains(&leads[2].as_str()),
            "touched today: {hygiene}"
        );
        assert!(by_rule("unworked_lead")[0]["score"].is_number());

        // Lost deals are counted per reason, the reason kept as it was written.
        for (name, reason) in [("A", "price"), ("B", "price"), ("C", "timing")] {
            let deal: Value = request
                .post("/api/deals")
                .json(&json!({ "name": name, "pipeline_pid": pipeline_pid,
                               "amount_minor": 1_000_i64, "currency": "GBP" }))
                .await
                .json();
            request
                .post(&format!(
                    "/api/deals/{}/stage",
                    deal["pid"].as_str().unwrap()
                ))
                .json(&json!({ "stage_pid": stages[3], "lost_reason": reason }))
                .await
                .assert_status_ok();
        }
        let pack: Value = request.get("/api/insights/executive").await.json();
        assert_eq!(pack["deals_lost"], 3, "{pack}");
        assert_eq!(pack["lost_reasons"]["price"], 2, "{pack}");
        assert_eq!(pack["lost_reasons"]["timing"], 1, "{pack}");
    })
    .await;
}

/// A window or page size outside its range is refused with a `422` that names the figure and never
/// the value; it is not moved to a bound or read as a default (DAYS-1, LIMIT-1).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_window_or_page_size_out_of_range_is_refused() {
    request::<App, _, _>(|request, _ctx| async move {
        let contact_pid = seed_contact!(&request, "Ranged Contact").await;
        for path in [
            "/api/insights/stale-deals?days=0".to_string(),
            "/api/insights/members?days=366".to_string(),
            "/api/insights/cadence?days=9999".to_string(),
            "/api/insights/memberships?days=36500".to_string(),
            "/api/dashboards/activity?days=0".to_string(),
            "/api/dashboards/activity?days=366".to_string(),
            format!("/api/contacts/{contact_pid}/duplicates?limit=0"),
            format!("/api/contacts/{contact_pid}/duplicates?limit=101"),
        ] {
            let refused = request.get(&path).await;
            refused.assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
            let body = refused.text();
            let figure = if path.contains("limit") {
                "limit"
            } else {
                "days"
            };
            assert!(
                body.contains(&format!("{figure} must be from 1 to")),
                "{path}: {body}"
            );
        }
        // A window bound that cannot be read, or a window that ends before it starts, is refused
        // and named; it is not read as the default window.
        for (path, said) in [
            ("/api/insights/executive?to=yesterday", "to must be a date"),
            (
                "/api/insights/executive?from=2026-13-01",
                "from must be a date",
            ),
            (
                "/api/insights/executive?from=2026-02-01&to=2026-01-01",
                "from must not be after to",
            ),
        ] {
            let refused = request.get(path).await;
            refused.assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
            assert!(refused.text().contains(said), "{path}: {}", refused.text());
        }
        request
            .get("/api/insights/executive?from=2026-01-01&to=2026-01-31")
            .await
            .assert_status_ok();
        for path in [
            "/api/insights/stale-deals?days=1".to_string(),
            "/api/insights/stale-deals?days=365".to_string(),
            "/api/dashboards/activity?days=365".to_string(),
            format!("/api/contacts/{contact_pid}/duplicates?limit=100"),
        ] {
            request.get(&path).await.assert_status_ok();
        }
    })
    .await;
}

/// The stuck list (CRM-T317): an open ticket untouched for the days asked shows, longest idle
/// first; touching it (an activity) takes it off; a resolved one never shows; and the days are
/// refused outside 1 to 365.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_stuck_list_shows_tickets_nothing_has_touched_for_the_days_asked() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let made = |title: &'static str| {
            let request = &request;
            async move {
                let made: Value = request.post("/api/tickets").json(&json!({ "title": title })).await.json();
                made["pid"].as_str().unwrap().to_string()
            }
        };
        let (older, old, fresh, done) =
            (made("Older").await, made("Old").await, made("Fresh").await, made("Done").await);
        request
            .post(&format!("/api/tickets/{done}/status"))
            .json(&json!({ "to": "resolved" }))
            .await
            .assert_status_ok();
        for (pid, ago) in [(&older, 20), (&old, 10), (&done, 30)] {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "ALTER TABLE tickets DISABLE TRIGGER USER; \
                 UPDATE tickets SET updated_at = now() - interval '{ago} days' WHERE pid = '{pid}'; \
                 ALTER TABLE tickets ENABLE TRIGGER USER;"
            )))
            .execute(pool)
            .await
            .unwrap();
        }
        let stuck = |days: u32| {
            let request = &request;
            async move {
                let list: Value = request
                    .get(&format!("/api/insights/stuck-tickets?days={days}"))
                    .await
                    .json();
                list["tickets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|t| t["pid"].as_str().map(str::to_string))
                    .collect::<Vec<String>>()
            }
        };
        let seven = stuck(7).await;
        let ours: Vec<&String> = seven.iter().filter(|p| [&older, &old, &fresh, &done].contains(p)).collect();
        assert_eq!(ours, [&older, &old], "longest idle first, no fresh or resolved ticket");
        assert_eq!(
            stuck(15).await.iter().filter(|p| [&older, &old].contains(p)).count(),
            1,
            "only the older at fifteen days"
        );
        // An activity is a touch: the old ticket leaves the list.
        request
            .post("/api/activities")
            .json(&json!({ "subject_kind": "ticket", "subject_pid": old, "kind": "note",
                           "summary": "Looked at it" }))
            .await
            .assert_status_ok();
        assert!(!stuck(7).await.contains(&old));
        for bad in [0, 366] {
            request
                .get(&format!("/api/insights/stuck-tickets?days={bad}"))
                .await
                .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        }
    })
    .await;
}

/// CRM-R117: a window given as dates is the caller's days, not UTC's. A deadline at 03:00 UTC on
/// 1 February 2023 is still 31 January in Lima and already 1 February in UTC and Kiritimati.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_window_of_dates_is_the_caller_s_days() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let made: Value = request.post("/api/tickets").json(&json!({ "title": "Edge" })).await.json();
        let pid = made["pid"].as_str().unwrap().to_string();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "ALTER TABLE tickets DISABLE TRIGGER USER; \
             UPDATE tickets SET first_response_due_at = '2023-02-01T03:00:00Z', \
               first_responded_at = '2023-02-01T02:00:00Z', resolution_due_at = '2023-06-01T12:00:00Z' \
             WHERE pid = '{pid}'; \
             ALTER TABLE tickets ENABLE TRIGGER USER;"
        )))
        .execute(pool)
        .await
        .unwrap();
        let met = |zone: Option<&'static str>, window: &'static str| {
            let request = &request;
            async move {
                let mut asked = request.get(&format!("/api/insights/sla-attainment?{window}"));
                if let Some(zone) = zone {
                    asked = asked.add_header("crm-time-zone", zone);
                }
                let view: Value = asked.await.json();
                view["first_response"]["met"].as_i64().unwrap()
            }
        };
        let january = "from=2023-01-01&to=2023-01-31";
        let february = "from=2023-02-01&to=2023-02-28";
        // No zone named: the organization's, which is UTC here.
        assert_eq!((met(None, january).await, met(None, february).await), (0, 1));
        assert_eq!(
            (met(Some("America/Lima"), january).await, met(Some("America/Lima"), february).await),
            (1, 0)
        );
        assert_eq!(met(Some("Pacific/Kiritimati"), february).await, 1);
        // A name that is no zone is the organization's, as for "today".
        assert_eq!(met(Some("Mars/Olympus"), february).await, 1);
        // An instant is an instant in any zone.
        let exact = "from=2023-02-01T02:59:00Z&to=2023-02-01T03:01:00Z";
        assert_eq!(met(Some("America/Lima"), exact).await, 1);
    })
    .await;
}

/// Service level attainment over a window (CRM-T315): a deadline due in the window is met, missed or,
/// while a waiting ticket's clock is stopped short of it, not yet decided; the share met is of those
/// decided, a deleted ticket is not counted, and a window that cannot be read is refused.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn attainment_counts_the_deadlines_due_in_the_window() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let made = |title: &'static str| {
            let request = &request;
            async move {
                let made: Value = request.post("/api/tickets").json(&json!({ "title": title })).await.json();
                made["pid"].as_str().unwrap().to_string()
            }
        };
        let (answered, late, waiting, gone) =
            (made("Answered").await, made("Late").await, made("Waiting").await, made("Gone").await);
        // A window in 2025, before any other test's deadlines.
        for (pid, set) in [
            (&answered, "first_response_due_at = '2025-01-10T12:00:00Z', first_responded_at = '2025-01-09T12:00:00Z', \
                         resolution_due_at = '2025-01-20T12:00:00Z'"),
            (&late, "first_response_due_at = '2025-01-11T12:00:00Z', first_responded_at = '2025-01-12T12:00:00Z', \
                     resolution_due_at = '2025-03-01T12:00:00Z'"),
            (&waiting, "status = 'pending', paused_at = '2025-01-05T12:00:00Z', \
                        first_response_due_at = '2025-01-15T12:00:00Z', resolution_due_at = '2025-03-01T12:00:00Z'"),
            (&gone, "first_response_due_at = '2025-01-12T12:00:00Z', deleted_at = now()"),
        ] {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "ALTER TABLE tickets DISABLE TRIGGER USER; \
                 UPDATE tickets SET {set} WHERE pid = '{pid}'; \
                 ALTER TABLE tickets ENABLE TRIGGER USER;"
            )))
            .execute(pool)
            .await
            .unwrap();
        }
        let view: Value = request
            .get("/api/insights/sla-attainment?from=2025-01-01&to=2025-01-31")
            .await
            .json();
        assert_eq!(view["first_response"]["met"], 1, "{view}");
        assert_eq!(view["first_response"]["missed"], 1, "{view}");
        assert_eq!(view["first_response"]["undecided"], 1, "the waiting ticket's clock stopped: {view}");
        assert_eq!(view["first_response"]["attained"]["numerator"], 1);
        assert_eq!(view["first_response"]["attained"]["denominator"], 2);
        assert_eq!(view["first_response"]["attained"]["value"], 0.5);
        assert_eq!(view["resolution"]["met"], 0, "{view}");
        assert_eq!(view["resolution"]["missed"], 1, "{view}");
        assert_eq!(view["resolution"]["attained"]["value"], 0.0);
        let listed: Vec<(String, String, String)> = view["deadlines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| {
                (
                    d["pid"].as_str().unwrap().to_string(),
                    d["measure"].as_str().unwrap().to_string(),
                    d["outcome"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        let row = |pid: &String, measure: &str, outcome: &str| {
            (pid.clone(), measure.to_string(), outcome.to_string())
        };
        assert_eq!(
            listed,
            [
                row(&answered, "first_response", "met"),
                row(&late, "first_response", "missed"),
                row(&waiting, "first_response", "undecided"),
                row(&answered, "resolution", "missed"),
            ],
            "earliest due first, the deleted ticket not counted"
        );
        // Nothing decided is no share at all, never 0% or 100%.
        let empty: Value = request
            .get("/api/insights/sla-attainment?from=2024-01-01&to=2024-01-31")
            .await
            .json();
        assert!(empty["first_response"]["attained"]["value"].is_null(), "{empty}");
        assert_eq!(empty["deadlines"], json!([]));
        for bad in ["from=2025-02-01&to=2025-01-01", "from=yesterday", "to=2025-13-01"] {
            request
                .get(&format!("/api/insights/sla-attainment?{bad}"))
                .await
                .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        }
    })
    .await;
}

/// CRM-T417: the executive pack counts the tickets resolved and the campaigns started in its window,
/// whether a campaign was started by its run or by a status change.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_executive_pack_counts_resolved_tickets_and_started_campaigns() {
    request::<App, _, _>(|request, _ctx| async move {
        let before: Value = request.get("/api/insights/executive").await.json();
        let ticket: Value = request
            .post("/api/tickets")
            .json(&json!({ "title": "Printer", "priority": "normal" }))
            .await
            .json();
        let pid = ticket["pid"].as_str().unwrap();
        request
            .post(&format!("/api/tickets/{pid}/status"))
            .json(&json!({ "to": "resolved" }))
            .await
            .assert_status_ok();
        let segment: Value = request
            .post("/api/segments")
            .json(&json!({ "name": "Everyone", "filter": {} }))
            .await
            .json();
        for by_run in [true, false] {
            let campaign: Value = request
                .post("/api/campaigns")
                .json(&json!({
                    "name": format!("Started by run: {by_run}"),
                    "currency": "GBP",
                    "segment_pid": segment["pid"],
                }))
                .await
                .json();
            let path = format!("/api/campaigns/{}", campaign["pid"].as_str().unwrap());
            request
                .post(&format!("{path}/status"))
                .json(&json!({ "to": "scheduled" }))
                .await
                .assert_status_ok();
            if by_run {
                request
                    .post(&format!("{path}/run"))
                    .await
                    .assert_status_ok();
            } else {
                request
                    .post(&format!("{path}/status"))
                    .json(&json!({ "to": "running" }))
                    .await
                    .assert_status_ok();
            }
        }
        let after: Value = request.get("/api/insights/executive").await.json();
        let grew = |field: &str| after[field].as_u64().unwrap() - before[field].as_u64().unwrap();
        assert_eq!(grew("tickets_resolved"), 1, "{after}");
        assert_eq!(grew("campaigns_started"), 2, "{after}");
    })
    .await;
}

/// CRM-T427: a ticket answered in time is not late for its first response, nor at risk of it, and a
/// ticket with both deadlines close is one ticket at risk.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_sla_register_leaves_out_an_answered_first_response() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let agent = a_user();
        for (title, set) in [
            (
                "Answered in time",
                "first_responded_at = now() - interval '4 hours', \
                 first_response_due_at = now() - interval '3 hours', \
                 resolution_due_at = now() + interval '2 days'",
            ),
            (
                "Answered, due soon",
                "first_responded_at = now(), first_response_due_at = now() + interval '1 hour', \
                 resolution_due_at = now() + interval '2 days'",
            ),
            (
                "Both due soon",
                "first_response_due_at = now() + interval '1 hour', \
                 resolution_due_at = now() + interval '2 hours'",
            ),
            (
                "Answered late",
                "first_responded_at = now() - interval '2 hours 59 minutes', \
                 first_response_due_at = now() - interval '5 hours', \
                 resolution_due_at = now() + interval '2 days'",
            ),
        ] {
            request
                .post("/api/tickets")
                .json(&json!({ "title": title, "assignee_ref": agent }))
                .await
                .assert_status_ok();
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE tickets SET {set} WHERE title = $1"
            )))
            .bind(title)
            .execute(pool)
            .await
            .unwrap();
        }
        let sla: Value = request.get("/api/insights/sla").await.json();
        let late: Vec<(&str, i64)> = sla["breaches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| {
                (
                    b["title"].as_str().unwrap(),
                    b["overdue_hours"].as_i64().unwrap(),
                )
            })
            .collect();
        // Late by the two hours it took past the deadline, not by the five since.
        assert_eq!(late, [("Answered late", 2)], "{sla}");
        let theirs = &sla["workload"][0];
        assert_eq!(theirs["open"], 4, "{sla}");
        assert_eq!(theirs["breached"], 1, "{sla}");
        assert_eq!(theirs["at_risk_4h"], 1, "{sla}");
    })
    .await;
}

/// CRM-T427: past 200 snapshots the trend keeps the newest, oldest first.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_forecast_trend_keeps_the_newest_snapshots() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        sqlx::raw_sql(
            "INSERT INTO forecast_snapshots (pid, taken_on, totals) \
             SELECT gen_random_uuid(), DATE '2026-01-01' + n, '{}' FROM generate_series(1, 205) n",
        )
        .execute(pool)
        .await
        .unwrap();
        let trends: Value = request.get("/api/insights/forecast-trends").await.json();
        let days: Vec<&str> = trends["series"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["taken_on"].as_str().unwrap())
            .collect();
        assert_eq!(days.len(), 200);
        // Day 6 to day 205 after 1 January.
        assert_eq!((days[0], days[199]), ("2026-01-07", "2026-07-25"));
    })
    .await;
}

/// Contact load (CRM-T324, idea 8): counts activities, sent emails, and opened tickets per
/// visible contact in the window, orders busiest first, flags contacts at or above threshold,
/// and refuses out-of-range bounds.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn contact_load_counts_touches_across_teams_and_flags_over_threshold() {
    request::<App, _, _>(|request, _ctx| async move {
        let busy = seed_contact!(&request, "Busy Partner").await;
        let light = seed_contact!(&request, "Light Partner").await;
        let _untouched = seed_contact!(&request, "Untouched Partner").await;

        // 2 activities + 1 ticket on busy (= 3 touches), 1 activity on light (= 1 touch).
        for summary in ["Check-in call", "Follow-up email"] {
            request
                .post("/api/activities")
                .json(&json!({
                    "subject_kind": "contact",
                    "subject_pid": busy,
                    "kind": "note",
                    "summary": summary
                }))
                .await
                .assert_status_ok();
        }
        request
            .post("/api/tickets")
            .json(&json!({ "title": "Partner question", "contact_pid": busy }))
            .await
            .assert_status_ok();
        request
            .post("/api/activities")
            .json(&json!({
                "subject_kind": "contact",
                "subject_pid": light,
                "kind": "note",
                "summary": "Intro"
            }))
            .await
            .assert_status_ok();

        let view: Value = request
            .get("/api/insights/contact-load?days=30&threshold=3")
            .await
            .json();
        assert_eq!(view["window_days"], 30, "{view}");
        assert_eq!(view["threshold"], 3, "{view}");
        assert_eq!(view["over_threshold_count"], 1, "{view}");
        let contacts = view["contacts"].as_array().unwrap();
        assert_eq!(contacts.len(), 2, "{view}");
        assert_eq!(contacts[0]["pid"], busy);
        assert_eq!(contacts[0]["activities"], 2);
        assert_eq!(contacts[0]["tickets_opened"], 1);
        assert_eq!(contacts[0]["total_touches"], 3);
        assert_eq!(contacts[0]["over_threshold"], true);
        assert_eq!(contacts[1]["pid"], light);
        assert_eq!(contacts[1]["total_touches"], 1);
        assert_eq!(contacts[1]["over_threshold"], false);

        // Out-of-range threshold and days are refused with 422.
        request
            .get("/api/insights/contact-load?threshold=0")
            .await
            .assert_status_unprocessable_entity();
        request
            .get("/api/insights/contact-load?days=400")
            .await
            .assert_status_unprocessable_entity();
    })
    .await;
}

/// CRM-T332 / CRM-R78: a small group below `min_cell_size` stays suppressed consistently across
/// every suppressing aggregate view (`POST /api/reports/run`, `GET /api/insights/ticket-themes`,
/// and `GET /api/insights/leadership-outcomes`).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn small_group_stays_suppressed_across_reports_ticket_themes_and_leadership_outcomes() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        sqlx::raw_sql("DELETE FROM tickets")
            .execute(pool)
            .await
            .unwrap();

        let _restore = super::no_suppression_restore();
        contact_relationship_management::settings::update(|s| s.min_cell_size = 5);

        request
            .put("/api/ticket-themes")
            .json(&json!({ "key": "rare_clinic", "label": "Rare Clinic", "active": true }))
            .await
            .assert_status_ok();

        // Seed only 2 tickets in the rare group (below min_cell_size = 5).
        for n in 1..=2 {
            let made: Value = request
                .post("/api/tickets")
                .json(&json!({
                    "title": format!("Rare clinic case {n}"),
                    "priority": "urgent",
                    "channel": "web"
                }))
                .await
                .json();
            let pid = made["pid"].as_str().unwrap();
            request
                .put(&format!("/api/tickets/{pid}/theme"))
                .json(&json!({ "theme_key": "rare_clinic" }))
                .await
                .assert_status_ok();
        }

        // 1. Report builder suppresses the 2-ticket priority cell.
        let report: Value = request
            .post("/api/reports/run")
            .json(&json!({
                "kind": "ticket",
                "group_by": "priority",
                "measure": "count"
            }))
            .await
            .json();
        assert!(report["rows"].as_array().unwrap().is_empty(), "{report}");
        assert_eq!(report["suppressed"], 1, "{report}");

        // 2. Ticket theme recurrence suppresses the 2-ticket theme.
        let themes: Value = request.get("/api/insights/ticket-themes").await.json();
        assert!(themes["themes"].as_array().unwrap().is_empty(), "{themes}");
        assert_eq!(themes["suppressed"], 1, "{themes}");

        // 3. Leadership pack outcomes suppresses the 2-ticket returning theme.
        let outcomes: Value = request
            .get("/api/insights/leadership-outcomes")
            .await
            .json();
        assert!(
            outcomes["themes_returned"]["themes"]
                .as_array()
                .unwrap()
                .is_empty(),
            "{outcomes}"
        );
        assert_eq!(outcomes["themes_returned"]["suppressed"], 1, "{outcomes}");
    })
    .await;
}

/// CRM-T383 / CRM-R117: `GET /api/insights/executive` and `GET /api/insights/leadership-outcomes`
/// resolve date-only `?from=&to=` windows in the caller's time zone (`CRM-Time-Zone`) across
/// date-line zones on different calendar days (`America/Lima` vs `Pacific/Kiritimati`) AND across
/// both `Europe/London` summer-time transitions (23-hour spring-forward day `2025-03-30` and
/// 25-hour fall-back day `2025-10-26`).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn executive_and_leadership_outcomes_respect_multi_zone_and_dst_windows() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let (pipeline_pid, stages) = super::seed_pipeline!(&request).await;

        // Helper: create a won deal and stamp `closed_at`, plus a ticket reopening at the same instant.
        let plant = |name: &'static str, instant: &'static str| {
            let request = &request;
            let pipeline_pid = pipeline_pid.clone();
            let won_stage = stages[2].clone();
            async move {
                let deal: Value = request
                    .post("/api/deals")
                    .json(&json!({
                        "name": name,
                        "pipeline_pid": pipeline_pid,
                        "amount_minor": 1000,
                        "currency": "GBP"
                    }))
                    .await
                    .json();
                let deal_pid = deal["pid"].as_str().unwrap().to_string();
                request
                    .post(&format!("/api/deals/{deal_pid}/stage"))
                    .json(&json!({ "stage_pid": won_stage }))
                    .await
                    .assert_status_ok();
                sqlx::query("UPDATE deals SET closed_at = $1::timestamptz WHERE pid = $2::uuid")
                    .bind(instant)
                    .bind(&deal_pid)
                    .execute(pool)
                    .await
                    .unwrap();

                let ticket: Value = request
                    .post("/api/tickets")
                    .json(&json!({ "title": name }))
                    .await
                    .json();
                let ticket_pid = ticket["pid"].as_str().unwrap().to_string();
                sqlx::query(
                    "INSERT INTO ticket_reopenings (ticket_pid, resolved_at, reopened_at) \
                     VALUES ($1::uuid, $2::timestamptz - interval '1 hour', $2::timestamptz)",
                )
                .bind(&ticket_pid)
                .bind(instant)
                .execute(pool)
                .await
                .unwrap();
            }
        };

        // 1. Cross-date-line boundary: 2025-02-01T03:00:00Z is 2025-01-31 in America/Lima (UTC-5)
        //    and already 2025-02-01 in UTC and Pacific/Kiritimati (UTC+14).
        plant("Date-line deal", "2025-02-01T03:00:00Z").await;

        // 2. Europe/London spring forward (2025-03-30 is 23 hours: 00:00Z..23:00Z):
        //    2025-03-30T23:30:00Z is already 2025-03-31 00:30 BST in Europe/London,
        //    while still 2025-03-30 in UTC and America/Lima.
        plant("Spring-forward deal", "2025-03-30T23:30:00Z").await;

        // 3. Europe/London fall back (2025-10-26 is 25 hours: 2025-10-25T23:00Z..2025-10-26T24:00Z):
        //    BOTH 2025-10-25T23:30:00Z (00:30 BST) AND 2025-10-26T23:30:00Z (23:30 GMT) belong to
        //    2025-10-26 in Europe/London, whereas UTC splits them across 2025-10-25 and 2025-10-26.
        plant("Fall-back early", "2025-10-25T23:30:00Z").await;
        plant("Fall-back late", "2025-10-26T23:30:00Z").await;

        let exec_won = |zone: &'static str, from: &'static str, to: &'static str| {
            let request = &request;
            async move {
                let view: Value = request
                    .get(&format!("/api/insights/executive?from={from}&to={to}"))
                    .add_header("crm-time-zone", zone)
                    .await
                    .json();
                view["deals_won"].as_u64().unwrap()
            }
        };
        let reopened_in = |zone: &'static str, from: &'static str, to: &'static str| {
            let request = &request;
            async move {
                let view: Value = request
                    .get(&format!(
                        "/api/insights/leadership-outcomes?from={from}&to={to}"
                    ))
                    .add_header("crm-time-zone", zone)
                    .await
                    .json();
                assert_eq!(view["time_zone"], zone, "{view}");
                view["reopened_count"].as_u64().unwrap()
            }
        };

        // Cross-date-line check (America/Lima vs Pacific/Kiritimati).
        assert_eq!(
            exec_won("America/Lima", "2025-01-31", "2025-01-31").await,
            1
        );
        assert_eq!(
            exec_won("America/Lima", "2025-02-01", "2025-02-01").await,
            0
        );
        assert_eq!(
            exec_won("Pacific/Kiritimati", "2025-02-01", "2025-02-01").await,
            1
        );
        assert_eq!(
            reopened_in("America/Lima", "2025-01-31", "2025-01-31").await,
            1
        );
        assert_eq!(
            reopened_in("Pacific/Kiritimati", "2025-02-01", "2025-02-01").await,
            1
        );

        // Spring-forward 23-hour day (2025-03-30 in Europe/London vs UTC).
        assert_eq!(
            exec_won("Europe/London", "2025-03-30", "2025-03-30").await,
            0
        );
        assert_eq!(
            exec_won("Europe/London", "2025-03-31", "2025-03-31").await,
            1
        );
        assert_eq!(exec_won("UTC", "2025-03-30", "2025-03-30").await, 1);
        assert_eq!(
            reopened_in("Europe/London", "2025-03-30", "2025-03-30").await,
            0
        );
        assert_eq!(
            reopened_in("Europe/London", "2025-03-31", "2025-03-31").await,
            1
        );

        // Fall-back 25-hour day (2025-10-26 in Europe/London holds both instants; UTC splits them).
        assert_eq!(
            exec_won("Europe/London", "2025-10-25", "2025-10-25").await,
            0
        );
        assert_eq!(
            exec_won("Europe/London", "2025-10-26", "2025-10-26").await,
            2
        );
        assert_eq!(exec_won("UTC", "2025-10-25", "2025-10-25").await, 1);
        assert_eq!(exec_won("UTC", "2025-10-26", "2025-10-26").await, 1);
        assert_eq!(
            reopened_in("Europe/London", "2025-10-26", "2025-10-26").await,
            2
        );
        assert_eq!(reopened_in("UTC", "2025-10-26", "2025-10-26").await, 1);
    })
    .await;
}

/// CRM-T383 / CRM-R117: `GET /api/insights/engagement` month buckets reflect summer time (BST,
/// UTC+1) vs winter time (GMT, UTC+0) in `Europe/London` as well as cross-date-line zones
/// (`America/Lima` vs `Pacific/Kiritimati`).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn engagement_months_reflect_summer_and_winter_time_in_london_and_date_line_zones() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let (year, month): (i32, i32) = sqlx::query_as(
            "SELECT EXTRACT(YEAR FROM now() AT TIME ZONE 'UTC')::int, \
                    EXTRACT(MONTH FROM now() AT TIME ZONE 'UTC')::int",
        )
        .fetch_one(pool)
        .await
        .unwrap();

        // Pick the latest past July 31 23:30 UTC (always BST = UTC+1 in Europe/London) and the
        // latest past January 31 23:30 UTC (always GMT = UTC+0 in Europe/London), both within 365d.
        let summer_year = if month > 7 { year } else { year - 1 };
        let winter_year = if month > 1 { year } else { year - 1 };
        let summer_at = format!("{summer_year}-07-31T23:30:00Z");
        let winter_at = format!("{winter_year}-01-31T23:30:00Z");

        let contact = seed_contact!(&request, "DST Engagement Contact").await;
        let summer_rec = format!("person:{}", uuid::Uuid::new_v4());
        let winter_rec = format!("person:{}", uuid::Uuid::new_v4());

        for (at, rec) in [(&summer_at, &summer_rec), (&winter_at, &winter_rec)] {
            request
                .post("/api/activities")
                .json(&json!({
                    "subject_kind": "contact",
                    "subject_pid": contact,
                    "kind": "call",
                    "summary": "DST month boundary check",
                    "occurred_at": at,
                    "actor_ref": rec
                }))
                .await
                .assert_status_ok();
        }

        let set_zone = |zone: &'static str| {
            let request = &request;
            async move {
                request
                    .put("/api/settings/organization")
                    .json(&json!({ "time_zone": zone, "fiscal_year_start_month": 1 }))
                    .await
                    .assert_status_ok();
                let view: Value = request
                    .get("/api/insights/engagement?days=365")
                    .await
                    .json();
                assert_eq!(view["time_zone"], zone, "{view}");
                view
            }
        };

        // Europe/London: July 31 23:30Z is already August (BST UTC+1), while January 31 23:30Z
        // stays in January (GMT UTC+0).
        let london = set_zone("Europe/London").await;
        assert_eq!(
            london["per_recorder_month"][format!("{summer_rec} {summer_year}-08")],
            1,
            "{london}"
        );
        assert_eq!(
            london["per_recorder_month"][format!("{winter_rec} {winter_year}-01")],
            1,
            "{london}"
        );

        // America/Lima (UTC-5): both stay in July / January.
        let lima = set_zone("America/Lima").await;
        assert_eq!(
            lima["per_recorder_month"][format!("{summer_rec} {summer_year}-07")],
            1,
            "{lima}"
        );
        assert_eq!(
            lima["per_recorder_month"][format!("{winter_rec} {winter_year}-01")],
            1,
            "{lima}"
        );

        // Pacific/Kiritimati (UTC+14): both cross into August / February.
        let kiritimati = set_zone("Pacific/Kiritimati").await;
        assert_eq!(
            kiritimati["per_recorder_month"][format!("{summer_rec} {summer_year}-08")],
            1,
            "{kiritimati}"
        );
        assert_eq!(
            kiritimati["per_recorder_month"][format!("{winter_rec} {winter_year}-02")],
            1,
            "{kiritimati}"
        );

        // Restore organization default zone.
        let _ = set_zone("UTC").await;
    })
    .await;
}

/// An insight answer larger than the response cache takes is served whole, uncached: before, it
/// was a `500`.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_large_insight_answer_is_served_whole() {
    request::<App, _, _>(|request, ctx| async move {
        let (pipeline_pid, _stages) = seed_pipeline!(&request).await;
        request
            .post("/api/deals")
            .json(&json!({ "name": "Seed", "pipeline_pid": pipeline_pid,
                            "amount_minor": 1_i64, "currency": "GBP" }))
            .await
            .assert_status_ok();
        // 1,500 more deals with long names: well over 1 MiB of answer.
        sqlx::raw_sql(
            "INSERT INTO deals (pid, pipeline_pid, stage_pid, name, amount_minor, currency) \
             SELECT gen_random_uuid(), pipeline_pid, stage_pid, repeat('n', 1000), amount_minor, \
             currency FROM deals, generate_series(1, 1500) WHERE deals.deleted_at IS NULL",
        )
        .execute(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();
        for _ in 0..2 {
            let answer = request.get("/api/insights/stale-deals?days=1").await;
            answer.assert_status_ok();
            assert!(answer.as_bytes().len() > 1024 * 1024, "the answer is large");
            assert_eq!(answer.json::<Value>()["open_deals"], 1501);
        }
    })
    .await;
}

/// The `Link: rel="next"` target of a response.
fn next_link(link: Option<axum::http::HeaderValue>) -> Option<String> {
    let link = link?;
    let link = link.to_str().unwrap();
    Some(
        link.strip_prefix('<')
            .unwrap()
            .split('>')
            .next()
            .unwrap()
            .to_string(),
    )
}

/// The two insight lists that can be long are read in pages when the caller asks: `limit` and the
/// signed `cursor` of `Link: rel="next"`. Without them the whole list comes back, as before.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn stale_deals_and_followups_can_be_read_in_pages() {
    request::<App, _, _>(|request, _ctx| async move {
        let (pipeline_pid, _stages) = seed_pipeline!(&request).await;
        for name in ["One", "Two", "Three"] {
            request
                .post("/api/deals")
                .json(&json!({ "name": name, "pipeline_pid": pipeline_pid,
                                "amount_minor": 1_i64, "currency": "GBP" }))
                .await
                .assert_status_ok();
        }
        let contact = seed_contact!(&request, "Paged Followups").await;
        for due in ["2000-01-01", "2000-01-02", "2000-01-03"] {
            request
                .post("/api/activities")
                .json(&json!({ "subject_kind": "contact", "subject_pid": contact,
                                "kind": "task", "summary": due, "due_on": due }))
                .await
                .assert_status_ok();
        }

        let whole = request.get("/api/insights/stale-deals").await;
        assert!(next_link(whole.maybe_header(axum::http::header::LINK)).is_none());
        assert_eq!(whole.json::<Value>()["deals"].as_array().unwrap().len(), 3);

        let first = request.get("/api/insights/stale-deals?limit=2").await;
        let body: Value = first.json();
        assert_eq!(body["deals"].as_array().unwrap().len(), 2, "{body}");
        assert_eq!(body["open_deals"], 3, "the counts are of the whole list");
        let second = request
            .get(&next_link(first.maybe_header(axum::http::header::LINK)).expect("a next page"))
            .await;
        assert!(next_link(second.maybe_header(axum::http::header::LINK)).is_none());
        let rest: Value = second.json();
        assert_eq!(rest["deals"].as_array().unwrap().len(), 1, "{rest}");
        assert_ne!(rest["deals"][0]["pid"], body["deals"][0]["pid"]);
        assert_ne!(rest["deals"][0]["pid"], body["deals"][1]["pid"]);

        let first = request.get("/api/insights/followups?limit=2").await;
        let body: Value = first.json();
        assert_eq!(body["overdue"].as_array().unwrap().len(), 2, "{body}");
        assert_eq!(body["overdue"][0]["summary"], "2000-01-01");
        let second = request
            .get(&next_link(first.maybe_header(axum::http::header::LINK)).expect("a next page"))
            .await;
        assert!(next_link(second.maybe_header(axum::http::header::LINK)).is_none());
        let rest: Value = second.json();
        assert_eq!(rest["overdue"].as_array().unwrap().len(), 1, "{rest}");
        assert_eq!(rest["overdue"][0]["summary"], "2000-01-03");

        for bad in [
            "/api/insights/stale-deals?limit=0",
            "/api/insights/stale-deals?limit=1001",
            "/api/insights/followups?limit=0",
            "/api/insights/followups?cursor=made-up",
        ] {
            request.get(bad).await.assert_status_unprocessable_entity();
        }
    })
    .await;
}

/// A reopened deal's time in its stage is counted from the reopening, not from before it closed.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_reopened_deal_ages_from_its_reopening() {
    request::<App, _, _>(|request, ctx| async move {
        let (pipeline_pid, stages) = seed_pipeline!(&request).await;
        let deal: Value = request
            .post("/api/deals")
            .json(&json!({ "name": "Back again", "pipeline_pid": pipeline_pid,
                            "amount_minor": 1_i64, "currency": "GBP" }))
            .await
            .json();
        let pid = deal["pid"].as_str().unwrap().to_string();
        sqlx::raw_sql(
            "UPDATE deals SET created_at = now() - interval '30 days' WHERE deleted_at IS NULL",
        )
        .execute(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();
        request
            .post(&format!("/api/deals/{pid}/stage"))
            .json(&json!({ "stage_pid": stages[2] }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/deals/{pid}/reopen"))
            .json(&json!({ "reason": "signed by mistake" }))
            .await
            .assert_status_ok();
        let view: Value = request.get("/api/insights/stale-deals?days=7").await.json();
        assert_eq!(view["deals"][0]["days_in_stage"], 0, "{view}");
        assert_eq!(view["stale_deals"], 0, "{view}");
    })
    .await;
}
