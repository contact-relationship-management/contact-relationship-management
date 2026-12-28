//! Quotas, commission plans and attainment (CRM-R59): what is set by hand, what is refused, and
//! what a worker's won deals reach.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use serde_json::{Value, json};
use serial_test::serial;

use super::{a_user, seed_pipeline};

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_plan_is_set_replaced_checked_and_cannot_be_removed_while_a_quota_uses_it() {
    request::<App, _, _>(|request, _ctx| async move {
        let made: Value = request
            .put("/api/commission-plans")
            .json(&json!({ "name": "Standard", "tiers": [
                { "from_percent": 0, "rate_bps": 500 },
                { "from_percent": 100, "rate_bps": 800 } ] }))
            .await
            .json();
        let pid = made["pid"].as_str().unwrap().to_string();
        // The same name in another case is the same plan, with new tiers.
        let again: Value = request
            .put("/api/commission-plans")
            .json(&json!({ "name": "  STANDARD ", "tiers": [{ "from_percent": 0, "rate_bps": 600 }] }))
            .await
            .json();
        assert_eq!(again["pid"], pid.as_str(), "{again}");
        assert_eq!(again["tiers"].as_array().unwrap().len(), 1);
        let all: Value = request.get("/api/commission-plans").await.json();
        assert_eq!(all.as_array().unwrap().len(), 1);

        for (tiers, name) in [
            (json!([]), "Standard"),
            (json!([{ "from_percent": 10, "rate_bps": 500 }]), "Standard"),
            (
                json!([{ "from_percent": 0, "rate_bps": 500 }, { "from_percent": 0, "rate_bps": 600 }]),
                "Standard",
            ),
            (json!([{ "from_percent": 0, "rate_bps": 10_001 }]), "Standard"),
            (json!([{ "from_percent": 0, "rate_bps": 500 }]), "   "),
        ] {
            let r = request
                .put("/api/commission-plans")
                .json(&json!({ "name": name, "tiers": tiers }))
                .await;
            r.assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        }
        request
            .put("/api/commission-plans")
            .json(&json!({ "name": "X", "tiers": [{ "from_percent": 0, "rate_bps": 1 }], "extra": 1 }))
            .await
            .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);

        // A quota paid under it keeps it from being removed.
        let worker = a_user();
        let quota: Value = request
            .put("/api/quotas")
            .json(&json!({ "owner_ref": worker, "period_from": "2026-01-01",
                           "period_to": "2026-03-31", "currency": "GBP",
                           "amount_minor": 1_000_000, "plan_pid": pid }))
            .await
            .json();
        request
            .delete(&format!("/api/commission-plans/{pid}"))
            .await
            .assert_status(axum::http::StatusCode::CONFLICT);
        let listed: Value = request.get("/api/commission-plans").await.json();
        assert_eq!(listed[0]["quotas"], 1, "{listed}");
        request
            .delete(&format!("/api/quotas/{}", quota["pid"].as_str().unwrap()))
            .await
            .assert_status_ok();
        request
            .delete(&format!("/api/commission-plans/{pid}"))
            .await
            .assert_status_ok();
        request
            .delete(&format!("/api/commission-plans/{pid}"))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_quota_that_cannot_be_set_is_refused_naming_the_member() {
    request::<App, _, _>(|request, _ctx| async move {
        let worker = a_user();
        let body = |extra: Value| {
            let mut base = json!({ "owner_ref": worker, "period_from": "2026-01-01",
                                   "period_to": "2026-03-31", "currency": "GBP",
                                   "amount_minor": 100_000 });
            for (k, v) in extra.as_object().unwrap() {
                base[k] = v.clone();
            }
            base
        };
        request
            .put("/api/quotas")
            .json(&body(json!({})))
            .await
            .assert_status_ok();
        // Setting exactly the same period again replaces it.
        let replaced: Value = request
            .put("/api/quotas")
            .json(&body(json!({ "amount_minor": 250_000 })))
            .await
            .json();
        assert_eq!(replaced["amount_minor"], 250_000);
        assert_eq!(
            request
                .get("/api/quotas")
                .await
                .json::<Value>()
                .as_array()
                .unwrap()
                .len(),
            1
        );
        // A different currency for the same days is a different quota.
        request
            .put("/api/quotas")
            .json(&body(json!({ "currency": "USD" })))
            .await
            .assert_status_ok();

        for (extra, pointer) in [
            (json!({ "amount_minor": 0 }), "/amount_minor"),
            (json!({ "amount_minor": -5 }), "/amount_minor"),
            (json!({ "currency": "gbp" }), "/currency"),
            (json!({ "owner_ref": "person:not-a-worker" }), "/owner_ref"),
            (json!({ "period_to": "2025-12-31" }), "/period_to"),
            (json!({ "period_to": "2027-06-30" }), "/period_to"),
            (
                json!({ "plan_pid": "00000000-0000-0000-0000-000000000001" }),
                "/plan_pid",
            ),
            // Overlaps the first quota's days, in the same currency.
            (
                json!({ "period_from": "2026-03-01", "period_to": "2026-06-30" }),
                "/period_from",
            ),
        ] {
            let r = request.put("/api/quotas").json(&body(extra.clone())).await;
            r.assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
            let refused: Value = r.json();
            assert_eq!(
                refused["errors"][0]["pointer"], pointer,
                "{extra}: {refused}"
            );
        }
        // The next quarter, touching but not overlapping, is fine.
        request
            .put("/api/quotas")
            .json(&body(
                json!({ "period_from": "2026-04-01", "period_to": "2026-06-30" }),
            ))
            .await
            .assert_status_ok();
        request
            .delete("/api/quotas/00000000-0000-0000-0000-000000000001")
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn attainment_is_the_workers_won_revenue_in_the_period_and_the_commission_its_plan_pays() {
    request::<App, _, _>(|request, _ctx| async move {
        let (pipeline, stages) = seed_pipeline!(&request).await;
        let (ada, grace) = (a_user(), a_user());
        let win = |owner: String, name: &'static str, amount: i64, currency: &'static str| {
            let (request, pipeline, stage) = (&request, pipeline.clone(), stages[2].clone());
            async move {
                let deal: Value = request
                    .post("/api/deals")
                    .json(
                        &json!({ "name": name, "pipeline_pid": pipeline, "amount_minor": amount,
                                   "currency": currency, "owner_ref": owner }),
                    )
                    .await
                    .json();
                request
                    .post(&format!(
                        "/api/deals/{}/stage",
                        deal["pid"].as_str().unwrap()
                    ))
                    .json(&json!({ "stage_pid": stage }))
                    .await
                    .assert_status_ok();
            }
        };
        win(ada.clone(), "A1", 60_000, "GBP").await;
        win(ada.clone(), "A2", 70_000, "GBP").await;
        win(ada.clone(), "A3", 5_000, "USD").await;
        win(grace.clone(), "G1", 40_000, "GBP").await;
        // An open deal does not count.
        request
            .post("/api/deals")
            .json(
                &json!({ "name": "Open", "pipeline_pid": pipeline, "amount_minor": 999_999,
                           "currency": "GBP", "owner_ref": ada }),
            )
            .await
            .assert_status_ok();

        let plan: Value = request
            .put("/api/commission-plans")
            .json(&json!({ "name": "Standard", "tiers": [
                { "from_percent": 0, "rate_bps": 500 },
                { "from_percent": 100, "rate_bps": 800 } ] }))
            .await
            .json();
        let today = contact_relationship_management::clock::now().date_utc();
        let (from, to) = (
            today - contact_relationship_management::time::test_operators::test_days(10),
            today + contact_relationship_management::time::test_operators::test_days(80),
        );
        for (owner, amount, plan_pid) in [
            (&ada, 100_000, Some(plan["pid"].clone())),
            (&grace, 100_000, None),
        ] {
            request
                .put("/api/quotas")
                .json(
                    &json!({ "owner_ref": owner, "period_from": from, "period_to": to,
                               "currency": "GBP", "amount_minor": amount, "plan_pid": plan_pid }),
                )
                .await
                .assert_status_ok();
        }
        // A quota whose period is over does not appear for today.
        request
            .put("/api/quotas")
            .json(
                &json!({ "owner_ref": ada, "period_from": "2020-01-01", "period_to": "2020-03-31",
                           "currency": "GBP", "amount_minor": 1 }),
            )
            .await
            .assert_status_ok();

        let report: Value = request.get("/api/quotas/attainment").await.json();
        let rows = report["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{report}");
        let row_of = |owner: &str| {
            rows.iter()
                .find(|r| r["owner_ref"] == owner)
                .unwrap()
                .clone()
        };

        let a = row_of(&ada);
        assert_eq!(a["revenue_minor"], 130_000, "{a}");
        assert_eq!(a["won_deals"], 2);
        assert_eq!(
            a["other_currencies"],
            json!({ "USD": 5_000 }),
            "never converted: {a}"
        );
        assert_eq!(a["attainment"]["numerator"], 130_000);
        assert_eq!(a["attainment"]["denominator"], 100_000);
        assert_eq!(a["remaining_minor"], 0);
        assert_eq!(a["plan"], "Standard");
        // 100,000 at 5% and 30,000 at 8%.
        assert_eq!(a["commission_minor"], 5_000 + 2_400, "{a}");
        assert_eq!(a["bands"].as_array().unwrap().len(), 2);
        assert_eq!(a["bands"][1]["revenue_minor"], 30_000);

        let g = row_of(&grace);
        assert_eq!(g["revenue_minor"], 40_000);
        assert_eq!(g["remaining_minor"], 60_000);
        assert!(
            g["commission_minor"].is_null() && g["plan"].is_null(),
            "{g}"
        );
        assert!(g["bands"].as_array().unwrap().is_empty());

        // One worker, and a day in the past.
        let only: Value = request
            .get(&format!("/api/quotas/attainment?owner_ref={grace}"))
            .await
            .json();
        assert_eq!(only["rows"].as_array().unwrap().len(), 1);
        let old: Value = request
            .get("/api/quotas/attainment?at=2020-02-01")
            .await
            .json();
        assert_eq!(old["rows"].as_array().unwrap().len(), 1, "{old}");
        assert_eq!(old["rows"][0]["revenue_minor"], 0);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_split_deal_is_credited_in_shares_to_the_minor_unit_and_a_removed_split_gives_it_back() {
    request::<App, _, _>(|request, _ctx| async move {
        let (pipeline, stages) = seed_pipeline!(&request).await;
        let (ada, grace) = (a_user(), a_user());
        let win = |owner: String, name: &'static str, amount: i64| {
            let (request, pipeline, stage) = (&request, pipeline.clone(), stages[2].clone());
            async move {
                let deal: Value = request
                    .post("/api/deals")
                    .json(
                        &json!({ "name": name, "pipeline_pid": pipeline, "amount_minor": amount,
                                   "currency": "GBP", "owner_ref": owner }),
                    )
                    .await
                    .json();
                let pid = deal["pid"].as_str().unwrap().to_string();
                request
                    .post(&format!("/api/deals/{pid}/stage"))
                    .json(&json!({ "stage_pid": stage }))
                    .await
                    .assert_status_ok();
                pid
            }
        };
        let halved = win(ada.clone(), "Halved", 100_001).await;
        let handed = win(ada.clone(), "Handed over", 10_000).await;
        win(grace.clone(), "Own", 7_000).await;

        let today = contact_relationship_management::clock::now().date_utc();
        let (from, to) = (
            today - contact_relationship_management::time::test_operators::test_days(10),
            today + contact_relationship_management::time::test_operators::test_days(80),
        );
        for owner in [&ada, &grace] {
            request
                .put("/api/quotas")
                .json(
                    &json!({ "owner_ref": owner, "period_from": from, "period_to": to,
                               "currency": "GBP", "amount_minor": 100_000 }),
                )
                .await
                .assert_status_ok();
        }
        let standing = || {
            let request = &request;
            let (ada, grace) = (ada.clone(), grace.clone());
            async move {
                let report: Value = request.get("/api/quotas/attainment").await.json();
                let rows = report["rows"].as_array().unwrap().clone();
                let of = |owner: &str| {
                    let r = rows.iter().find(|r| r["owner_ref"] == owner).unwrap();
                    (r["revenue_minor"].as_i64().unwrap(), r["won_deals"].as_i64().unwrap())
                };
                (of(&ada), of(&grace))
            }
        };
        assert_eq!(standing().await, ((110_001, 2), (7_000, 1)));

        // Halved: the odd minor unit goes to the earlier share. Handed over: wholly to Grace.
        let url = |deal: &str| format!("/api/quotas/splits/{deal}");
        let set = request
            .put(&url(&halved))
            .json(&json!({ "shares": [
                { "owner_ref": ada, "share_bps": 5_000 },
                { "owner_ref": grace, "share_bps": 5_000 } ] }))
            .await;
        set.assert_status_ok();
        request
            .put(&url(&handed))
            .json(&json!({ "shares": [{ "owner_ref": grace, "share_bps": 10_000 }] }))
            .await
            .assert_status_ok();
        assert_eq!(standing().await, ((50_001, 1), (50_000 + 10_000 + 7_000, 3)));
        let read: Value = request.get(&url(&halved)).await.json();
        assert_eq!(read["shares"].as_array().unwrap().len(), 2, "{read}");

        // Refused, naming /shares; an unknown deal is 404; nothing changed.
        for shares in [
            json!([]),
            json!([{ "owner_ref": ada, "share_bps": 9_000 }]),
            json!([{ "owner_ref": ada, "share_bps": 5_000 }, { "owner_ref": ada, "share_bps": 5_000 }]),
            json!([{ "owner_ref": "contact:x", "share_bps": 10_000 }]),
            json!([{ "owner_ref": ada, "share_bps": 0 }, { "owner_ref": grace, "share_bps": 10_000 }]),
        ] {
            request
                .put(&url(&halved))
                .json(&json!({ "shares": shares }))
                .await
                .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        }
        request
            .put(&url(&uuid::Uuid::new_v4().to_string()))
            .json(&json!({ "shares": [{ "owner_ref": ada, "share_bps": 10_000 }] }))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
        assert_eq!(standing().await, ((50_001, 1), (67_000, 3)));

        // Removing the splits credits the owner again; a second removal is 404.
        for deal in [&halved, &handed] {
            request.delete(&url(deal)).await.assert_status_ok();
        }
        request
            .delete(&url(&halved))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
        assert_eq!(standing().await, ((110_001, 2), (7_000, 1)));
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_team_adds_its_workers_standings_per_currency_and_is_replaced_by_name_and_removed() {
    request::<App, _, _>(|request, _ctx| async move {
        let (pipeline, stages) = seed_pipeline!(&request).await;
        let (ada, grace, idle) = (a_user(), a_user(), a_user());
        for (owner, name, amount) in [(&ada, "Ada's", 30_000), (&grace, "Grace's", 20_000)] {
            let deal: Value = request
                .post("/api/deals")
                .json(
                    &json!({ "name": name, "pipeline_pid": pipeline, "amount_minor": amount,
                               "currency": "GBP", "owner_ref": owner }),
                )
                .await
                .json();
            request
                .post(&format!(
                    "/api/deals/{}/stage",
                    deal["pid"].as_str().unwrap()
                ))
                .json(&json!({ "stage_pid": stages[2] }))
                .await
                .assert_status_ok();
        }
        let today = contact_relationship_management::clock::now().date_utc();
        let (from, to) = (
            today - contact_relationship_management::time::test_operators::test_days(10),
            today + contact_relationship_management::time::test_operators::test_days(80),
        );
        for owner in [&ada, &grace] {
            request
                .put("/api/quotas")
                .json(
                    &json!({ "owner_ref": owner, "period_from": from, "period_to": to,
                               "currency": "GBP", "amount_minor": 100_000 }),
                )
                .await
                .assert_status_ok();
        }

        let team: Value = request
            .put("/api/quotas/teams")
            .json(&json!({ "name": "North", "members": [ada, grace, idle] }))
            .await
            .json();
        let pid = team["pid"].as_str().unwrap().to_string();

        let report: Value = request.get("/api/quotas/team-attainment").await.json();
        let row = &report["rows"].as_array().unwrap()[0];
        assert_eq!(row["name"], "North", "{report}");
        let gbp = &row["currencies"].as_array().unwrap()[0];
        assert_eq!(gbp["quota_minor"], 200_000, "{row}");
        assert_eq!(gbp["revenue_minor"], 50_000, "{row}");
        assert_eq!(gbp["remaining_minor"], 150_000, "{row}");
        assert_eq!(gbp["workers"], 2, "{row}");
        assert_eq!(row["without_quota"], json!([idle]), "{row}");

        // The same name in another case replaces the team rather than adding one.
        let again: Value = request
            .put("/api/quotas/teams")
            .json(&json!({ "name": "NORTH", "members": [ada] }))
            .await
            .json();
        assert_eq!(again["pid"], pid.as_str());
        let listed: Value = request.get("/api/quotas/teams").await.json();
        assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");

        // Refused: no workers, a repeat, a non-worker, no name.
        for body in [
            json!({ "name": "South", "members": [] }),
            json!({ "name": "South", "members": [ada, ada] }),
            json!({ "name": "South", "members": ["contact:x"] }),
            json!({ "name": "", "members": [ada] }),
        ] {
            request
                .put("/api/quotas/teams")
                .json(&body)
                .await
                .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        }

        request
            .delete(&format!("/api/quotas/teams/{pid}"))
            .await
            .assert_status_ok();
        request
            .delete(&format!("/api/quotas/teams/{pid}"))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_territory_holds_named_accounts_once_and_adds_the_revenue_won_on_them_per_currency() {
    request::<App, _, _>(|request, _ctx| async move {
        let (pipeline, stages) = seed_pipeline!(&request).await;
        let ada = a_user();
        let org = || format!("organization:{}", uuid::Uuid::new_v4());
        let (north_org, south_org, spare_org) = (org(), org(), org());
        let account = |organization_ref: String| {
            let request = &request;
            async move {
                let made: Value = request
                    .post("/api/accounts")
                    .json(&json!({ "organization_ref": organization_ref, "display_name": "Acme" }))
                    .await
                    .json();
                made["pid"].as_str().unwrap().to_string()
            }
        };
        let (north, south) = (
            account(north_org.clone()).await,
            account(south_org.clone()).await,
        );
        let deal = |account: Option<String>, amount: i64, currency: &'static str, win: bool| {
            let (request, pipeline, stage) = (&request, pipeline.clone(), stages[2].clone());
            async move {
                let made: Value = request
                    .post("/api/deals")
                    .json(
                        &json!({ "name": "D", "pipeline_pid": pipeline, "amount_minor": amount,
                                   "currency": currency, "account_pid": account }),
                    )
                    .await
                    .json();
                if win {
                    request
                        .post(&format!(
                            "/api/deals/{}/stage",
                            made["pid"].as_str().unwrap()
                        ))
                        .json(&json!({ "stage_pid": stage }))
                        .await
                        .assert_status_ok();
                }
            }
        };
        deal(Some(north.clone()), 30_000, "GBP", true).await;
        deal(Some(north.clone()), 5_000, "USD", true).await;
        deal(Some(north.clone()), 99_000, "GBP", false).await; // open: not counted
        deal(Some(south.clone()), 10_000, "GBP", true).await;
        deal(None, 7_000, "GBP", true).await;

        request
            .put("/api/quotas/territories")
            .json(&json!({ "name": "North", "owner_ref": ada, "accounts": [north_org] }))
            .await
            .assert_status_ok();
        request
            .put("/api/quotas/territories")
            .json(&json!({ "name": "South", "accounts": [south_org] }))
            .await
            .assert_status_ok();

        let report: Value = request.get("/api/quotas/territory-attainment").await.json();
        let find = |name: &str| {
            report["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["name"] == name)
                .unwrap()
                .clone()
        };
        let north_row = find("North");
        assert_eq!(north_row["owner_ref"], ada.as_str(), "{report}");
        assert_eq!(
            north_row["currencies"],
            json!([
                { "currency": "GBP", "revenue_minor": 30_000, "revenue_minor_text": "30000",
                  "won_deals": 1 },
                { "currency": "USD", "revenue_minor": 5_000, "revenue_minor_text": "5000",
                  "won_deals": 1 }
            ]),
            "{report}"
        );
        assert_eq!(
            find("South")["currencies"][0]["revenue_minor"],
            10_000,
            "{report}"
        );
        assert_eq!(report["unassigned"][0]["revenue_minor"], 7_000, "{report}");

        // An account is in one territory: another territory cannot take it; the same name may
        // keep it, in any case, and add another.
        let taken = request
            .put("/api/quotas/territories")
            .json(&json!({ "name": "East", "accounts": [north_org] }))
            .await;
        taken.assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        assert!(taken.text().contains("North"), "{}", taken.text());
        let again: Value = request
            .put("/api/quotas/territories")
            .json(&json!({ "name": "NORTH", "accounts": [north_org, spare_org] }))
            .await
            .json();
        assert_eq!(again["accounts"].as_array().unwrap().len(), 2, "{again}");
        let listed: Value = request.get("/api/quotas/territories").await.json();
        assert_eq!(listed.as_array().unwrap().len(), 2, "{listed}");

        // Refused: no accounts, a repeat, a non-organization, a bad worker, no name, a bad period.
        for body in [
            json!({ "name": "W", "accounts": [] }),
            json!({ "name": "W", "accounts": [spare_org, spare_org] }),
            json!({ "name": "W", "accounts": ["person:x"] }),
            json!({ "name": "W", "owner_ref": "contact:x", "accounts": [spare_org] }),
            json!({ "name": "", "accounts": [spare_org] }),
        ] {
            request
                .put("/api/quotas/territories")
                .json(&body)
                .await
                .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        }
        request
            .get("/api/quotas/territory-attainment?from=2026-02-01&to=2026-01-01")
            .await
            .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);

        // Removing a territory frees its accounts; a second removal is 404.
        let pid = again["pid"].as_str().unwrap();
        request
            .delete(&format!("/api/quotas/territories/{pid}"))
            .await
            .assert_status_ok();
        request
            .delete(&format!("/api/quotas/territories/{pid}"))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
        request
            .put("/api/quotas/territories")
            .json(&json!({ "name": "East", "accounts": [north_org] }))
            .await
            .assert_status_ok();
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_clawback_takes_credit_back_from_one_worker_and_is_refused_beyond_what_they_hold() {
    request::<App, _, _>(|request, _ctx| async move {
        let (pipeline, stages) = seed_pipeline!(&request).await;
        let (ada, grace, other) = (a_user(), a_user(), a_user());
        let make = |owner: String, amount: i64, win: bool| {
            let (request, pipeline, stage) = (&request, pipeline.clone(), stages[2].clone());
            async move {
                let deal: Value = request
                    .post("/api/deals")
                    .json(
                        &json!({ "name": "D", "pipeline_pid": pipeline, "amount_minor": amount,
                                   "currency": "GBP", "owner_ref": owner }),
                    )
                    .await
                    .json();
                let pid = deal["pid"].as_str().unwrap().to_string();
                if win {
                    request
                        .post(&format!("/api/deals/{pid}/stage"))
                        .json(&json!({ "stage_pid": stage }))
                        .await
                        .assert_status_ok();
                }
                pid
            }
        };
        let shared = make(ada.clone(), 100_001, true).await;
        let open = make(ada.clone(), 5_000, false).await;
        request
            .put(&format!("/api/quotas/splits/{shared}"))
            .json(&json!({ "shares": [
                { "owner_ref": ada, "share_bps": 5_000 },
                { "owner_ref": grace, "share_bps": 5_000 } ] }))
            .await
            .assert_status_ok();
        let today = contact_relationship_management::clock::now().date_utc();
        for owner in [&ada, &grace] {
            request
                .put("/api/quotas")
                .json(
                    &json!({ "owner_ref": owner, "period_from": today - contact_relationship_management::time::test_operators::test_days(10),
                               "period_to": today + contact_relationship_management::time::test_operators::test_days(80),
                               "currency": "GBP", "amount_minor": 100_000 }),
                )
                .await
                .assert_status_ok();
        }
        let standing = || {
            let (request, ada, grace) = (&request, ada.clone(), grace.clone());
            async move {
                let report: Value = request.get("/api/quotas/attainment").await.json();
                let rows = report["rows"].as_array().unwrap().clone();
                let of = |owner: &str| {
                    let r = rows.iter().find(|r| r["owner_ref"] == owner).unwrap();
                    (
                        r["revenue_minor"].as_i64().unwrap(),
                        r["won_deals"].as_i64().unwrap(),
                    )
                };
                (of(&ada), of(&grace))
            }
        };
        // The odd minor unit is Ada's: 50,001 and 50,000.
        assert_eq!(standing().await, ((50_001, 1), (50_000, 1)));

        // Ten thousand taken back from Ada alone.
        let url = format!("/api/quotas/clawbacks/{shared}");
        let set: Value = request
            .put(&url)
            .json(&json!({ "owner_ref": ada, "amount_minor": 10_000, "reason": "refunded" }))
            .await
            .json();
        assert_eq!(set[0]["amount_minor"], 10_000, "{set}");
        assert_eq!(standing().await, ((40_001, 1), (50_000, 1)));

        // Refused, and nothing changed: nothing, more than the credit, a worker the deal does not
        // credit, an open deal, a bad worker. An unknown deal is 404.
        for (target, body) in [
            (&shared, json!({ "owner_ref": ada, "amount_minor": 0 })),
            (&shared, json!({ "owner_ref": ada, "amount_minor": 50_002 })),
            (&shared, json!({ "owner_ref": other, "amount_minor": 1 })),
            (&open, json!({ "owner_ref": ada, "amount_minor": 1 })),
            (
                &shared,
                json!({ "owner_ref": "contact:x", "amount_minor": 1 }),
            ),
        ] {
            request
                .put(&format!("/api/quotas/clawbacks/{target}"))
                .json(&body)
                .await
                .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        }
        request
            .put(&format!("/api/quotas/clawbacks/{}", uuid::Uuid::new_v4()))
            .json(&json!({ "owner_ref": ada, "amount_minor": 1 }))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
        assert_eq!(standing().await, ((40_001, 1), (50_000, 1)));

        // Replaced, not added; a share clawed back whole no longer counts as a deal won.
        request
            .put(&url)
            .json(&json!({ "owner_ref": ada, "amount_minor": 50_001 }))
            .await
            .assert_status_ok();
        let listed: Value = request.get(&url).await.json();
        assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
        assert_eq!(standing().await, ((0, 0), (50_000, 1)));

        // Removed, the credit comes back; a second removal is 404.
        let gone = format!("{url}?owner_ref={ada}");
        request.delete(&gone).await.assert_status_ok();
        request
            .delete(&gone)
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
        assert_eq!(standing().await, ((50_001, 1), (50_000, 1)));
    })
    .await;
}

/// CRM-T398: every amount of a quota and of its standing is also exact decimal text, so a client
/// whose numbers are doubles can show one minor unit past 2^53.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn quota_amounts_are_also_exact_text_past_two_to_the_fifty_third() {
    const PAST: i64 = 9_007_199_254_740_993;
    request::<App, _, _>(|request, _ctx| async move {
        let ada = a_user();
        let today = contact_relationship_management::clock::now().date_utc();
        let (from, to) = (
            today - contact_relationship_management::time::test_operators::test_days(10),
            today + contact_relationship_management::time::test_operators::test_days(80),
        );
        let set = request
            .put("/api/quotas")
            .json(
                &json!({ "owner_ref": ada, "period_from": from, "period_to": to,
                           "currency": "USD", "amount_minor": PAST }),
            )
            .await;
        set.assert_status_ok();
        let made: Value = set.json();
        assert_eq!(made["amount_minor_text"], "9007199254740993", "{made}");
        assert_eq!(made["amount_minor"], PAST);

        let listed: Value = request.get("/api/quotas").await.json();
        assert_eq!(
            listed[0]["amount_minor_text"], "9007199254740993",
            "{listed}"
        );

        let standing: Value = request.get("/api/quotas/attainment").await.json();
        let row = &standing["rows"][0];
        assert_eq!(row["quota_minor_text"], "9007199254740993", "{row}");
        assert_eq!(row["remaining_minor_text"], "9007199254740993", "{row}");
        assert_eq!(row["revenue_minor_text"], "0", "{row}");
        assert_eq!(
            row["commission_minor_text"],
            Value::Null,
            "no plan, no commission"
        );
        assert_eq!(row["other_currencies_text"], json!({}));

        let team = request
            .put("/api/quotas/teams")
            .json(&json!({ "name": "North", "members": [ada] }))
            .await;
        team.assert_status_ok();
        let teams: Value = request.get("/api/quotas/team-attainment").await.json();
        let currency = &teams["rows"][0]["currencies"][0];
        assert_eq!(currency["quota_minor_text"], "9007199254740993", "{teams}");
        assert_eq!(
            currency["remaining_minor_text"], "9007199254740993",
            "{teams}"
        );
        assert_eq!(currency["revenue_minor_text"], "0", "{teams}");
    })
    .await;
}

/// CRM-T427: a territory past the 500 a list holds is still set, and its revenue still counted.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_territory_past_the_listed_ones_is_set_and_keeps_its_revenue() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let (pipeline, stages) = seed_pipeline!(&request).await;
        sqlx::raw_sql(
            "DELETE FROM territories; \
             INSERT INTO territories (pid, name, set_by) \
             SELECT gen_random_uuid(), 'A ' || n, 'person:test' FROM generate_series(1, 500) n",
        )
        .execute(pool)
        .await
        .unwrap();
        let org = format!("organization:{}", uuid::Uuid::new_v4());
        let account: Value = request
            .post("/api/accounts")
            .json(&json!({ "organization_ref": org, "display_name": "Acme" }))
            .await
            .json();
        let deal: Value = request
            .post("/api/deals")
            .json(
                &json!({ "name": "D", "pipeline_pid": pipeline, "amount_minor": 30_000,
                           "currency": "GBP", "account_pid": account["pid"] }),
            )
            .await
            .json();
        request
            .post(&format!(
                "/api/deals/{}/stage",
                deal["pid"].as_str().unwrap()
            ))
            .json(&json!({ "stage_pid": stages[2] }))
            .await
            .assert_status_ok();
        let set = request
            .put("/api/quotas/territories")
            .json(&json!({ "name": "Zeta", "accounts": [org] }))
            .await;
        assert_eq!(set.status_code(), 200, "{}", set.text());
        assert_eq!(set.json::<Value>()["accounts"], json!([org]));
        let report: Value = request.get("/api/quotas/territory-attainment").await.json();
        let zeta = report["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == "Zeta")
            .cloned();
        sqlx::raw_sql("DELETE FROM territories")
            .execute(pool)
            .await
            .unwrap();
        assert_eq!(
            zeta.expect("listed")["currencies"][0]["revenue_minor"],
            30_000
        );
    })
    .await;
}

/// CRM-T427: two overlapping quotas set at once for one seller and currency: one is set, the other
/// refused, as when they come one after the other.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn two_overlapping_quotas_set_at_once_do_not_both_stand() {
    request::<App, _, _>(|_request, ctx| async move {
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        let server = super::concurrent_server(&ctx).await;
        let seller = a_user();
        let set = |from: &'static str, to: &'static str| {
            let put = server.put("/api/quotas").json(
                &json!({ "owner_ref": seller, "period_from": from, "period_to": to,
                               "currency": "GBP", "amount_minor": 1_000 }),
            );
            async { put.await.status_code().as_u16() }
        };
        let held = super::gate(&other, "quotas", "INSERT").await;
        let (first, second, ()) = tokio::join!(
            set("2026-01-01", "2026-03-31"),
            set("2026-03-01", "2026-05-31"),
            super::commit_once_n_blocked(&other, held, 2)
        );
        super::ungate(&other, "quotas").await;
        let mut answers = [first, second];
        answers.sort_unstable();
        assert_eq!(answers, [200, 422]);
    })
    .await;
}

/// CRM-T427: two splits of one deal set at once leave one of them, never both added together.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn two_splits_of_a_deal_set_at_once_leave_one() {
    request::<App, _, _>(|request, ctx| async move {
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        let (pipeline, _) = seed_pipeline!(&request).await;
        let deal: Value = request
            .post("/api/deals")
            .json(
                &json!({ "name": "D", "pipeline_pid": pipeline, "amount_minor": 30_000,
                           "currency": "GBP" }),
            )
            .await
            .json();
        let deal = deal["pid"].as_str().unwrap().to_string();
        let server = super::concurrent_server(&ctx).await;
        let split = |owner: String| {
            let put = server
                .put(&format!("/api/quotas/splits/{deal}"))
                .json(&json!({ "shares": [{ "owner_ref": owner, "share_bps": 10_000 }] }));
            async { put.await.status_code().as_u16() }
        };
        let held = super::gate(&other, "deal_splits", "INSERT").await;
        let (first, second, ()) = tokio::join!(
            split(a_user()),
            split(a_user()),
            super::commit_once_n_blocked(&other, held, 2)
        );
        super::ungate(&other, "deal_splits").await;
        assert_eq!((first, second), (200, 200));
        let standing: Value = request
            .get(&format!("/api/quotas/splits/{deal}"))
            .await
            .json();
        assert_eq!(
            standing["shares"].as_array().unwrap().len(),
            1,
            "{standing}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn audit_450_assigning_a_plan_blocks_removal() {
    request::<App, _, _>(|request, ctx| async move {
        let made: Value = request
            .put("/api/commission-plans")
            .json(&json!({
                "name":"Used", "tiers":[{"from_percent":0,"rate_bps":100}]
            }))
            .await
            .json();
        let pid = made["pid"].as_str().unwrap();
        let other = sqlx::PgPool::connect(
            &std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone()),
        )
        .await
        .unwrap();
        let mut txn = other.begin().await.unwrap();
        sqlx::query("INSERT INTO quotas(pid,owner_ref,period_from,period_to,currency,amount_minor,plan_pid,set_by)
                     VALUES(gen_random_uuid(),$1,current_date,current_date,'GBP',100,$2::uuid,$1)")
            .bind(a_user()).bind(pid).execute(&mut *txn).await.unwrap();
        let path = format!("/api/commission-plans/{pid}");
        let (removed, ()) = tokio::join!(
            request.delete(&path),
            super::commit_once_blocked(&other, txn)
        );
        assert_eq!(removed.status_code(), 409);
        let plans: Value = request.get("/api/commission-plans").await.json();
        assert_eq!(plans[0]["pid"], pid);

        // The reverse order must refuse assignment before the foreign key check.
        let mut txn = other.begin().await.unwrap();
        sqlx::query("DELETE FROM quotas WHERE plan_pid=$1::uuid")
            .bind(pid).execute(&mut *txn).await.unwrap();
        sqlx::query("DELETE FROM commission_plans WHERE pid=$1::uuid")
            .bind(pid).execute(&mut *txn).await.unwrap();
        let put = request.put("/api/quotas").json(&json!({
            "owner_ref":a_user(),"period_from":"2026-01-01","period_to":"2026-03-31",
            "currency":"GBP","amount_minor":100,"plan_pid":pid
        }));
        let (assigned, ()) = tokio::join!(put, super::commit_once_blocked(&other, txn));
        assert_eq!(assigned.status_code(), 422);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn audit_450_all_teams_count_each_share_once() {
    request::<App, _, _>(|request, ctx| async move {
        let db = contact_relationship_management::db::pool(&ctx);
        let a = "person:ffffffff-ffff-4fff-bfff-fffffffffff1";
        let b = "person:ffffffff-ffff-4fff-bfff-fffffffffff2";
        sqlx::raw_sql("INSERT INTO quotas(pid,owner_ref,period_from,period_to,currency,amount_minor,set_by)
          SELECT gen_random_uuid(),'person:'||md5(i::text)::uuid,current_date-1,current_date+1,'USD',1,'test'
          FROM generate_series(1,1000) i;
          INSERT INTO teams(pid,name,members,set_by) SELECT gen_random_uuid(),'A'||i,'[]'::jsonb,'test'
          FROM generate_series(1,500) i;").execute(db).await.unwrap();
        for owner in [a, b] {
            for (currency, days) in [("USD", 2), ("EUR", 3)] {
                sqlx::query("INSERT INTO quotas(pid,owner_ref,period_from,period_to,currency,amount_minor,set_by)
                    VALUES(gen_random_uuid(),$1,current_date-$2::int,current_date+1,$3,100,$1)")
                    .bind(owner).bind(days).bind(currency).execute(db).await.unwrap();
            }
        }
        request
            .put("/api/quotas/teams")
            .json(&json!({"name":"Z","members":[a,b]}))
            .await
            .assert_status_ok();
        let deal:uuid::Uuid=sqlx::query_scalar("INSERT INTO deals(pid,pipeline_pid,stage_pid,name,amount_minor,currency,closed_at,won)
            VALUES(gen_random_uuid(),gen_random_uuid(),gen_random_uuid(),'Sale',10001,'GBP',now(),true) RETURNING pid")
            .fetch_one(db).await.unwrap();
        for owner in [a, b] {
            sqlx::query("INSERT INTO deal_splits(deal_pid,owner_ref,share_bps,set_by) VALUES($1,$2,5000,$2)")
                .bind(deal).bind(owner).execute(db).await.unwrap();
        }
        sqlx::query("INSERT INTO deal_clawbacks(deal_pid,owner_ref,amount_minor,set_by) VALUES($1,$2,100,$2)")
            .bind(deal).bind(a).execute(db).await.unwrap();
        let teams: Value = request.get("/api/quotas/team-attainment").await.json();
        let row = &teams["rows"][500];
        assert_eq!(row["name"], "Z");
        assert_eq!(row["without_quota"], json!([]));
        assert_eq!(row["currencies"][0]["quota_minor"], 200);
        assert_eq!(row["other_currencies_text"], json!({"GBP":"9901"}));
        let list: Value = request.get("/api/quotas").await.json();
        assert_eq!(list.as_array().unwrap().len(), 1004);
        let standings: Value = request.get("/api/quotas/attainment").await.json();
        assert_eq!(standings["rows"].as_array().unwrap().len(), 1004);
    })
    .await;
}

/// A teammate's currency and a shorter period of one's own must not hide a sale.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn team_other_revenue_excludes_only_shares_already_counted_for_that_worker() {
    request::<App, _, _>(|request, ctx| async move {
        let db = contact_relationship_management::db::pool(&ctx);
        let (a, b, idle) = (a_user(), a_user(), a_user());
        request.put("/api/quotas/teams")
            .json(&json!({"name":"West","members":[a,b,idle]}))
            .await.assert_status_ok();
        for (owner, currency) in [(&a, "USD"), (&b, "EUR")] {
            sqlx::query("INSERT INTO quotas(pid,owner_ref,period_from,period_to,currency,amount_minor,set_by)
                         VALUES(gen_random_uuid(),$1,current_date-10,current_date+1,$2,100,$1)")
                .bind(owner).bind(currency).execute(db).await.unwrap();
        }
        for (owner, currency, amount, days) in [
            (&a, "EUR", 123, 1), (&b, "USD", 50_000, 1), (&b, "USD", 10, 8),
            (&idle, "GBP", 25, 1),
        ] {
            sqlx::query("INSERT INTO deals(pid,pipeline_pid,stage_pid,owner_ref,name,amount_minor,currency,closed_at,won)
                         VALUES(gen_random_uuid(),gen_random_uuid(),gen_random_uuid(),$1,'Sale',$2,$3,now()-make_interval(days=>$4),true)")
                .bind(owner).bind(amount).bind(currency).bind(days).execute(db).await.unwrap();
        }
        let path = "/api/quotas/team-attainment";
        let report: Value = request.get(path).await.json();
        let team = &report["rows"][0];
        assert_eq!(team["without_quota"], json!([idle]));
        assert_eq!(team["other_currencies"], json!({"USD":50_010,"EUR":123}), "{team}");
        assert_eq!(team["currencies"][0]["revenue_minor"], 0);
        assert_eq!(team["currencies"][1]["revenue_minor"], 0);

        // B's new USD quota covers the recent sale only. A still has no EUR quota.
        sqlx::query("INSERT INTO quotas(pid,owner_ref,period_from,period_to,currency,amount_minor,set_by)
                     VALUES(gen_random_uuid(),$1,current_date-3,current_date+1,'USD',100,$1)")
            .bind(&b).execute(db).await.unwrap();
        let report: Value = request.get(path).await.json();
        let team = &report["rows"][0];
        assert_eq!(team["currencies"][1]["revenue_minor_text"], "50000", "{team}");
        assert_eq!(team["currencies"][1]["won_deals"], 1);
        assert_eq!(team["other_currencies_text"], json!({"USD":"10","EUR":"123"}));
    }).await;
}
