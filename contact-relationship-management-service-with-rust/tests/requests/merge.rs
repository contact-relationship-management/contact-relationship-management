//! `POST /api/contacts/{pid}/merge` (CRM-R24): rows move, consent never
//! widens, the refusals hold, and a failure part-way changes nothing.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use serde_json::{Value, json};
use serial_test::serial;

use super::a_person;
use super::openapi_schemas::schema_check::{check, to_json_schema};
use super::seed_contact;

async fn contact(request: &axa_test::TestServer, name: &str, title: Option<&str>) -> String {
    let created: Value = request
        .post("/api/contacts")
        .json(&json!({ "person_ref": a_person(), "display_name": name, "job_title": title }))
        .await
        .json();
    created["pid"].as_str().unwrap().to_string()
}

async fn consent(request: &axa_test::TestServer, pid: &str, action: Option<&str>) {
    if let Some(action) = action {
        request
            .post(&format!("/api/contacts/{pid}/consent"))
            .json(&json!({ "action": action, "source": "test" }))
            .await
            .assert_status_ok();
    }
}

async fn merge(
    request: &axa_test::TestServer,
    from: &str,
    into: &str,
    dry_run: bool,
) -> (u16, Value) {
    let response = request
        .post(&format!("/api/contacts/{from}/merge"))
        .json(&json!({ "into_pid": into, "reason": "same person", "dry_run": dry_run }))
        .await;
    (response.status_code().as_u16(), response.json())
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_merge_moves_everything_and_is_recorded() {
    request::<App, _, _>(|request, _ctx| async move {
        let mut doc: Value = request.get("/api-docs/openapi.json").await.json();
        to_json_schema(&mut doc);
        let survivor = contact(&request, "Ana Ruiz", None).await;
        let merged = contact(&request, "A. Ruiz", Some("VP Sales")).await;
        // Both are in the same nurture sequence: the survivor's enrolment stays.
        let sequence: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Welcome", "steps": [
                { "delay_hours": 0, "template_ref": "welcome-1", "body": "Hello" }] }))
            .await
            .json();
        let seq = sequence["pid"].as_str().unwrap().to_string();
        for pid in [&survivor, &merged] {
            consent(&request, pid, Some("granted")).await;
            request
                .post(&format!("/api/nurture-sequences/{seq}/enrollments"))
                .json(&json!({ "contact_pid": pid }))
                .await
                .assert_status_ok();
        }
        request
            .post("/api/activities")
            .json(&json!({ "subject_kind": "contact", "subject_pid": merged,
                            "kind": "note", "summary": "Met at the conference" }))
            .await
            .assert_status_ok();
        let (pipeline, _) = super::seed_pipeline!(&request).await;
        request
            .post("/api/deals")
            .json(&json!({ "name": "Renewal", "pipeline_pid": pipeline,
                            "amount_minor": 1000_i64, "currency": "GBP",
                            "primary_contact_pid": merged }))
            .await
            .assert_status_ok();
        let group: Value = request
            .post("/api/groups")
            .json(&json!({ "name": "Standards", "purpose": "x" }))
            .await
            .json();
        let g = group["pid"].as_str().unwrap().to_string();
        for pid in [&survivor, &merged] {
            request
                .post(&format!("/api/groups/{g}/members"))
                .json(&json!({ "contact_pid": pid }))
                .await
                .assert_status_ok();
        }

        // A dry run reports and changes nothing.
        let (status, preview) = merge(&request, &merged, &survivor, true).await;
        assert_eq!(status, 200, "{preview}");
        assert_eq!(preview["dry_run"], true);
        assert_eq!(preview["moved"]["activities"], 1);
        assert_eq!(preview["moved"]["deals"], 1);
        assert_eq!(preview["dropped"]["working_group_members"], 1);
        assert_eq!(preview["dropped"]["nurture_enrollments"], 1);
        assert_eq!(preview["moved"]["nurture_enrollments"], 0);
        check(&doc, "ContactMerge", &preview, "merge preview");
        assert_eq!(preview["filled"], json!(["job_title"]));
        request
            .get(&format!("/api/contacts/{merged}"))
            .await
            .assert_status_ok();

        // The real merge.
        let (status, done) = merge(&request, &merged, &survivor, false).await;
        assert_eq!(status, 200, "{done}");
        assert_eq!(done["moved"], preview["moved"]);
        assert_eq!(done["dropped"], preview["dropped"]);
        check(&doc, "ContactMerge", &done, "merge");
        request
            .get(&format!("/api/contacts/{merged}"))
            .await
            .assert_status_not_found();
        let kept: Value = request
            .get(&format!("/api/contacts/{survivor}"))
            .await
            .json();
        assert_eq!(
            kept["contact"]["job_title"], "VP Sales",
            "an empty field is filled"
        );
        assert_eq!(
            kept["contact"]["display_name"], "Ana Ruiz",
            "the survivor's name stays"
        );

        // The survivor's subject-access export covers the merged-in data.
        let export: Value = request
            .get(&format!("/api/contacts/{survivor}/subject-access"))
            .await
            .json();
        assert_eq!(export["activities"].as_array().unwrap().len(), 1);
        assert_eq!(
            export["deals_as_primary_contact"].as_array().unwrap().len(),
            1
        );

        // One audit entry names both contacts and the counts, not values.
        let audits: Value = request.get(&format!("/api/audits/{survivor}")).await.json();
        let entry = audits
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["action"] == "contacts_merged")
            .expect("the merge is audited");
        let text = entry.to_string();
        assert!(text.contains(&merged), "{text}");
        assert!(!text.contains("Met at the conference"), "{text}");
        assert!(!text.contains("VP Sales"), "{text}");

        // The audit chain still verifies.
        let verdict: Value = request.get("/api/audits/verify").await.json();
        assert_eq!(verdict["ok"], true, "{verdict}");

        // Merging again is a conflict, not a second merge.
        let (status, _) = merge(&request, &merged, &survivor, false).await;
        assert_eq!(status, 409);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn consent_never_widens() {
    request::<App, _, _>(|request, _ctx| async move {
        // (survivor, merged, expected). `None` leaves a new contact at "never".
        let cases = [
            (Some("granted"), Some("withdrawn"), "withdrawn"),
            (Some("withdrawn"), Some("granted"), "withdrawn"),
            (None, Some("granted"), "never"),
            (Some("granted"), None, "never"),
            (Some("granted"), Some("granted"), "granted"),
            (None, None, "never"),
        ];
        for (survivor_consent, merged_consent, expected) in cases {
            let survivor = contact(&request, "Survivor", None).await;
            let merged = contact(&request, "Merged", None).await;
            consent(&request, &survivor, survivor_consent).await;
            consent(&request, &merged, merged_consent).await;
            let (status, done) = merge(&request, &merged, &survivor, false).await;
            assert_eq!(status, 200, "{done}");
            assert_eq!(
                done["consent"]["result"], expected,
                "{survivor_consent:?} + {merged_consent:?}"
            );
            let kept: Value = request
                .get(&format!("/api/contacts/{survivor}"))
                .await
                .json();
            assert_eq!(kept["contact"]["marketing_consent"], expected);
            // Both histories are kept, with their original sources.
            let history: Value = request
                .get(&format!("/api/contacts/{survivor}/consent"))
                .await
                .json();
            let expected_events = usize::from(survivor_consent.is_some())
                + usize::from(merged_consent.is_some())
                + usize::from(
                    survivor_consent.is_some_and(|s| s != expected)
                        || survivor_consent.is_none() && expected != "never",
                );
            assert_eq!(
                history.as_array().unwrap().len(),
                expected_events,
                "{history}"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn refusals() {
    request::<App, _, _>(|request, _ctx| async move {
        let a = contact(&request, "Ana", None).await;
        let b = contact(&request, "Ben", None).await;
        let erased = seed_contact!(&request, "Erin").await;
        request
            .post(&format!("/api/contacts/{erased}/erase"))
            .await
            .assert_status_ok();

        // The same contact twice.
        assert_eq!(merge(&request, &a, &a, false).await.0, 422);
        // An erased contact, in either direction.
        assert_eq!(merge(&request, &erased, &a, false).await.0, 422);
        assert_eq!(merge(&request, &a, &erased, false).await.0, 422);
        // A contact that does not exist.
        let nobody = uuid::Uuid::new_v4().to_string();
        assert_eq!(merge(&request, &nobody, &a, false).await.0, 404);
        assert_eq!(merge(&request, &a, &nobody, false).await.0, 404);
        // No reason.
        let missing = request
            .post(&format!("/api/contacts/{a}/merge"))
            .json(&json!({ "into_pid": b, "reason": "  " }))
            .await;
        assert_eq!(missing.status_code().as_u16(), 422);
        // None of that changed anything.
        request
            .get(&format!("/api/contacts/{a}"))
            .await
            .assert_status_ok();
        request
            .get(&format!("/api/contacts/{b}"))
            .await
            .assert_status_ok();
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_failure_part_way_leaves_both_contacts_unchanged() {
    request::<App, _, _>(|request, ctx| async move {
        let survivor = contact(&request, "Ana Ruiz", None).await;
        let merged = contact(&request, "A. Ruiz", Some("VP Sales")).await;
        request
            .post("/api/activities")
            .json(&json!({ "subject_kind": "contact", "subject_pid": merged,
                            "kind": "note", "summary": "kept" }))
            .await
            .assert_status_ok();
        // A ledger row for the merged contact already exists, so the ledger
        // insert at the end of the merge fails, after every row has moved.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "INSERT INTO contact_merges (pid, survivor_pid, merged_pid, merged_person_ref, moved) \
                 VALUES (gen_random_uuid(), gen_random_uuid(), '{merged}', 'person:x', '{{}}')"
        )))
        .execute(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap();
        // A violated unique key is a `409` from axa 0.6, where it was a `500` (CRM-T218).
        let (status, _) = merge(&request, &merged, &survivor, false).await;
        assert_eq!(status, 409);

        request
            .get(&format!("/api/contacts/{merged}"))
            .await
            .assert_status_ok();
        let kept: Value = request
            .get(&format!("/api/contacts/{survivor}"))
            .await
            .json();
        assert!(
            kept["contact"]["job_title"].is_null(),
            "the survivor was not filled"
        );
        let export: Value = request
            .get(&format!("/api/contacts/{merged}/subject-access"))
            .await
            .json();
        assert_eq!(
            export["activities"].as_array().unwrap().len(),
            1,
            "the activity did not move"
        );
    })
    .await;
}

/// CRM-T378: the task gives each survivor the suppression an earlier merge left behind.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_repair_task_restores_suppressions_lost_by_earlier_merges() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let mut pids = Vec::new();
        for name in ["A", "B", "C", "Gone", "Erased", "Bystander"] {
            let pid = seed_contact!(&request, name).await;
            pids.push(pid.parse::<uuid::Uuid>().unwrap());
        }
        let [a, b, c, gone, erased, bystander] = pids[..] else {
            panic!("six contacts")
        };
        // As an earlier build left them: merged, with the suppression on the merged contact only.
        for (from, into) in [(a, b), (b, c), (gone, erased)] {
            sqlx::query(
                "UPDATE contacts SET merged_into_pid = $2, deleted_at = now() WHERE pid = $1",
            )
            .bind(from)
            .bind(into)
            .execute(pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "UPDATE contacts SET person_ref = 'person:00000000-0000-0000-0000-000000000000' \
             WHERE pid = $1",
        )
        .bind(erased)
        .execute(pool)
        .await
        .unwrap();
        for pid in [a, gone] {
            sqlx::query(
                "INSERT INTO email_suppressions (contact_pid, reason) VALUES ($1, 'complaint')",
            )
            .bind(pid)
            .execute(pool)
            .await
            .unwrap();
        }

        let restore = contact_relationship_management::tasks::restore_suppressions::restore;
        assert_eq!(restore(pool).await.unwrap(), 2, "B and C");
        assert_eq!(restore(pool).await.unwrap(), 0, "nothing left to copy");

        let mut suppressed: Vec<uuid::Uuid> =
            sqlx::query_scalar("SELECT contact_pid FROM email_suppressions")
                .fetch_all(pool)
                .await
                .unwrap();
        suppressed.sort();
        let mut expected = vec![a, b, c, gone];
        expected.sort();
        assert_eq!(suppressed, expected, "not {erased} or {bystander}");
    })
    .await;
}

/// CRM-T388: two contacts who both received the same campaign merge cleanly (dry run and apply),
/// keep both message ids, never resend on rerun, and restore cleanly on unmerge.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn merging_and_unmerging_contacts_with_a_common_campaign_keeps_both_deliveries_and_never_resends()
 {
    use contact_relationship_management::mail::{self, Recorder, Sender};
    use contact_relationship_management::unsubscribe::{self, Unsubscriber};
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            mail::set(Sender::Simulated);
            unsubscribe::install(None);
        }
    }
    request::<App, _, _>(|request, ctx| async move {
        let recorder = Recorder::default();
        mail::set(Sender::Recording(recorder.clone()));
        unsubscribe::install(Some(
            Unsubscriber::new(
                "0123456789abcdef0123456789abcdef",
                "https://crm.example.org",
                true,
            )
            .unwrap(),
        ));
        let _restore = Restore;
        let pool = contact_relationship_management::db::pool(&ctx);

        let survivor = seed_contact!(&request, "Surv").await;
        let merged = seed_contact!(&request, "Merg").await;
        for (pid, addr) in [
            (&survivor, "surv@example.test"),
            (&merged, "merg@example.test"),
        ] {
            let detail: Value = request.get(&format!("/api/contacts/{pid}")).await.json();
            let pref = detail["contact"]["person_ref"]
                .as_str()
                .unwrap()
                .to_string();
            contact_relationship_management::clients::prime_email(&pref, addr);
        }

        let seg: Value = request
            .post("/api/segments")
            .json(&json!({ "name": "All", "filter": {} }))
            .await
            .json();
        let camp: Value = request
            .post("/api/campaigns")
            .json(&json!({
                "name": "Common", "currency": "GBP",
                "segment_pid": seg["pid"], "subject": "Hello", "body": "Body"
            }))
            .await
            .json();
        let cpid = camp["pid"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/campaigns/{cpid}/status"))
            .json(&json!({ "to": "scheduled" }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/campaigns/{cpid}/run"))
            .await
            .assert_status_ok();
        assert_eq!(recorder.sent().len(), 2);

        let (dry_status, dry_body) = merge(&request, &merged, &survivor, true).await;
        assert_eq!(dry_status, 200, "{dry_body}");
        assert_eq!(dry_body["moved"]["email_deliveries"], 1);

        let (apply_status, apply_body) = merge(&request, &merged, &survivor, false).await;
        assert_eq!(apply_status, 200, "{apply_body}");
        assert_eq!(apply_body["moved"]["email_deliveries"], 1);

        let export: Value = request
            .get(&format!("/api/contacts/{survivor}/subject-access"))
            .await
            .json();
        let deliveries = export["email_deliveries"].as_array().unwrap();
        assert_eq!(deliveries.len(), 2, "{export}");

        // Re-running the campaign must not mail the survivor again.
        sqlx::query("UPDATE campaigns SET status = 'scheduled' WHERE pid = $1::uuid")
            .bind(&cpid)
            .execute(pool)
            .await
            .unwrap();
        request
            .post(&format!("/api/campaigns/{cpid}/run"))
            .await
            .assert_status_ok();
        assert_eq!(recorder.sent().len(), 2, "must not resend after merge");

        // Unmerge restores each contact's original delivery row.
        let undone: Value = request
            .post(&format!("/api/contacts/{merged}/unmerge"))
            .json(&json!({ "reason": "wrong merge" }))
            .await
            .json();
        assert_eq!(undone["restored"]["email_deliveries"], 1, "{undone}");
        let surv_after: Value = request
            .get(&format!("/api/contacts/{survivor}/subject-access"))
            .await
            .json();
        let merg_after: Value = request
            .get(&format!("/api/contacts/{merged}/subject-access"))
            .await
            .json();
        assert_eq!(surv_after["email_deliveries"].as_array().unwrap().len(), 1);
        assert_eq!(merg_after["email_deliveries"].as_array().unwrap().len(), 1);

        // Rank preservation: when `merged` is `sent` and `survivor` has a `pending` slot, merging
        // keeps `sent` active so a rerun sends zero messages.
        let camp2: Value = request
            .post("/api/campaigns")
            .json(&json!({
                "name": "Rank", "currency": "GBP",
                "segment_pid": seg["pid"], "subject": "Rank", "body": "Body"
            }))
            .await
            .json();
        let cpid2 = camp2["pid"].as_str().unwrap().to_string();
        let c2_uuid = cpid2.parse::<uuid::Uuid>().unwrap();
        let surv_uuid = survivor.parse::<uuid::Uuid>().unwrap();
        let merg_uuid = merged.parse::<uuid::Uuid>().unwrap();
        sqlx::query(
            "INSERT INTO email_deliveries (pid, campaign_pid, contact_pid, state, message_id) \
             VALUES (gen_random_uuid(), $1, $2, 'sent', '<merg-rank@example.test>'), \
                    (gen_random_uuid(), $1, $3, 'pending', NULL)",
        )
        .bind(c2_uuid)
        .bind(merg_uuid)
        .bind(surv_uuid)
        .execute(pool)
        .await
        .unwrap();
        let (rank_status, rank_body) = merge(&request, &merged, &survivor, false).await;
        assert_eq!(rank_status, 200, "{rank_body}");
        request
            .post(&format!("/api/campaigns/{cpid2}/status"))
            .json(&json!({ "to": "scheduled" }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/campaigns/{cpid2}/run"))
            .await
            .assert_status_ok();
        assert_eq!(
            recorder.sent().len(),
            2,
            "sent slot from merged contact must block resend on survivor"
        );
    })
    .await;
}

/// A contact's consent state for `purpose` on `channel`.
async fn state_on(
    request: &axa_test::TestServer,
    pid: &str,
    channel: &str,
    purpose: &str,
) -> String {
    let body: Value = request
        .get(&format!("/api/contacts/{pid}/consents?channel={channel}"))
        .await
        .json();
    body["purposes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["purpose"] == purpose)
        .map_or_else(
            || panic!("no {purpose} on {channel}: {body}"),
            |p| p["state"].as_str().unwrap().to_string(),
        )
}

async fn consent_on(
    request: &axa_test::TestServer,
    pid: &str,
    channel: &str,
    purpose: &str,
    action: &str,
) {
    request
        .post(&format!("/api/contacts/{pid}/consent"))
        .json(
            &json!({ "action": action, "source": "test", "purpose": purpose, "channel": channel }),
        )
        .await
        .assert_status_ok();
}

/// CRM-T500: the stricter side applies to every purpose on every channel, not only to email, in a
/// merge and in its undo.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_merge_and_its_undo_keep_the_stricter_consent_on_every_channel() {
    request::<App, _, _>(|request, _ctx| async move {
        for channel in ["phone", "sms", "post"] {
            for purpose in ["marketing", "newsletter"] {
                let survivor = contact(&request, "Ana Ruiz", None).await;
                let merged = contact(&request, "A. Ruiz", None).await;
                consent_on(&request, &merged, channel, purpose, "withdrawn").await;
                consent_on(&request, &survivor, channel, purpose, "granted").await;
                let (status, body) = merge(&request, &merged, &survivor, false).await;
                assert_eq!(status, 200, "{body}");
                assert_eq!(
                    state_on(&request, &survivor, channel, purpose).await,
                    "withdrawn",
                    "{channel} {purpose} after the merge"
                );

                // A grant made since does not widen the returning contact past the survivor.
                request
                    .post(&format!("/api/contacts/{merged}/unmerge"))
                    .json(&json!({ "reason": "wrong merge" }))
                    .await
                    .assert_status_ok();
                assert_eq!(
                    state_on(&request, &merged, channel, purpose).await,
                    "withdrawn",
                    "{channel} {purpose} after the undo"
                );
            }
        }
        // The undo also tightens what the survivor holds and the returning contact does not.
        let survivor = contact(&request, "Bo Lind", None).await;
        let merged = contact(&request, "B. Lind", None).await;
        consent_on(&request, &merged, "phone", "marketing", "granted").await;
        consent_on(&request, &survivor, "phone", "marketing", "granted").await;
        let (status, body) = merge(&request, &merged, &survivor, false).await;
        assert_eq!(status, 200, "{body}");
        consent_on(&request, &survivor, "phone", "marketing", "withdrawn").await;
        request
            .post(&format!("/api/contacts/{merged}/unmerge"))
            .json(&json!({ "reason": "wrong merge" }))
            .await
            .assert_status_ok();
        assert_eq!(
            state_on(&request, &merged, "phone", "marketing").await,
            "withdrawn"
        );
    })
    .await;
}

/// CRM-T501: a purpose that is withdrawn after a merge has no active enrolment, also when the
/// survivor was the one already withdrawn.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_merge_ends_enrolments_under_a_purpose_the_survivor_had_withdrawn() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        for purpose in ["newsletter", "events", "product_updates"] {
            let survivor = contact(&request, "Ana Ruiz", None).await;
            let merged = contact(&request, "A. Ruiz", None).await;
            consent_on(&request, &survivor, "email", purpose, "withdrawn").await;
            consent_on(&request, &merged, "email", purpose, "granted").await;
            let sequence: Value = request
                .post("/api/nurture-sequences")
                .json(&json!({ "name": purpose, "purpose": purpose, "steps": [
                    { "delay_hours": 0, "template_ref": "w1", "body": "Hello" }] }))
                .await
                .json();
            let seq = sequence["pid"].as_str().unwrap().to_string();
            request
                .post(&format!("/api/nurture-sequences/{seq}/enrollments"))
                .json(&json!({ "contact_pid": merged }))
                .await
                .assert_status_ok();
            let (status, body) = merge(&request, &merged, &survivor, false).await;
            assert_eq!(status, 200, "{body}");
            let active: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM nurture_enrollments \
                 WHERE contact_pid = $1::uuid AND status = 'active' AND deleted_at IS NULL",
            )
            .bind(&survivor)
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(active, 0, "{purpose}");
        }
    })
    .await;
}

/// CRM-T502: the survivor takes the consent jurisdiction it lacks, an undo takes it back, and two
/// different codes stop the merge.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_merge_keeps_the_consent_jurisdiction_or_stops_when_two_differ() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        sqlx::query(
            "INSERT INTO consent_jurisdictions (code, layer) VALUES ('XA', 'national'), ('XB', 'national')",
        )
        .execute(pool)
        .await
        .unwrap();
        let code_of = async |pid: &str| -> Option<String> {
            sqlx::query_scalar("SELECT consent_jurisdiction FROM contacts WHERE pid = $1::uuid")
                .bind(pid)
                .fetch_one(pool)
                .await
                .unwrap()
        };
        let set = async |pid: &str, code: &str| {
            sqlx::query("UPDATE contacts SET consent_jurisdiction = $2 WHERE pid = $1::uuid")
                .bind(pid)
                .bind(code)
                .execute(pool)
                .await
                .unwrap();
        };

        let survivor = contact(&request, "Ana Ruiz", None).await;
        let merged = contact(&request, "A. Ruiz", None).await;
        set(&merged, "XA").await;
        let (status, body) = merge(&request, &merged, &survivor, false).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(code_of(&survivor).await.as_deref(), Some("XA"));
        assert!(
            body["filled"]
                .as_array()
                .unwrap()
                .contains(&json!("consent_jurisdiction")),
            "{body}"
        );
        request
            .post(&format!("/api/contacts/{merged}/unmerge"))
            .json(&json!({ "reason": "wrong merge" }))
            .await
            .assert_status_ok();
        assert_eq!(code_of(&survivor).await, None);
        assert_eq!(code_of(&merged).await.as_deref(), Some("XA"));

        set(&survivor, "XB").await;
        for dry_run in [true, false] {
            let (status, body) = merge(&request, &merged, &survivor, dry_run).await;
            assert_eq!(status, 409, "{body}");
        }
        assert_eq!(code_of(&survivor).await.as_deref(), Some("XB"));
        assert_eq!(code_of(&merged).await.as_deref(), Some("XA"));
    })
    .await;
}

/// CRM-T503: of two deliveries for one campaign, the one that keeps the send slot is the one that
/// says a message may already have gone.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_merge_keeps_the_delivery_that_forbids_another_copy() {
    use contact_relationship_management::models::deliveries;
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        // (survivor's state, failure, handed off), (merged contact's), and whose slot stays.
        let cases = [
            (
                ("pending", None, false),
                ("failed", Some("unknown_final"), true),
                "merged",
            ),
            (
                ("pending", None, false),
                ("failed", Some("unknown"), true),
                "merged",
            ),
            (("pending", None, false), ("sending", None, true), "merged"),
            (
                ("sending", None, false),
                ("failed", Some("unknown_final"), true),
                "merged",
            ),
            (
                ("failed", Some("transient"), false),
                ("failed", Some("unknown_final"), true),
                "merged",
            ),
            (
                ("failed", Some("unknown_final"), true),
                ("pending", None, false),
                "survivor",
            ),
            (
                ("failed", Some("unknown_final"), true),
                ("sent", None, true),
                "merged",
            ),
        ];
        for (mine, theirs, keeps) in cases {
            let survivor = contact(&request, "Ana Ruiz", None).await;
            let merged = contact(&request, "A. Ruiz", None).await;
            let campaign = uuid::Uuid::new_v4();
            let mut ids = Vec::new();
            for (pid, (state, failure, handed_off)) in [(&survivor, mine), (&merged, theirs)] {
                let id: i32 = sqlx::query_scalar(
                    "INSERT INTO email_deliveries \
                     (pid, campaign_pid, contact_pid, state, failure_kind, handed_off, attempts) \
                     VALUES (gen_random_uuid(), $1, $2::uuid, $3, $4, $5, 1) RETURNING id",
                )
                .bind(campaign)
                .bind(pid)
                .bind(state)
                .bind(failure)
                .bind(handed_off)
                .fetch_one(pool)
                .await
                .unwrap();
                ids.push(id);
            }
            let (status, body) = merge(&request, &merged, &survivor, false).await;
            assert_eq!(status, 200, "{body}");
            let active: i32 = sqlx::query_scalar(
                "SELECT id FROM email_deliveries \
                 WHERE campaign_pid = $1 AND superseded_by_merge_pid IS NULL",
            )
            .bind(campaign)
            .fetch_one(pool)
            .await
            .unwrap();
            let want = if keeps == "survivor" { ids[0] } else { ids[1] };
            assert_eq!(active, want, "{mine:?} against {theirs:?}");
            // A claim that lost the slot is not handed to the provider.
            if mine.0 == "sending" {
                let lost = deliveries::Claimed {
                    id: ids[0],
                    contact_pid: survivor.parse().unwrap(),
                    attempt: 1,
                };
                assert!(
                    !deliveries::hold(pool, &lost, "<m@example.test>")
                        .await
                        .unwrap()
                );
            }
        }
    })
    .await;
}
