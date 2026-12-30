//! `GET /api/contacts/{pid}/duplicates` (CRM-R23): other contacts that are
//! probably the same person, best first, with the reasons.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use contact_relationship_management::clients;
use serde_json::{Value, json};
use serial_test::serial;

use super::a_person;
use super::openapi_schemas::schema_check::{check, to_json_schema};

async fn account(request: &axa_test::TestServer, name: &str) -> String {
    let created: Value = request
        .post("/api/accounts")
        .json(&json!({
            "organization_ref": format!("organization:{}", uuid::Uuid::new_v4()),
            "display_name": name,
        }))
        .await
        .json();
    created["pid"].as_str().unwrap().to_string()
}

async fn contact(
    request: &axa_test::TestServer,
    person_ref: &str,
    name: &str,
    title: Option<&str>,
    account_pid: Option<&str>,
) -> String {
    let created: Value = request
        .post("/api/contacts")
        .json(&json!({
            "person_ref": person_ref,
            "display_name": name,
            "job_title": title,
            "account_pid": account_pid,
        }))
        .await
        .json();
    created["pid"].as_str().unwrap().to_string()
}

fn pids(body: &Value) -> Vec<&str> {
    body["duplicates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["contact"]["pid"].as_str().unwrap())
        .collect()
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn finds_likely_duplicates_best_first_with_reasons() {
    request::<App, _, _>(|request, _ctx| async move {
        let mut doc: Value = request.get("/api-docs/openapi.json").await.json();
        to_json_schema(&mut doc);

        let acme = account(&request, "Acme Widgets Inc.").await;
        let globex = account(&request, "Globex").await;
        let person = a_person();
        let target = contact(
            &request,
            &person,
            "Robert Smithson",
            Some("VP Sales"),
            Some(&acme),
        )
        .await;
        // Another wrapper over the same person record: certain.
        let twin = contact(&request, &person, "R. Smithson", None, None).await;
        // The same person written differently, at the same employer.
        let nickname = contact(
            &request,
            &a_person(),
            "Bob Smithson",
            Some("Vice President, Sales"),
            Some(&acme),
        )
        .await;
        // The same name and nothing else known: worth a look, not a match.
        let namesake = contact(&request, &a_person(), "Robert Smithson", None, None).await;
        // The same name at another employer: evidence against, so not offered.
        let elsewhere = contact(
            &request,
            &a_person(),
            "Robert Smithson",
            None,
            Some(&globex),
        )
        .await;
        // Nothing like it.
        let stranger = contact(
            &request,
            &a_person(),
            "Ben Okafor",
            Some("Engineer"),
            Some(&globex),
        )
        .await;

        let response = request
            .get(&format!("/api/contacts/{target}/duplicates"))
            .await;
        response.assert_status_ok();
        let body: Value = response.json();
        check(&doc, "ContactDuplicates", &body, "duplicates");

        assert_eq!(body["contact_pid"], target);
        assert_eq!(body["truncated"], false);
        // Certain first, then the strong match, then the one to look at.
        let found = pids(&body);
        assert_eq!(
            found,
            vec![twin.as_str(), nickname.as_str(), namesake.as_str()],
            "{body}"
        );
        assert!(!found.contains(&elsewhere.as_str()) && !found.contains(&stranger.as_str()));
        assert!(!found.contains(&target.as_str()), "never its own duplicate");

        let certain = &body["duplicates"][0];
        assert_eq!(certain["deterministic"], true);
        assert_eq!(certain["probability"], 1.0);
        let strong = &body["duplicates"][1];
        assert_eq!(strong["verdict"], "match");
        assert!(strong["probability"].as_f64().unwrap() > 0.9);
        assert_eq!(strong["email_checked"], false);
        assert_eq!(body["duplicates"][2]["verdict"], "review");
        // The reasons name fields, never values.
        let fields: Vec<&str> = strong["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["field"].as_str().unwrap())
            .collect();
        assert!(fields.contains(&"organization") && fields.contains(&"given_name"));

        // `limit` caps the answer.
        let limited: Value = request
            .get(&format!("/api/contacts/{target}/duplicates?limit=1"))
            .await
            .json();
        assert_eq!(limited["duplicates"].as_array().unwrap().len(), 1);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn recorded_name_parts_take_precedence_on_both_contacts() {
    request::<App, _, _>(|request, _ctx| async move {
        let target: Value = request
            .post("/api/contacts")
            .json(&json!({
                "person_ref": a_person(), "display_name": "Nora Kim", "given_name": "Amara"
            }))
            .await
            .json();
        let candidate: Value = request
            .post("/api/contacts")
            .json(&json!({
                "person_ref": a_person(), "display_name": "Amara Wells", "family_name": "Kim"
            }))
            .await
            .json();
        let target_pid = target["pid"].as_str().unwrap();
        let candidate_pid = candidate["pid"].as_str().unwrap();
        let display_only = contact(&request, &a_person(), "Amara Kim", None, None).await;
        let namesake = contact(&request, &a_person(), "Nora Kim", None, None).await;

        let response = request
            .get(&format!("/api/contacts/{target_pid}/duplicates"))
            .await;
        response.assert_status_ok();
        let body: Value = response.json();
        let found = pids(&body);
        assert!(found.contains(&candidate_pid), "{body}");
        assert!(found.contains(&display_only.as_str()), "{body}");
        assert!(!found.contains(&namesake.as_str()), "{body}");
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_shared_email_address_rescues_a_changed_surname() {
    request::<App, _, _>(|request, _ctx| async move {
        let (a, b, c) = (a_person(), a_person(), a_person());
        let target = contact(&request, &a, "Ana Ruiz", None, None).await;
        let married = contact(&request, &b, "Ana Berg", None, None).await;
        let namesake = contact(&request, &c, "Ana Ruiz", None, None).await;

        // Without addresses the new surname rules her out.
        let before: Value = request
            .get(&format!("/api/contacts/{target}/duplicates"))
            .await
            .json();
        assert!(!pids(&before).contains(&married.as_str()), "{before}");

        clients::prime_email(&a, "ana@example.test");
        clients::prime_email(&b, "ana@example.test");
        clients::prime_email(&c, "someone.else@example.test");
        let body: Value = request
            .get(&format!("/api/contacts/{target}/duplicates"))
            .await
            .json();
        let found = body["duplicates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["contact"]["pid"] == married)
            .cloned()
            .expect("the shared mailbox brings her back");
        assert_eq!(found["email_checked"], true);
        // Same first name, a new surname and one mailbox: worth a look.
        assert_eq!(found["verdict"], "review", "{found}");
        let email = found["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["field"] == "email")
            .unwrap();
        assert_eq!(email["outcome"], "agree");
        // The same name with a different mailbox is checked and counts against.
        if let Some(other) = body["duplicates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["contact"]["pid"] == namesake)
        {
            assert_eq!(other["email_checked"], true);
            assert_ne!(other["verdict"], "match", "{other}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn unknown_contact_is_not_found_and_reads_are_audited() {
    request::<App, _, _>(|request, _ctx| async move {
        request
            .get(&format!(
                "/api/contacts/{}/duplicates",
                uuid::Uuid::new_v4()
            ))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);

        let target = contact(&request, &a_person(), "Audit Subject", None, None).await;
        request
            .get(&format!("/api/contacts/{target}/duplicates"))
            .await
            .assert_status_ok();
        let trail: Value = request.get(&format!("/api/audits/{target}")).await.json();
        let row = trail
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["action"] == "contact_duplicates_read")
            .unwrap_or_else(|| panic!("no duplicates read in the trail: {trail}"));
        // The entry counts what was compared; it holds no contact data.
        assert!(row.to_string().contains("compared"));
        let verdict: Value = request.get("/api/audits/verify").await.json();
        assert_eq!(verdict["ok"], true, "{verdict}");
    })
    .await;
}

/// CRM-T331: how many labelled pairs the search finds in 20,000 contacts, signed in as a role whose
/// policy hides half of them. The search compares the oldest 5,000, and past them the contacts whose
/// names are like this one's. `truncated` stays true: not everyone was compared. Prints the counts
/// and the times.
#[cfg(feature = "paseto")]
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn recall_on_labelled_pairs_reaches_past_the_pool() {
    const PAIRS: usize = 40;
    let (keys, kid) = super::enforcement::keys_and_kid();
    let _scope = crate::scoped_auth::scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(
            json!({ "rules": [
                { "effect": "deny", "actions": ["read"], "when": { "resource.status": ["inactive"] } },
                { "effect": "allow", "actions": ["read"], "when": {} }
            ] })
            .to_string(),
        );
    });
    let reader = super::enforcement::sign_as(&kid, "recall-reader", &[]);
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let filler = |count: i32| {
            sqlx::query(
                "INSERT INTO contacts (pid, person_ref, display_name, status, preferred_channel, marketing_consent) \
                 SELECT gen_random_uuid(), 'person:' || gen_random_uuid(), \
                 (ARRAY['Ada','Alan','Grace','Mary','Dorothy','Edsger','Barbara','Donald','Frances','John'])[1 + n % 10] \
                 || ' ' || (ARRAY['Lovelace','Turing','Hopper','Jackson','Vaughan','Johnson','Dijkstra','Liskov', \
                 'Knuth','Allen'])[1 + (n / 10) % 10], \
                 CASE WHEN n % 2 = 0 THEN 'inactive' ELSE 'active' END, 'email', 'unknown' \
                 FROM generate_series(1, $1) n",
            )
            .bind(count)
            .execute(pool)
        };
        let add = |name: String| async move {
            let pid = uuid::Uuid::new_v4();
            sqlx::query(
                "INSERT INTO contacts (pid, person_ref, display_name, status, preferred_channel, marketing_consent) \
                 VALUES ($1, 'person:' || gen_random_uuid(), $2, 'active', 'email', 'unknown')",
            )
            .bind(pid)
            .bind(name)
            .execute(pool)
            .await
            .unwrap();
            pid.to_string()
        };
        // Forty surnames nobody else has. Every other partner has a letter left out.
        let surname = |i: usize| {
            let first = ["Bram", "Cold", "Dunn", "Eskd", "Farn", "Glen", "Hawk", "Kirk"][i / 5];
            let last = ["wick", "erby", "stone", "more", "field"][i % 5];
            format!("{first}{last}")
        };
        let partner = |i: usize| {
            let mut name = surname(i);
            if i % 2 == 1 {
                name.remove(5);
            }
            format!("Rosalind {name}")
        };
        filler(2_000).await.unwrap();
        let mut partners = Vec::new();
        for i in 0..PAIRS / 2 {
            partners.push(add(partner(i)).await);
        }
        filler(18_000).await.unwrap();
        for i in PAIRS / 2..PAIRS {
            partners.push(add(partner(i)).await);
        }
        let mut found = [0_usize; 2];
        let mut compared = Vec::new();
        let mut times = Vec::new();
        for (i, wanted) in partners.iter().enumerate() {
            let target = add(format!("Rosalind {}", surname(i))).await;
            let started = std::time::Instant::now();
            let answer = request
                .get(&format!("/api/contacts/{target}/duplicates?limit=100"))
                .add_header("authorization", format!("Bearer {reader}"))
                .await;
            times.push(started.elapsed().as_millis());
            answer.assert_status_ok();
            let answer: Value = answer.json();
            assert_eq!(answer["truncated"], true, "{answer}");
            compared.push(answer["compared"].as_u64().unwrap());
            if answer["duplicates"].as_array().unwrap().iter().any(|d| d["contact"]["pid"] == **wanted) {
                found[i / (PAIRS / 2)] += 1;
            }
        }
        times.sort_unstable();
        println!(
            "recall in 20,000: {} of 20 in the pool, {} of 20 past it; compared {:?}; ms median {}, worst {}",
            found[0], found[1], compared[0], times[PAIRS / 2], times[PAIRS - 1]
        );
        assert_eq!(found, [20, 20], "pairs found in the pool, and past it");
    })
    .await;
}

/// CRM-T331: the best 20 candidates' addresses are asked for together, so a slow person service costs
/// one wait, not 20 in turn. The stand-in answers no candidate until all 20 have been asked for; then
/// one that never answers for them leaves the advice standing, with no address checked.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn addresses_are_asked_for_together_and_a_silent_person_service_costs_one_wait() {
    use axum::extract::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    const ASKED: usize = 20;
    let person = a_person();
    let target_id = person.trim_start_matches("person:").to_string();
    let together = Arc::new(tokio::sync::Barrier::new(ASKED));
    let silent = Arc::new(AtomicBool::new(false));
    let stand_in = axum::Router::new().route(
        "/api/persons/{id}",
        axum::routing::get({
            let silent = silent.clone();
            move |Path(id): Path<String>| async move {
                if id != target_id {
                    if silent.load(Ordering::SeqCst) {
                        std::future::pending::<()>().await;
                    }
                    together.wait().await;
                }
                axum::Json(json!({ "email": "ana@example.test" }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, stand_in).await.unwrap() });
    let mut env = crate::scoped_env::ScopedEnv::default();
    env.set("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL", &url);

    request::<App, _, _>(|request, _ctx| async move {
        let target = contact(&request, &person, "Ana Ruiz", None, None).await;
        for _ in 0..ASKED {
            contact(&request, &a_person(), "Ana Ruiz", None, None).await;
        }
        let _scope = crate::scoped_auth::scoped(|s| s.upstream_mode = clients::Mode::Http);
        let checked = |body: &Value| {
            let found = body["duplicates"].as_array().unwrap();
            assert_eq!(found.len(), ASKED, "{body}");
            found.iter().filter(|d| d["email_checked"] == true).count()
        };
        let path = format!("/api/contacts/{target}/duplicates?limit=100");
        let body: Value = request.get(&path).await.json();
        assert_eq!(checked(&body), ASKED, "{body}");

        silent.store(true, Ordering::SeqCst);
        let started = std::time::Instant::now();
        let body: Value = request.get(&path).await.json();
        assert_eq!(checked(&body), 0, "{body}");
        let took = started.elapsed();
        assert!(
            took.as_secs() < 15,
            "20 waits of 3 s in turn are 60 s: {took:?}"
        );
    })
    .await;
}

/// CRM-T328: a reviewer can defer an ambiguous duplicate pair with a reason and optional review
/// date (symmetric across both contacts), clear the deferral, and contact erasure removes it.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn reviewer_can_defer_and_clear_ambiguous_duplicate_pairs_and_erasure_removes_them() {
    request::<App, _, _>(|request, ctx| async move {
        let mut doc: Value = request.get("/api-docs/openapi.json").await.json();
        to_json_schema(&mut doc);

        let acme = account(&request, "Shared Clinic").await;
        let a = contact(&request, &a_person(), "Samira Patel", None, Some(&acme)).await;
        let b = contact(&request, &a_person(), "Samira Patel", None, Some(&acme)).await;

        // Self-deferral and blank reason are refused.
        request
            .post(&format!("/api/contacts/{a}/duplicates/defer"))
            .json(&json!({ "candidate_pid": a, "reason": "self" }))
            .await
            .assert_status_unprocessable_entity();
        request
            .post(&format!("/api/contacts/{a}/duplicates/defer"))
            .json(&json!({ "candidate_pid": b, "reason": "   " }))
            .await
            .assert_status_unprocessable_entity();

        // Defer the ambiguous pair with a reason and review date.
        let deferred: Value = request
            .post(&format!("/api/contacts/{a}/duplicates/defer"))
            .json(&json!({
                "candidate_pid": b,
                "reason": "Shared household mailbox; awaiting upstream identity confirmation",
                "deferred_until": "2027-01-31"
            }))
            .await
            .json();
        check(&doc, "DuplicateDeferral", &deferred, "defer");
        assert_eq!(
            deferred["reason"],
            "Shared household mailbox; awaiting upstream identity confirmation"
        );
        assert_eq!(deferred["deferred_until"], "2027-01-31");

        // Both sides see the deferral symmetrically without merging.
        for (viewer, other) in [(&a, &b), (&b, &a)] {
            let body: Value = request
                .get(&format!("/api/contacts/{viewer}/duplicates"))
                .await
                .json();
            check(&doc, "ContactDuplicates", &body, "duplicates deferred");
            let entry = body["duplicates"]
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["contact"]["pid"] == other.as_str())
                .expect("candidate still listed as ambiguous");
            assert_eq!(
                entry["deferred"]["reason"],
                "Shared household mailbox; awaiting upstream identity confirmation"
            );
            assert_eq!(entry["deferred"]["deferred_until"], "2027-01-31");
        }

        // Clearing removes the deferral symmetrically.
        let cleared: Value = request
            .delete(&format!(
                "/api/contacts/{b}/duplicates/defer?candidate_pid={a}"
            ))
            .await
            .json();
        check(&doc, "DuplicateDeferralCleared", &cleared, "clear deferral");
        assert_eq!(cleared["cleared"], true);

        let after_clear: Value = request
            .get(&format!("/api/contacts/{a}/duplicates"))
            .await
            .json();
        let entry = after_clear["duplicates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["contact"]["pid"] == b.as_str())
            .unwrap();
        assert!(entry["deferred"].is_null(), "{entry}");

        // Re-defer and erase contact `a`: erasure deletes the deferral row and counts it.
        request
            .post(&format!("/api/contacts/{a}/duplicates/defer"))
            .json(&json!({
                "candidate_pid": b,
                "reason": "Hold pending identity check"
            }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/contacts/{a}/erase"))
            .json(&json!({ "reason": "subject request" }))
            .await
            .assert_status_ok();
        let pool = contact_relationship_management::db::pool(&ctx);
        let remaining: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM duplicate_deferrals \
             WHERE contact_a_pid = $1::uuid OR contact_b_pid = $1::uuid",
        )
        .bind(&a)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(remaining, 0, "erasure deletes duplicate_deferrals");
    })
    .await;
}
