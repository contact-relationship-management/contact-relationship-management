//! The organization's calendar (CRM-T171): its time zone for "today" and report months, and its
//! fiscal year for fiscal quarters and years.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use serde_json::{Value, json};
use serial_test::serial;
use sqlx::Row as _;

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn commercial_sender_settings_are_partial_validated_and_audited_without_the_address() {
    request::<App, _, _>(|request, ctx| async move {
        let path = "/api/settings/organization";
        let base = json!({"time_zone":"UTC", "fiscal_year_start_month":1});
        let mut input = base.clone();
        input["stalled_after_days"] = json!(29);
        input["sender_name"] = json!("商".repeat(200));
        input["postal_address"] = json!("一丁目\n東京");
        input["contact_link"] = json!("reply@example.test");
        let set: Value = request.put(path).json(&input).await.json();
        for key in ["sender_name", "postal_address", "contact_link"] {
            assert_eq!(set[key], input[key], "{set}");
        }
        let mut invalid = input.clone();
        invalid["sender_name"] = json!("x".repeat(201));
        invalid["postal_address"] = json!("x".repeat(1025));
        invalid["contact_link"] = json!("a".repeat(501));
        let bad = request.put(path).json(&invalid).await;
        bad.assert_status_unprocessable_entity();
        let details = bad.text();
        for field in ["sender_name", "postal_address", "contact_link"] {
            assert!(details.contains(field), "{details}");
        }
        for (field, bad) in [("sender_name", "A\nB"), ("contact_link", "A\rB"),
                             ("postal_address", " \n "), ("postal_address", "A\0B")] {
            let mut invalid = base.clone();
            invalid[field] = json!(bad);
            request.put(path).json(&invalid).await.assert_status_unprocessable_entity();
        }
        let kept: Value = request.put(path).json(&base).await.json();
        assert_eq!(kept["stalled_after_days"], 29);
        assert_eq!(kept["sender_name"], input["sender_name"]);
        assert_eq!(kept["postal_address"], input["postal_address"]);
        let mut clear = base;
        clear["postal_address"] = Value::Null;
        request.put(path).json(&clear).await.assert_status_ok();
        let read: Value = request.get(path).await.json();
        assert_eq!(read["contact_link"], input["contact_link"]);
        assert_eq!(read.get("postal_address"), Some(&Value::Null));
        let audit: Vec<Value> = sqlx::query_scalar(
            "SELECT snapshot FROM audit_logs WHERE entity = 'organization_settings' AND action = 'set' ORDER BY id"
        ).fetch_all(contact_relationship_management::db::pool(&ctx)).await.unwrap();
        assert_eq!(audit.len(), 3);
        assert_eq!(audit[0]["sender"]["postal_address"], "set");
        assert_eq!(audit[1]["sender"], json!({}));
        assert_eq!(audit[2]["sender"], json!({"postal_address":"cleared"}));
        assert!(!json!(audit).to_string().contains("東京"));
        assert!(!json!(audit).to_string().contains("reply@example.test"));
    }).await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_organization_s_zone_and_fiscal_year_shape_today_and_the_reports() {
    request::<App, _, _>(|request, ctx| async move {
        // It starts as UTC and January, the values the service used before.
        let start: Value = request.get("/api/settings/organization").await.json();
        assert_eq!(start["time_zone"], "UTC");
        assert_eq!(start["fiscal_year_start_month"], 1);
        assert!(start["set_by"].is_null());

        // Bad values are refused by member.
        let bad = request
            .put("/api/settings/organization")
            .json(&json!({ "time_zone": "Tokyo", "fiscal_year_start_month": 13 }))
            .await;
        assert_eq!(bad.status_code(), 422);
        let text = bad.text();
        assert!(text.contains("time_zone") && text.contains("fiscal_year_start_month"), "{text}");

        // An organization on the far side of the date line with an April fiscal year.
        let set: Value = request
            .put("/api/settings/organization")
            .json(&json!({ "time_zone": "Pacific/Kiritimati", "fiscal_year_start_month": 4 }))
            .await
            .json();
        assert_eq!(set["time_zone"], "Pacific/Kiritimati");
        let kiritimati = pacific_today("Kiritimati");
        assert_eq!(set["today"], json!(kiritimati));

        // Leads made at a time that is a different day, month and fiscal year in the zone: 23:30
        // UTC on 31 March 2026 is 13:30 on 1 April at UTC+14.
        // Five of them: a smaller group is left out of a report (CRM-R78).
        for name in ["Fiscal one", "Fiscal two", "Fiscal three", "Fiscal four", "Fiscal five"] {
            let lead: Value = request
                .post("/api/leads")
                .json(&json!({ "display_name": name, "source": "web" }))
                .await
                .json();
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                    "UPDATE leads SET created_at = '2026-03-31T23:30:00Z' WHERE pid = '{}'",
                    lead["pid"].as_str().unwrap()
                ))).execute(contact_relationship_management::db::pool(&ctx))
                .await
                .unwrap();
        }
        let run = |group_by: &str| {
            // Only these leads: nothing else was made at the end of March 2026.
            json!({ "kind": "lead", "group_by": group_by, "from": "2026-03-30", "to": "2026-04-02" })
        };
        for (group_by, label) in [
            ("created_month", "2026-04"),
            ("created_fiscal_year", "2026/27"),
            ("created_fiscal_quarter", "2026/27-Q1"),
        ] {
            let answer: Value = request.post("/api/reports/run").json(&run(group_by)).await.json();
            assert_eq!(answer["time_zone"], "Pacific/Kiritimati");
            assert_eq!(answer["fiscal_year_start_month"], 4);
            let groups: Vec<&str> = answer["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["group"].as_str().unwrap())
                .collect();
            assert_eq!(groups, [label], "{group_by}: {answer}");
        }
        // The from and to days are the zone's days too.
        let mut ranged = run("source");
        ranged["from"] = json!("2026-04-01");
        ranged["to"] = json!("2026-04-01");
        let utc_day = request.post("/api/reports/run").json(&{
            let mut r = run("source");
            r["from"] = json!("2026-03-31");
            r["to"] = json!("2026-03-31");
            r
        }).await.json::<Value>();
        assert_eq!(utc_day["rows"].as_array().unwrap().len(), 0, "31 March is not their day there: {utc_day}");
        let answer: Value = request.post("/api/reports/run").json(&ranged).await.json();
        assert_eq!(answer["rows"][0]["value"], 5, "{answer}");

        // Back in UTC with a January year, the same leads are March and 2026-Q1.
        request
            .put("/api/settings/organization")
            .json(&json!({ "time_zone": "UTC", "fiscal_year_start_month": 1 }))
            .await
            .assert_status_ok();
        let answer: Value = request
            .post("/api/reports/run")
            .json(&run("created_fiscal_quarter"))
            .await
            .json();
        assert_eq!(answer["rows"][0]["group"], "2026-Q1", "{answer}");
        let answer: Value = request.post("/api/reports/run").json(&run("created_month")).await.json();
        assert_eq!(answer["rows"][0]["group"], "2026-03", "{answer}");

        // The forecast snapshot is dated in the organization's zone.
        request
            .put("/api/settings/organization")
            .json(&json!({ "time_zone": "Pacific/Kiritimati", "fiscal_year_start_month": 4 }))
            .await
            .assert_status_ok();
        let snap: Value = request.post("/api/forecast/snapshot").await.json();
        assert_eq!(snap["taken_on"], json!(kiritimati), "{snap}");

        // A caller's own zone decides its "today": quota attainment is read on that day.
        let pago = pacific_today("Pago_Pago");
        let read: Value = request
            .get("/api/quotas/attainment")
            .add_header("crm-time-zone", "Pacific/Pago_Pago")
            .await
            .json();
        assert_eq!(read["at"], json!(pago), "{read}");
        let read: Value = request.get("/api/quotas/attainment").await.json();
        assert_eq!(read["at"], json!(kiritimati), "{read}");
        request
            .put("/api/settings/organization")
            .json(&json!({ "time_zone": "UTC", "fiscal_year_start_month": 1 }))
            .await
            .assert_status_ok();
    })
    .await;
}

/// Today in `Pacific/<name>`, on the service's clock.
fn pacific_today(name: &str) -> contact_relationship_management::time::Date {
    let zone = jiff::tz::TimeZone::get(&format!("Pacific/{name}")).unwrap();
    contact_relationship_management::rules::periods::today_in(
        contact_relationship_management::clock::now(),
        &zone,
    )
}

/// One value from a query.
async fn one_date(db: &sqlx::PgPool, sql: &str) -> contact_relationship_management::time::Date {
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_optional(db)
        .await
        .unwrap()
        .unwrap()
        .try_get("d")
        .unwrap()
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_other_todays_follow_the_organization_or_the_caller() {
    // CRM-T179: the knowledge-base window and its counts, the campaign rate day, a workflow
    // task's due day, and the follow-up list's "overdue".
    let _scope = crate::scoped_auth::scoped(|s| {
        s.public_kb = true;
        s.public_kb_client_limit = 0;
    });
    request::<App, _, _>(|request, ctx| async move {
        request
            .put("/api/settings/organization")
            .json(&json!({ "time_zone": "Pacific/Kiritimati", "fiscal_year_start_month": 1 }))
            .await
            .assert_status_ok();
        let kiritimati = pacific_today("Kiritimati");
        // Pago Pago is 25 hours behind Kiritimati: its calendar day is one or two days before, depending on the hour
        // (two for the hour between 10:00 and 11:00 UTC), and never the same day.
        let pago = pacific_today("Pago_Pago");
        assert!(
            pago + contact_relationship_management::time::test_operators::test_days(1) == kiritimati || pago + contact_relationship_management::time::test_operators::test_days(2) == kiritimati,
            "{pago} vs {kiritimati}"
        );

        // A knowledge-base view is counted on the organization's day.
        let made: Value = request
            .post("/api/articles")
            .json(&json!({ "title": "Zones", "body": "About time zones", "keywords": "help" }))
            .await
            .json();
        let article = made["pid"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/articles/{article}/status"))
            .json(&json!({ "to": "published" }))
            .await
            .assert_status_ok();
        request
            .get(&format!("/kb/articles/{article}"))
            .await
            .assert_status_ok();
        let counted = one_date(
            contact_relationship_management::db::pool(&ctx),
            &format!("SELECT day AS d FROM kb_daily WHERE article_pid = '{article}'"),
        )
        .await;
        assert_eq!(counted, kiritimati);

        // A ticket opened just after midnight there is on that day, though UTC's date is the day
        // before; the window ends on the organization's today.
        let ticket: Value = request
            .post("/api/tickets")
            .json(&json!({ "title": "Early ticket", "priority": "low" }))
            .await
            .json();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "UPDATE tickets SET opened_at = ('{kiritimati} 00:00:01'::timestamp \
                 AT TIME ZONE 'Pacific/Kiritimati') WHERE pid = '{}'",
                ticket["pid"].as_str().unwrap()
            ))).execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        let report: Value = request
            .get("/api/insights/kb-deflection?days=1")
            .await
            .json();
        assert_eq!(report["to"], json!(kiritimati), "{report}");
        assert_eq!(report["from"], json!(kiritimati), "{report}");
        assert_eq!(report["tickets_opened"], 1, "{report}");
        assert_eq!(report["views"], 1, "{report}");

        // A campaign's converted figures name the organization's day as the rate day.
        let campaign: Value = request
            .post("/api/campaigns")
            .json(&json!({ "name": "Zoned", "cost_minor": 1_000, "currency": "EUR" }))
            .await
            .json();
        let funnel: Value = request
            .get(&format!(
                "/api/campaigns/{}/funnel?convert=true",
                campaign["pid"].as_str().unwrap()
            ))
            .await
            .json();
        assert_eq!(funnel["rate_date"], json!(kiritimati), "{funnel}");

        // A workflow's task is due two of the organization's days on.
        request
            .post("/api/workflows")
            .json(&json!({ "name": "Zoned task", "trigger": "contact_created",
                           "conditions": {},
                           "actions": [{ "type": "create_task", "summary": "Zoned",
                                         "due_in_days": 2 }] }))
            .await
            .assert_status_ok();
        let contact: Value = request
            .post("/api/contacts")
            .json(&json!({ "display_name": "Zo Ned", "person_ref": super::a_person() }))
            .await
            .json();
        let contact = contact["pid"].as_str().unwrap().to_string();
        let due = one_date(
            contact_relationship_management::db::pool(&ctx),
            &format!(
                "SELECT due_on AS d FROM activities WHERE kind = 'task' AND subject_pid = '{contact}'"
            ),
        )
        .await;
        assert_eq!(due, kiritimati + contact_relationship_management::time::test_operators::test_days(2));

        // A follow-up due on Pago Pago's today is not overdue for a caller there, and a day
        // overdue on the organization's day.
        request
            .post("/api/activities")
            .json(&json!({ "subject_kind": "contact", "subject_pid": contact,
                           "kind": "call", "summary": "Call back", "due_on": pago }))
            .await
            .assert_status_ok();
        let there: Value = request
            .get("/api/insights/followups")
            .add_header("crm-time-zone", "Pacific/Pago_Pago")
            .await
            .json();
        let summaries = |list: &Value| -> Vec<String> {
            list.as_array()
                .unwrap()
                .iter()
                .map(|f| f["summary"].as_str().unwrap().to_string())
                .collect()
        };
        assert!(!summaries(&there["overdue"]).contains(&"Call back".to_string()), "{there}");
        assert!(summaries(&there["upcoming_30d"]).contains(&"Call back".to_string()), "{there}");
        let here: Value = request.get("/api/insights/followups").await.json();
        let late = here["overdue"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["summary"] == "Call back")
            .unwrap_or_else(|| panic!("{here}"));
        assert_eq!(late["overdue_days"], contact_relationship_management::time::whole_days(kiritimati - pago), "{here}");

        request
            .put("/api/settings/organization")
            .json(&json!({ "time_zone": "UTC", "fiscal_year_start_month": 1 }))
            .await
            .assert_status_ok();
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_deal_closes_on_the_organization_s_day() {
    // CRM-T181: a deal closed at 10:30 UTC on 30 June is closed on 1 July in Kiritimati (UTC+14):
    // its close-day rate is 1 July's, and a range of close days finds it on 1 July, not 30 June.
    let _cells = super::no_suppression();
    request::<App, _, _>(|request, ctx| async move {
        request
            .put("/api/settings/organization")
            .json(&json!({ "time_zone": "Pacific/Kiritimati", "fiscal_year_start_month": 1 }))
            .await
            .assert_status_ok();
        let segment: Value = request
            .post("/api/segments")
            .json(&json!({ "name": "Everyone", "filter": {} }))
            .await
            .json();
        let campaign: Value = request
            .post("/api/campaigns")
            .json(
                &json!({ "name": "Zoned", "cost_minor": 1_000, "currency": "GBP",
                           "segment_pid": segment["pid"] }),
            )
            .await
            .json();
        let campaign = campaign["pid"].as_str().unwrap().to_string();
        let account: Value = request
            .post("/api/accounts")
            .json(
                &json!({ "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
                           "display_name": "Date Line Ltd" }),
            )
            .await
            .json();
        let account = account["pid"].as_str().unwrap().to_string();
        let (pipeline, stages) = super::seed_pipeline!(&request).await;
        let deal: Value = request
            .post("/api/deals")
            .json(
                &json!({ "name": "Late", "pipeline_pid": pipeline, "amount_minor": 10_000,
                           "currency": "USD", "account_pid": account,
                           "source_campaign_pid": campaign }),
            )
            .await
            .json();
        let deal = deal["pid"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/deals/{deal}/stage"))
            .json(&json!({ "stage_pid": stages[2] }))
            .await
            .assert_status_ok();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "UPDATE deals SET closed_at = '2026-06-30T10:30:00Z' WHERE pid = '{deal}'"
        )))
        .execute(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();
        // 0.80 until 30 June, 0.50 from 1 July: UTC's day would give 8,000.
        for (rate, on) in [("0.80", "2026-01-01"), ("0.50", "2026-07-01")] {
            request
                .put("/api/fx-rates")
                .json(&json!({ "from": "USD", "to": "GBP", "rate": rate,
                               "effective_on": on, "source": "test table" }))
                .await
                .assert_status_ok();
        }

        // Close-day conversion: attribution, the account's CLV, the campaign funnel, a report.
        let attribution: Value = request
            .get("/api/attribution?convert_to=GBP&rate_basis=close_day")
            .await
            .json();
        let credit = &attribution["campaigns"][0]["credit"];
        assert_eq!(
            credit,
            &json!([{ "currency": "GBP", "amount_minor": 5_000, "amount_minor_text": "5000" }]),
            "{attribution}"
        );
        let clv: Value = request
            .get(&format!(
                "/api/accounts/{account}/clv?convert_to=GBP&rate_basis=close_day"
            ))
            .await
            .json();
        assert_eq!(clv["converted_minor"], 5_000, "{clv}");
        assert_eq!(clv["rate_day_zone"], "Pacific/Kiritimati", "{clv}");
        let funnel: Value = request
            .get(&format!(
                "/api/campaigns/{campaign}/funnel?convert=true&rate_basis=close_day"
            ))
            .await
            .json();
        assert_eq!(funnel["won_revenue_minor"], 5_000, "{funnel}");
        assert_eq!(funnel["rate_day_zone"], "Pacific/Kiritimati", "{funnel}");
        let report: Value = request
            .post("/api/reports/run")
            .json(
                &json!({ "kind": "deal", "group_by": "state", "measure": "sum_amount",
                           "convert_to": "GBP", "rate_basis": "close_day",
                           "filter": { "state": ["won"] } }),
            )
            .await
            .json();
        assert_eq!(report["rows"][0]["value"], 5_000, "{report}");

        // A range of close days: attribution's from/to and territory attainment's period.
        for (day, found) in [("2026-07-01", true), ("2026-06-30", false)] {
            let ranged: Value = request
                .get(&format!("/api/attribution?from={day}&to={day}"))
                .await
                .json();
            assert_eq!(
                ranged["campaigns"].as_array().unwrap().len(),
                usize::from(found),
                "{day}: {ranged}"
            );
            let territories: Value = request
                .get(&format!(
                    "/api/quotas/territory-attainment?from={day}&to={day}"
                ))
                .await
                .json();
            assert_eq!(
                territories["unassigned"].as_array().unwrap().len(),
                usize::from(found),
                "{day}: {territories}"
            );
        }
    })
    .await;
}

/// CRM-R117: an answer counted by the organization's days names the zone they are counted in.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn answers_counted_by_the_organization_s_days_name_its_zone() {
    request::<App, _, _>(|request, _ctx| async move {
        let paths = [
            "/api/attribution",
            "/api/insights/kb-deflection",
            "/api/insights/engagement",
            "/api/quotas/attainment",
            "/api/quotas/team-attainment",
            "/api/quotas/territory-attainment?from=2026-01-01&to=2026-01-31",
        ];
        for (zone, set) in [("UTC", false), ("Pacific/Kiritimati", true)] {
            if set {
                request
                    .put("/api/settings/organization")
                    .json(&json!({ "time_zone": zone, "fiscal_year_start_month": 1 }))
                    .await
                    .assert_status_ok();
            }
            for path in paths {
                let answer = request.get(path).await;
                answer.assert_status_ok();
                assert_eq!(answer.json::<Value>()["time_zone"], zone, "{path}");
            }
        }
    })
    .await;
}
