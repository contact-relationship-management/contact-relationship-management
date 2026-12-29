//! The real send path (CRM-T39): per-recipient delivery rows, consent re-checked
//! at send time, retries that never mail a contact twice, and the sender seam.
//!
//! The sender is swapped for a recorder, so no network is used. A separate
//! ignored test in `tests/smtp_live.rs` talks to a real server.

use axa_test::prelude::*;
use axum::http::StatusCode;
use contact_relationship_management::app::App;
use contact_relationship_management::mail::{self, Recorder, Sender};
use contact_relationship_management::models::deliveries;
use contact_relationship_management::settings;
use contact_relationship_management::unsubscribe::{self, Unsubscriber};
use contact_relationship_management::webhook;
use serde_json::{Value, json};
use serial_test::serial;
use uuid::Uuid;

use super::{seed_contact, seed_pipeline};

const SECRET: &str = "0123456789abcdef0123456789abcdef";

/// Puts the simulated sender back when a test ends, even by panic.
struct RestoreSender;

impl Drop for RestoreSender {
    fn drop(&mut self) {
        mail::set(Sender::Simulated);
        unsubscribe::install(None);
    }
}

fn recording() -> (Recorder, RestoreSender) {
    let recorder = Recorder::default();
    mail::set(Sender::Recording(recorder.clone()));
    unsubscribe::install(Some(
        Unsubscriber::new(SECRET, "https://crm.example.org", true).unwrap(),
    ));
    (recorder, RestoreSender)
}

/// Give a contact a mailbox and return `(person_ref, address)`.
macro_rules! give_address {
    ($request:expr, $pid:expr, $address:expr) => {{
        let detail: Value = $request
            .get(&format!("/api/contacts/{}", $pid))
            .await
            .json();
        let person_ref = detail["contact"]["person_ref"]
            .as_str()
            .unwrap()
            .to_string();
        contact_relationship_management::clients::prime_email(&person_ref, $address);
        person_ref
    }};
}

/// Create an everyone-segment and a scheduled campaign over it. Expands to the
/// campaign pid.
macro_rules! scheduled_campaign {
    ($request:expr, $body:expr $(, $code:expr)?) => {{
        let segment: Value = $request
            .post("/api/segments")
            .json(&json!({ "name": "Everyone", "filter": {} }))
            .await
            .json();
        let mut payload = json!({
            "name": "Autumn news",
            "currency": "GBP",
            "segment_pid": segment["pid"],
            "subject": "Autumn news for you",
        });
        if let Some(body) = $body {
            payload["body"] = json!(body);
        }
        $(payload["consent_jurisdiction"] = json!($code);)?
        let campaign: Value = $request.post("/api/campaigns").json(&payload).await.json();
        let pid = campaign["pid"].as_str().unwrap().to_string();
        $request
            .post(&format!("/api/campaigns/{pid}/status"))
            .json(&json!({ "to": "scheduled" }))
            .await
            .assert_status_ok();
        pid
    }};
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_real_send_mails_each_consented_contact_once_and_records_it() {
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let grace = seed_contact!(&request, "Grace Hopper").await;
        // Never consented: must not be mailed even though it has an address.
        let alan: Value = request
            .post("/api/contacts")
            .json(&json!({ "person_ref": super::a_person(), "display_name": "Alan Turing" }))
            .await
            .json();
        give_address!(&request, ada, "ada@example.test");
        give_address!(&request, grace, "grace@example.test");
        give_address!(&request, alan["pid"].as_str().unwrap(), "alan@example.test");

        let campaign = scheduled_campaign!(&request, Some("Hello from the CRM."));
        let run = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await;
        run.assert_status_ok();
        let row: Value = run.json();
        assert_eq!(row["status"], "completed", "{row}");
        assert_eq!(row["recipients"], 2);
        // SMTP acceptance is not delivery: a real sender leaves these at zero.
        assert_eq!(row["delivered"], 0);

        let mut recipients: Vec<String> = recorder.sent().iter().map(|m| m.to.clone()).collect();
        recipients.sort();
        assert_eq!(recipients, ["ada@example.test", "grace@example.test"]);
        let message = &recorder.sent()[0];
        assert_eq!(message.subject, "Autumn news for you");
        assert!(message.text.starts_with("Hello from the CRM."));
        let link = message.unsubscribe_url.as_deref().expect("a link");
        assert!(link.starts_with("https://crm.example.org/unsubscribe/"));
        assert!(message.text.contains(link), "the footer shows the link");
        assert!(message.message_id.starts_with('<') && message.message_id.ends_with('>'));

        let progress: Value = request
            .get(&format!("/api/campaigns/{campaign}/deliveries"))
            .await
            .json();
        assert_eq!(progress["by_state"]["sent"], 2, "{progress}");
        assert_eq!(progress["remaining"], 0);

        // Subject access lists the message, with the id but no address or body.
        let export: Value = request
            .get(&format!("/api/contacts/{ada}/subject-access"))
            .await
            .json();
        let deliveries = export["email_deliveries"].as_array().unwrap();
        assert_eq!(deliveries.len(), 1, "{export}");
        assert_eq!(deliveries[0]["state"], "sent");
        assert!(
            deliveries[0]["message_id"]
                .as_str()
                .unwrap()
                .starts_with('<')
        );
        assert!(!export.to_string().contains("ada@example.test"));

        // A finished campaign cannot be run again.
        assert_eq!(
            request
                .post(&format!("/api/campaigns/{campaign}/run"))
                .await
                .status_code(),
            422
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_failed_send_is_retried_and_nobody_is_mailed_twice() {
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let grace = seed_contact!(&request, "Grace Hopper").await;
        give_address!(&request, ada, "ada@example.test");
        give_address!(&request, grace, "grace@example.test");
        recorder.fail_for("ada@example.test");

        let campaign = scheduled_campaign!(&request, Some("Hello"));
        let first: Value = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .json();
        assert_eq!(
            first["status"], "running",
            "an unfinished send stays open: {first}"
        );
        assert_eq!(first["recipients"], 1);
        let progress: Value = request
            .get(&format!("/api/campaigns/{campaign}/deliveries"))
            .await
            .json();
        assert_eq!(progress["by_state"]["sent"], 1);
        assert_eq!(progress["by_state"]["failed"], 1);
        assert_eq!(progress["remaining"], 1);

        recorder.heal("ada@example.test");
        let second: Value = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .json();
        assert_eq!(second["status"], "completed", "{second}");
        assert_eq!(second["recipients"], 2);
        // Grace was mailed once, in the first run only.
        let mut to: Vec<String> = recorder.sent().iter().map(|m| m.to.clone()).collect();
        to.sort();
        assert_eq!(to, ["ada@example.test", "grace@example.test"]);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_contact_who_matches_after_the_first_run_is_not_added_to_the_campaign() {
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        give_address!(&request, ada, "ada@example.test");
        recorder.fail_for("ada@example.test");
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        let run = format!("/api/campaigns/{campaign}/run");
        let first: Value = request.post(&run).await.json();
        assert_eq!(first["status"], "running", "{first}");

        // Grace consents while the campaign is running.
        let grace = seed_contact!(&request, "Grace Hopper").await;
        give_address!(&request, grace, "grace@example.test");
        recorder.heal("ada@example.test");
        let second: Value = request.post(&run).await.json();
        assert_eq!(second["status"], "completed", "{second}");
        assert_eq!(second["recipients"], 1, "{second}");
        let to: Vec<String> = recorder.sent().iter().map(|m| m.to.clone()).collect();
        assert_eq!(to, ["ada@example.test"]);

        // The next campaign includes her.
        recorder.clear();
        let next = scheduled_campaign!(&request, Some("Again"));
        request
            .post(&format!("/api/campaigns/{next}/run"))
            .await
            .assert_status_ok();
        assert_eq!(recorder.sent().len(), 2);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn consent_withdrawn_between_runs_is_honoured() {
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let grace = seed_contact!(&request, "Grace Hopper").await;
        give_address!(&request, ada, "ada@example.test");
        give_address!(&request, grace, "grace@example.test");
        recorder.fail_for("ada@example.test");
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .assert_status_success();

        // Ada's send failed; before the retry she withdraws consent.
        request
            .post(&format!("/api/contacts/{ada}/consent"))
            .json(&json!({ "action": "withdrawn", "source": "web form" }))
            .await
            .assert_status_ok();
        recorder.heal("ada@example.test");
        let second: Value = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .json();
        assert_eq!(second["status"], "completed", "{second}");
        assert!(
            recorder.sent().iter().all(|m| m.to != "ada@example.test"),
            "a contact who withdrew was mailed"
        );
        let progress: Value = request
            .get(&format!("/api/campaigns/{campaign}/deliveries"))
            .await
            .json();
        assert_eq!(progress["by_state"]["suppressed"], 1, "{progress}");
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_contact_with_no_address_is_recorded_not_mailed() {
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let _ = ada; // consented, but no address is primed for her
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        let row: Value = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .json();
        assert!(recorder.sent().is_empty());
        assert_eq!(row["recipients"], 0);
        let progress: Value = request
            .get(&format!("/api/campaigns/{campaign}/deliveries"))
            .await
            .json();
        assert_eq!(progress["by_state"]["no_address"], 1, "{progress}");
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_real_sender_needs_a_body_but_the_simulated_one_does_not() {
    request::<App, _, _>(|request, _ctx| async move {
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        give_address!(&request, ada, "ada@example.test");
        let campaign = scheduled_campaign!(&request, None::<&str>);
        {
            let (recorder, _restore) = recording();
            let response = request
                .post(&format!("/api/campaigns/{campaign}/run"))
                .await;
            assert_eq!(response.status_code(), 422);
            assert!(recorder.sent().is_empty());
        }
        // Back to the simulated sender: no body needed, nothing leaves.
        let row: Value = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .json();
        assert_eq!(row["status"], "completed");
        assert_eq!(
            row["delivered"], 1,
            "simulated engagement counters are kept"
        );
    })
    .await;
}

/// List what is due and claim each, as a run does row by row, without sending.
async fn claim_due(pool: &sqlx::PgPool, campaign: Uuid, limit: i64) -> Vec<deliveries::Claimed> {
    let mut claims = Vec::new();
    for row in deliveries::due(pool, campaign, limit).await.unwrap() {
        claims.extend(deliveries::claim(pool, campaign, row).await.unwrap());
    }
    claims
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn two_runs_claim_different_rows() {
    request::<App, _, _>(|request, ctx| async move {
        let campaign = Uuid::new_v4();
        let contacts: Vec<Uuid> = (0..20).map(|_| Uuid::new_v4()).collect();
        let pool = contact_relationship_management::db::pool(&ctx);
        deliveries::ensure_rows(&mut pool.acquire().await.unwrap(), campaign, &contacts)
            .await
            .unwrap();
        // Asking again adds nothing.
        deliveries::ensure_rows(&mut pool.acquire().await.unwrap(), campaign, &contacts)
            .await
            .unwrap();
        let (a, b) = tokio::join!(claim_due(pool, campaign, 20), claim_due(pool, campaign, 20),);
        let mut all: Vec<i32> = a.iter().chain(b.iter()).map(|c| c.id).collect();
        let claimed = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), claimed, "a row was claimed twice");
        assert_eq!(claimed, 20, "every row is claimed exactly once");
        // Everything is now `sending`, so a third claim finds nothing.
        assert!(claim_due(pool, campaign, 20).await.is_empty());
        let _ = request;
    })
    .await;
}

/// CRM-T395, through a real run: a later run takes the delivery up while this run holds it, once
/// before the hand-off and once after the send. A trigger the test adds stands for the later run,
/// raising the row's attempt at the chosen moment. Before the hand-off nothing is sent; after it,
/// the message has left but this run neither settles the row nor records a touch: the later run
/// owns the outcome.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_run_that_loses_its_claim_neither_sends_nor_settles_what_it_lost() {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let pool = contact_relationship_management::db::pool(&ctx);
        let ada = seed_contact!(&request, "Ada").await;
        give_address!(&request, ada, "ada@example.test");
        // Before the hand-off: when the run first notes its consent basis. After the send: when it
        // holds the row to hand the message off, so the send goes ahead and the settlement finds a
        // later attempt. The basis is noted again, unchanged, after the address lookup, so the
        // hold is the second update that leaves the basis as it was.
        for (moment, function, sends) in [
            (
                "before the hand-off",
                "CREATE FUNCTION crm_t395_take_over() RETURNS trigger LANGUAGE plpgsql AS \
                 $$ BEGIN IF NEW.basis IS DISTINCT FROM OLD.basis THEN \
                 NEW.attempts := OLD.attempts + 1; END IF; RETURN NEW; END $$",
                0,
            ),
            (
                "after the send",
                "CREATE FUNCTION crm_t395_take_over() RETURNS trigger LANGUAGE plpgsql AS \
                 $$ BEGIN IF OLD.basis IS NOT NULL AND NEW.basis IS NOT DISTINCT FROM OLD.basis \
                 AND OLD.state = 'sending' AND NEW.state = 'sending' THEN \
                 IF nextval('crm_t395_seen') = 2 THEN \
                 NEW.attempts := OLD.attempts + 1; END IF; END IF; RETURN NEW; END $$",
                1,
            ),
        ] {
            recorder.clear();
            let campaign = scheduled_campaign!(&request, Some("Hello"));
            for sql in [
                "CREATE SEQUENCE crm_t395_seen",
                function,
                "CREATE TRIGGER crm_t395_take_over BEFORE UPDATE ON email_deliveries \
                 FOR EACH ROW EXECUTE FUNCTION crm_t395_take_over()",
            ] {
                sqlx::query(sql).execute(pool).await.unwrap();
            }
            let run = request
                .post(&format!("/api/campaigns/{campaign}/run"))
                .await;
            for sql in [
                "DROP TRIGGER crm_t395_take_over ON email_deliveries",
                "DROP FUNCTION crm_t395_take_over()",
                "DROP SEQUENCE crm_t395_seen",
            ] {
                sqlx::query(sql).execute(pool).await.unwrap();
            }
            assert!(run.status_code().is_success(), "{moment}: {}", run.text());
            assert_eq!(
                recorder.sent().len(),
                sends,
                "{moment}: messages handed off"
            );
            let (state, attempts, message): (String, i32, Option<String>) = sqlx::query_as(
                "SELECT state, attempts, message_id FROM email_deliveries \
                 WHERE campaign_pid = $1::uuid",
            )
            .bind(campaign.to_string())
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(state, "sending", "{moment}: the later run's to settle");
            assert_eq!(attempts, 2, "{moment}: the later run's attempt stands");
            // The id of what was handed off is on the row, so an event for it finds the contact
            // though this run settles nothing (CRM-T426).
            let handed_off = recorder.sent().first().map(|m| m.message_id.clone());
            assert_eq!(
                message, handed_off,
                "{moment}: the message handed off, if any"
            );
            let touches: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM activities WHERE subject_pid = $1::uuid \
                 AND summary LIKE '%Autumn news%'",
            )
            .bind(ada.to_string())
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(touches, 0, "{moment}: no touch from the run that lost");
        }
    })
    .await;
}

/// CRM-T395: a claim left for longer than the abandonment time is taken up by a second run. The
/// first run, still alive, can then neither hand the message off, settle the row nor release it;
/// the second can.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_claim_taken_over_by_a_later_run_cannot_send_or_settle() {
    request::<App, _, _>(|request, ctx| async move {
        let campaign = Uuid::new_v4();
        let contact = Uuid::new_v4();
        let pool = contact_relationship_management::db::pool(&ctx);
        // Only a campaign that resends an unknown outcome takes a handed-off claim up (CRM-T380).
        sqlx::query(
            "INSERT INTO campaigns (pid, kind, name, status, currency, unknown_outcome) \
             VALUES ($1, 'email', 'Takeover', 'running', 'GBP', 'resend')",
        )
        .bind(campaign)
        .execute(pool)
        .await
        .unwrap();
        deliveries::ensure_rows(&mut pool.acquire().await.unwrap(), campaign, &[contact])
            .await
            .unwrap();
        let first = claim_due(pool, campaign, 10).await;
        assert_eq!(first.len(), 1);
        let first = first[0];
        // The live claim holds the row, and holding it again is fine.
        assert!(
            deliveries::hold(pool, &first, "<first@example.test>")
                .await
                .unwrap()
        );

        // The first run stalls past the abandonment time; a second run takes the row up.
        sqlx::query(
            "UPDATE email_deliveries SET updated_at = now() - interval '11 minutes' WHERE id = $1",
        )
        .bind(first.id)
        .execute(pool)
        .await
        .unwrap();
        let second = claim_due(pool, campaign, 10).await;
        assert_eq!(second.len(), 1);
        let second = second[0];
        assert_eq!(second.id, first.id);
        assert!(second.attempt > first.attempt);

        // The first run wakes: it may not note its consent basis, hand off, settle or release.
        let basis = serde_json::json!({ "stale": true });
        assert!(
            !deliveries::note_claim_basis(pool, &first, &basis)
                .await
                .unwrap()
        );
        assert!(
            deliveries::note_claim_basis(pool, &second, &serde_json::json!({ "live": true }))
                .await
                .unwrap()
        );
        assert!(
            !deliveries::hold(pool, &first, "<stale@example.test>")
                .await
                .unwrap()
        );
        assert!(
            !deliveries::settle_claim(
                pool,
                &first,
                deliveries::Settlement::Sent,
                Some("<stale@example.test>"),
                None
            )
            .await
            .unwrap()
        );
        deliveries::release(pool, &first).await.unwrap();
        let state: String = sqlx::query_scalar("SELECT state FROM email_deliveries WHERE id = $1")
            .bind(first.id)
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(state, "sending", "the stale run changed the row");

        // The second run sends and settles, once.
        assert!(
            deliveries::hold(pool, &second, "<live@example.test>")
                .await
                .unwrap()
        );
        assert!(
            deliveries::settle_claim(
                pool,
                &second,
                deliveries::Settlement::Sent,
                Some("<live@example.test>"),
                None
            )
            .await
            .unwrap()
        );
        assert!(
            !deliveries::settle_claim(
                pool,
                &second,
                deliveries::Settlement::Transient,
                None,
                Some("again")
            )
            .await
            .unwrap(),
            "a settled row is not settled twice"
        );
        let (state, message): (String, Option<String>) =
            sqlx::query_as("SELECT state, message_id FROM email_deliveries WHERE id = $1")
                .bind(first.id)
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(state, "sent");
        assert_eq!(message.as_deref(), Some("<live@example.test>"));
        let basis: serde_json::Value =
            sqlx::query_scalar("SELECT basis FROM email_deliveries WHERE id = $1")
                .bind(first.id)
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(
            basis,
            serde_json::json!({ "live": true }),
            "the stale run wrote the basis"
        );
        let _ = request;
    })
    .await;
}

/// The path of a link under the public URL.
fn link_path(url: &str) -> String {
    url.strip_prefix("https://crm.example.org")
        .expect("under the public url")
        .to_string()
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_unsubscribe_link_withdraws_consent_and_stops_the_next_send() {
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let grace = seed_contact!(&request, "Grace Hopper").await;
        give_address!(&request, ada, "ada@example.test");
        give_address!(&request, grace, "grace@example.test");
        // Grace's first send fails, so a second run is still to come.
        recorder.fail_for("grace@example.test");
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .assert_status_success();

        // Grace follows no link; Ada's message has one.
        let ada_mail = recorder
            .sent()
            .into_iter()
            .find(|m| m.to == "ada@example.test")
            .unwrap();
        let path = link_path(ada_mail.unsubscribe_url.as_deref().unwrap());

        // Opening the link (a mail scanner would) changes nothing.
        let page = request.get(&path).await;
        page.assert_status_ok();
        assert!(page.text().contains("<form method=\"post\""));
        let before: Value = request.get(&format!("/api/contacts/{ada}")).await.json();
        assert_eq!(before["contact"]["marketing_consent"], "granted");

        // The one-click POST withdraws, with no credentials.
        request.post(&path).await.assert_status_ok();
        let after: Value = request.get(&format!("/api/contacts/{ada}")).await.json();
        assert_eq!(
            after["contact"]["marketing_consent"], "withdrawn",
            "{after}"
        );
        let history: Value = request
            .get(&format!("/api/contacts/{ada}/consent"))
            .await
            .json();
        let last = history.as_array().unwrap().last().unwrap().clone();
        assert_eq!(last["action"], "withdrawn");
        assert_eq!(last["source"], "unsubscribe-link");

        // A repeat is harmless and records nothing more.
        request.post(&path).await.assert_status_ok();
        let again: Value = request
            .get(&format!("/api/contacts/{ada}/consent"))
            .await
            .json();
        assert_eq!(
            again.as_array().unwrap().len(),
            history.as_array().unwrap().len()
        );

        // A forged or damaged link is refused, and nothing else changes.
        let bad = format!("{path}x");
        request.post(&bad).await.assert_status_not_found();
        request
            .get("/unsubscribe/garbage")
            .await
            .assert_status_not_found();
        let grace_now: Value = request.get(&format!("/api/contacts/{grace}")).await.json();
        assert_eq!(grace_now["contact"]["marketing_consent"], "granted");

        // Ada is not mailed again.
        recorder.heal("grace@example.test");
        request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .assert_status_ok();
        let to_ada = recorder
            .sent()
            .iter()
            .filter(|m| m.to == "ada@example.test")
            .count();
        assert_eq!(to_ada, 1, "Ada was mailed after unsubscribing");
    })
    .await;
}

const WEBHOOK_SECRET: &str = "webhook-secret-0123456789abcdef-xyz";

/// Post a signed provider event; expands to the response.
macro_rules! provider_event {
    ($request:expr, $message_id:expr, $event:expr) => {{
        let body = json!({ "message_id": $message_id, "event": $event }).to_string();
        let timestamp = jiff::Timestamp::now().as_second().to_string();
        let signature = webhook::sign(WEBHOOK_SECRET, &timestamp, body.as_bytes());
        $request
            .post("/webhooks/email")
            .add_header("x-crm-timestamp", timestamp)
            .add_header("x-crm-signature", signature)
            .add_header("content-type", "application/json")
            .bytes(body.into())
            .await
    }};
}

/// A spam complaint is a no to everything: every purpose the contact had granted is withdrawn, not
/// only the one the message was sent for, and one already withdrawn is left as it was.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_complaint_withdraws_every_purpose_the_contact_had_granted() {
    settings::update(|s| s.webhook_secret = Some(WEBHOOK_SECRET.to_string()));
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let pid = seed_contact!(&request, "Many Purposes").await;
        give_address!(&request, pid, "many@example.test");
        for purpose in ["newsletter", "events"] {
            request
                .post(&format!("/api/contacts/{pid}/consent"))
                .json(&json!({ "action": "granted", "source": "preference page", "purpose": purpose }))
                .await
                .assert_status_ok();
        }
        // One purpose already withdrawn before the complaint stays withdrawn, once.
        request
            .post(&format!("/api/contacts/{pid}/consent"))
            .json(&json!({ "action": "withdrawn", "source": "preference page", "purpose": "events" }))
            .await
            .assert_status_ok();
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .assert_status_ok();
        let id = recorder
            .sent()
            .into_iter()
            .find(|m| m.to == "many@example.test")
            .expect("the contact was mailed")
            .message_id;
        provider_event!(&request, &id, "complaint").assert_status_ok();

        let after: Value = request
            .get(&format!("/api/contacts/{pid}/consents"))
            .await
            .json();
        let states: Vec<(String, String)> = after["purposes"]
            .as_array()
            .unwrap_or_else(|| panic!("{after}"))
            .iter()
            .map(|p| (p["purpose"].to_string(), p["state"].to_string()))
            .collect();
        assert!(!states.is_empty(), "{after}");
        for (purpose, state) in &states {
            assert_eq!(state, "\"withdrawn\"", "{purpose} after a complaint: {after}");
        }
        // The history holds one withdrawal for the complaint per purpose that was still granted.
        let history: Value = request
            .get(&format!("/api/contacts/{pid}/consent"))
            .await
            .json();
        let complaints = history
            .as_array()
            .unwrap_or_else(|| panic!("{history}"))
            .iter()
            .filter(|h| h["source"] == "complaint")
            .count();
        assert!(complaints >= 2, "marketing and newsletter: {history}");

        // The preference page of a contact who has withdrawn from everything says so for each purpose.
        let link: Value = request
            .post(&format!("/api/contacts/{pid}/preferences-link"))
            .await
            .json();
        let page = request
            .get(link["url"].as_str().unwrap().trim_start_matches("https://crm.example.org"))
            .await
            .text();
        assert!(page.contains("You do not receive these."), "{page}");
        assert!(!page.contains("You receive these."), "{page}");
    })
    .await;
    settings::update(|s| s.webhook_secret = None);
}

/// A vendor callback is answered `404`, as if the route did not exist, until a secret is set to check
/// it against; the generic route and an unknown vendor are `404` too.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_vendor_callback_is_not_found_while_no_webhook_secret_is_set() {
    settings::update(|s| s.webhook_secret = None);
    request::<App, _, _>(|request, _ctx| async move {
        for provider in ["brevo", "mailjet", "sendgrid", "no-such-vendor"] {
            request
                .post(&format!("/webhooks/email/{provider}"))
                .json(&json!([]))
                .await
                .assert_status(StatusCode::NOT_FOUND);
        }
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn provider_events_count_deliveries_and_suppress_bounces_and_complaints() {
    settings::update(|s| s.webhook_secret = Some(WEBHOOK_SECRET.to_string()));
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let grace = seed_contact!(&request, "Grace Hopper").await;
        let alan = seed_contact!(&request, "Alan Turing").await;
        give_address!(&request, ada, "ada@example.test");
        give_address!(&request, grace, "grace@example.test");
        give_address!(&request, alan, "alan@example.test");
        let first = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{first}/run"))
            .await
            .assert_status_ok();
        let id_of = |to: &str| {
            recorder
                .sent()
                .into_iter()
                .find(|m| m.to == to)
                .unwrap()
                .message_id
        };

        // Unsigned, badly signed and stale requests are refused.
        request
            .post("/webhooks/email")
            .json(&json!({ "message_id": id_of("ada@example.test"), "event": "delivered" }))
            .await
            .assert_status_unauthorized();

        // A delivery is counted once, however often it is reported.
        let ada_id = id_of("ada@example.test");
        let first_report: Value = provider_event!(&request, &ada_id, "delivered").json();
        assert_eq!(first_report["result"], "recorded");
        let repeat: Value = provider_event!(&request, &ada_id, "delivered").json();
        assert_eq!(repeat["result"], "duplicate");
        let campaigns: Value = request.get("/api/campaigns").await.json();
        let row = campaigns
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["pid"] == first)
            .unwrap();
        assert_eq!(row["delivered"], 1, "{row}");

        // A message we never sent is acknowledged and ignored.
        let unknown: Value = provider_event!(&request, "<nope@crm.invalid>", "bounce_hard").json();
        assert_eq!(unknown["result"], "unknown_message");

        // A hard bounce suppresses the mailbox; a complaint also withdraws consent.
        provider_event!(&request, &id_of("grace@example.test"), "bounce_hard").assert_status_ok();
        provider_event!(&request, &id_of("alan@example.test"), "complaint").assert_status_ok();
        let alan_now: Value = request.get(&format!("/api/contacts/{alan}")).await.json();
        assert_eq!(alan_now["contact"]["marketing_consent"], "withdrawn");
        let grace_now: Value = request.get(&format!("/api/contacts/{grace}")).await.json();
        assert_eq!(grace_now["contact"]["marketing_consent"], "granted");

        // A later campaign mails only Ada.
        recorder.clear();
        let second = scheduled_campaign!(&request, Some("Again"));
        request
            .post(&format!("/api/campaigns/{second}/run"))
            .await
            .assert_status_ok();
        let to: Vec<String> = recorder.sent().iter().map(|m| m.to.clone()).collect();
        assert_eq!(to, ["ada@example.test"], "a suppressed mailbox was mailed");
    })
    .await;
    settings::update(|s| s.webhook_secret = None);
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn brevo_and_mailjet_callbacks_are_authenticated_and_applied() {
    use base64::Engine as _;
    settings::update(|s| s.webhook_secret = Some(WEBHOOK_SECRET.to_string()));
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let grace = seed_contact!(&request, "Grace Hopper").await;
        give_address!(&request, ada, "ada@example.test");
        give_address!(&request, grace, "grace@example.test");
        let first = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{first}/run"))
            .await
            .assert_status_ok();
        let bare = |to: &str| {
            recorder
                .sent()
                .into_iter()
                .find(|m| m.to == to)
                .unwrap()
                .message_id
                .trim_matches(|c| c == '<' || c == '>')
                .to_string()
        };

        // No credential, or a wrong one, is refused; an unknown vendor is 404.
        let brevo = json!({ "event": "hard_bounce", "tags": [bare("ada@example.test")] });
        request
            .post("/webhooks/email/brevo")
            .json(&brevo)
            .await
            .assert_status_unauthorized();
        request
            .post("/webhooks/email/brevo")
            .add_header("authorization", "Bearer wrong")
            .json(&brevo)
            .await
            .assert_status_unauthorized();
        request
            .post("/webhooks/email/acme")
            .add_header("authorization", format!("Bearer {WEBHOOK_SECRET}"))
            .json(&brevo)
            .await
            .assert_status_not_found();

        // Brevo, bearer token: a hard bounce suppresses; a repeat changes nothing.
        let ok: Value = request
            .post("/webhooks/email/brevo")
            .add_header("authorization", format!("Bearer {WEBHOOK_SECRET}"))
            .json(&brevo)
            .await
            .json();
        assert_eq!(ok["recorded"], 1, "{ok}");
        let again: Value = request
            .post("/webhooks/email/brevo")
            .add_header("x-crm-webhook-token", WEBHOOK_SECRET)
            .json(&brevo)
            .await
            .json();
        assert_eq!(again["recorded"], 0);
        let state: Value = request
            .get(&format!("/api/contacts/{ada}/email-suppression"))
            .await
            .json();
        assert_eq!(state["suppressed"], true, "{state}");

        // Mailjet, basic auth, an array: a complaint withdraws consent, and the open that follows it is
        // engagement from someone who no longer consents, so it is read but not recorded.
        let basic =
            base64::engine::general_purpose::STANDARD.encode(format!("crm:{WEBHOOK_SECRET}"));
        let batch = json!([
            { "event": "spam", "CustomID": bare("grace@example.test") },
            { "event": "open", "CustomID": bare("grace@example.test") }
        ]);
        let done: Value = request
            .post("/webhooks/email/mailjet")
            .add_header("authorization", format!("Basic {basic}"))
            .json(&batch)
            .await
            .json();
        assert_eq!(done["received"], 2, "{done}");
        assert_eq!(done["recorded"], 1, "{done}");
        let grace_now: Value = request.get(&format!("/api/contacts/{grace}")).await.json();
        assert_eq!(grace_now["contact"]["marketing_consent"], "withdrawn");
    })
    .await;
    settings::update(|s| s.webhook_secret = None);
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn cloud_and_relay_callbacks_are_authenticated_and_matched() {
    use hmac::{Hmac, KeyInit, Mac};
    const SIGNING: &str = "mailgun-signing-key";
    settings::update(|s| {
        s.webhook_secret = Some(WEBHOOK_SECRET.to_string());
        s.mailgun_signing_key = Some(SIGNING.to_string());
    });
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let mut contacts = Vec::new();
        for (name, address) in [
            ("Ada Lovelace", "ada@example.test"),
            ("Grace Hopper", "grace@example.test"),
            ("Alan Turing", "alan@example.test"),
            ("Edsger Dijkstra", "edsger@example.test"),
        ] {
            let pid = seed_contact!(&request, name).await;
            give_address!(&request, pid, address);
            contacts.push(pid);
        }
        let first = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{first}/run"))
            .await
            .assert_status_ok();
        let id_of = |to: &str| {
            recorder
                .sent()
                .into_iter()
                .find(|m| m.to == to)
                .unwrap()
                .message_id
        };
        let bare = |to: &str| id_of(to).trim_matches(|c| c == '<' || c == '>').to_string();
        let bearer = format!("Bearer {WEBHOOK_SECRET}");
        let suppressed = |pid: &str| {
            let pid = pid.to_string();
            let request = &request;
            async move {
                let state: Value = request
                    .get(&format!("/api/contacts/{pid}/email-suppression"))
                    .await
                    .json();
                state["suppressed"] == true
            }
        };

        // SES through SNS: an unconfirmed subscription to a non-AWS host is
        // not fetched; a permanent bounce suppresses.
        let subscribe = json!({ "Type": "SubscriptionConfirmation", "SubscribeURL": "https://evil.example/" });
        let answer: Value = request
            .post("/webhooks/email/ses")
            .add_header("authorization", bearer.clone())
            .json(&subscribe)
            .await
            .json();
        assert_eq!(answer["confirmed"], false);
        let event = json!({ "eventType": "Bounce", "bounce": { "bounceType": "Permanent" },
            "mail": { "tags": { "crm_message_id": [bare("ada@example.test").replacen('@', "_at_", 1)] } } });
        let wrapped = json!({ "Type": "Notification", "Message": event.to_string() });
        request
            .post("/webhooks/email/ses")
            .json(&wrapped)
            .await
            .assert_status_unauthorized();
        let done: Value = request
            .post("/webhooks/email/ses")
            .add_header("authorization", bearer.clone())
            .json(&wrapped)
            .await
            .json();
        assert_eq!(done["recorded"], 1, "{done}");
        assert!(suppressed(&contacts[0]).await);

        // Azure: the handshake needs no credential; reports match the id
        // Azure returned at send, which we note on the row.
        let handshake = json!([{ "eventType": "Microsoft.EventGrid.SubscriptionValidationEvent",
            "data": { "validationCode": "code-1" } }]);
        let echoed: Value = request.post("/webhooks/email/azure").json(&handshake).await.json();
        assert_eq!(echoed["validationResponse"], "code-1");
        sqlx::query("UPDATE email_deliveries SET provider_id = 'op-grace' WHERE message_id = $1").bind(id_of("grace@example.test")).execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        let report = json!([{ "eventType": "Microsoft.Communication.EmailDeliveryReportReceived",
            "data": { "messageId": "op-grace", "status": "Bounced" } }]);
        let done: Value = request
            .post("/webhooks/email/azure")
            .add_header("x-crm-webhook-token", WEBHOOK_SECRET)
            .json(&report)
            .await
            .json();
        assert_eq!(done["recorded"], 1, "{done}");
        assert!(suppressed(&contacts[1]).await);

        // Mailgun: authenticated by its own body signature, not our secret.
        let timestamp = jiff::Timestamp::now().as_second().to_string();
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(SIGNING.as_bytes()).unwrap();
        mac.update(timestamp.as_bytes());
        mac.update(b"token-1");
        let signature = mac
            .finalize()
            .into_bytes()
            .iter()
            .fold(String::new(), |mut hex, b| {
                use std::fmt::Write as _;
                let _ = write!(hex, "{b:02x}");
                hex
            });
        let signed = |signature: &str| {
            json!({ "signature": { "timestamp": timestamp, "token": "token-1", "signature": signature },
                "event-data": { "event": "failed", "severity": "permanent",
                    "user-variables": { "crm_message_id": bare("alan@example.test") } } })
        };
        request
            .post("/webhooks/email/mailgun")
            .add_header("authorization", bearer.clone())
            .json(&signed("00"))
            .await
            .assert_status_unauthorized();
        let done: Value = request
            .post("/webhooks/email/mailgun")
            .json(&signed(&signature))
            .await
            .json();
        assert_eq!(done["recorded"], 1, "{done}");
        assert!(suppressed(&contacts[2]).await);

        // SendGrid: our secret, a batch, custom arg at the top level.
        let batch = json!([{ "event": "spamreport", "crm_message_id": bare("edsger@example.test") }]);
        let done: Value = request
            .post("/webhooks/email/sendgrid")
            .add_header("authorization", bearer.clone())
            .json(&batch)
            .await
            .json();
        assert_eq!(done["recorded"], 1, "{done}");
        let edsger: Value = request.get(&format!("/api/contacts/{}", contacts[3])).await.json();
        assert_eq!(edsger["contact"]["marketing_consent"], "withdrawn");
    })
    .await;
    settings::update(|s| {
        s.webhook_secret = None;
        s.mailgun_signing_key = None;
    });
}

const MAILGUN_KEY: &str = "mailgun-signing-key";

/// A complaint about `message_id` as Mailgun sends it, signed `age` seconds ago.
fn mailgun_complaint(token: &str, age: i64, message_id: &str) -> Value {
    use hmac::{Hmac, KeyInit, Mac};
    use std::fmt::Write as _;
    let timestamp = (jiff::Timestamp::now().as_second() - age).to_string();
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(MAILGUN_KEY.as_bytes()).unwrap();
    mac.update(timestamp.as_bytes());
    mac.update(token.as_bytes());
    let mut signature = String::new();
    for byte in mac.finalize().into_bytes() {
        write!(signature, "{byte:02x}").unwrap();
    }
    json!({
        "signature": { "timestamp": timestamp, "token": token, "signature": signature },
        "event-data": { "event": "complained",
            "user-variables": { "crm_message_id": message_id.trim_matches(['<', '>']) } }
    })
}

/// Puts the Mailgun signing key back to unset when a test ends, even by panic.
struct RestoreMailgunKey;

impl Drop for RestoreMailgunKey {
    fn drop(&mut self) {
        settings::update(|s| s.mailgun_signing_key = None);
    }
}

/// CRM-T431: a Mailgun callback is spent once its event is stored, not before. When the database
/// fails, the same callback sent again is applied; after that it is a replay.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_mailgun_complaint_the_database_refused_is_applied_when_it_is_sent_again() {
    settings::update(|s| s.mailgun_signing_key = Some(MAILGUN_KEY.to_string()));
    let _key = RestoreMailgunKey;
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let pool = contact_relationship_management::db::pool(&ctx);
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        give_address!(&request, ada, "ada@example.test");
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .assert_status_ok();
        let callback = mailgun_complaint("t431-refused", 0, &recorder.sent()[0].message_id);

        for statement in [
            "CREATE FUNCTION t431_refuse() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN \
               IF NEW.action = 'email_suppressed' THEN RAISE EXCEPTION 't431'; END IF; \
               RETURN NEW; END $$",
            "CREATE TRIGGER t431_refuse BEFORE INSERT ON audit_logs \
             FOR EACH ROW EXECUTE FUNCTION t431_refuse()",
        ] {
            sqlx::query(statement).execute(pool).await.unwrap();
        }
        let failed = request
            .post("/webhooks/email/mailgun")
            .json(&callback)
            .await;
        for statement in [
            "DROP TRIGGER t431_refuse ON audit_logs",
            "DROP FUNCTION t431_refuse()",
        ] {
            sqlx::query(statement).execute(pool).await.unwrap();
        }
        failed.assert_status(StatusCode::INTERNAL_SERVER_ERROR);

        let retried = request
            .post("/webhooks/email/mailgun")
            .json(&callback)
            .await;
        retried.assert_status_ok();
        assert_eq!(retried.json::<Value>()["recorded"], 1);
        let state: Value = request
            .get(&format!("/api/contacts/{ada}/email-suppression"))
            .await
            .json();
        assert_eq!(state["suppressed"], true, "{state}");
        let contact: Value = request.get(&format!("/api/contacts/{ada}")).await.json();
        assert_eq!(contact["contact"]["marketing_consent"], "withdrawn");

        request
            .post("/webhooks/email/mailgun")
            .json(&callback)
            .await
            .assert_status_unauthorized();
    })
    .await;
}

/// CRM-T431: Mailgun's last retry comes seven and a half hours after the first attempt. A complaint
/// that late, after an outage of ours, still suppresses the contact, once.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_mailgun_complaint_as_old_as_its_last_retry_is_applied_once() {
    settings::update(|s| s.mailgun_signing_key = Some(MAILGUN_KEY.to_string()));
    let _key = RestoreMailgunKey;
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        give_address!(&request, ada, "ada@example.test");
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .assert_status_ok();
        let message_id = recorder.sent()[0].message_id.clone();

        let late = mailgun_complaint("t431-late", 27_000, &message_id);
        let answer = request.post("/webhooks/email/mailgun").json(&late).await;
        answer.assert_status_ok();
        assert_eq!(answer.json::<Value>()["recorded"], 1);
        let state: Value = request
            .get(&format!("/api/contacts/{ada}/email-suppression"))
            .await
            .json();
        assert_eq!(state["suppressed"], true, "{state}");

        for refused in [late, mailgun_complaint("t431-old", 86_400, &message_id)] {
            request
                .post("/webhooks/email/mailgun")
                .json(&refused)
                .await
                .assert_status_unauthorized();
        }
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_suppression_can_be_read_and_lifted_and_the_contact_is_mailed_again() {
    settings::update(|s| s.webhook_secret = Some(WEBHOOK_SECRET.to_string()));
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        give_address!(&request, ada, "ada@example.test");
        let first = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{first}/run"))
            .await
            .assert_status_ok();
        let id = recorder.sent()[0].message_id.clone();
        provider_event!(&request, &id, "bounce_hard").assert_status_ok();

        let path = format!("/api/contacts/{ada}/email-suppression");
        let state: Value = request.get(&path).await.json();
        assert_eq!(state["suppressed"], true, "{state}");
        assert_eq!(state["reason"], "bounce_hard");

        request.delete(&path).await.assert_status_ok();
        let after: Value = request.get(&path).await.json();
        assert_eq!(after["suppressed"], false);
        request.delete(&path).await.assert_status_not_found();

        recorder.clear();
        let second = scheduled_campaign!(&request, Some("Again"));
        request
            .post(&format!("/api/campaigns/{second}/run"))
            .await
            .assert_status_ok();
        assert_eq!(
            recorder.sent().len(),
            1,
            "a lifted suppression still blocked"
        );

        let trail: Value = request.get(&format!("/api/audits/{ada}")).await.json();
        assert!(
            trail.to_string().contains("email_suppression_cleared"),
            "{trail}"
        );
    })
    .await;
    settings::update(|s| s.webhook_secret = None);
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn one_run_call_walks_a_long_audience_in_batches_and_a_stall_answers_202() {
    settings::update(|s| s.mail_batch = 1);
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        for (i, name) in ["Ada", "Grace", "Alan"].iter().enumerate() {
            let pid = seed_contact!(&request, *name).await;
            give_address!(&request, pid, &format!("c{i}@example.test"));
        }
        // Batches of one, yet a single call finishes the whole audience.
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        // CRM-T399: count the statements that insert delivery rows, not the rows.
        let pool = contact_relationship_management::db::pool(&ctx);
        for sql in [
            "CREATE TABLE crm_t399_inserts (n integer NOT NULL)",
            "CREATE FUNCTION crm_t399_count() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN INSERT INTO crm_t399_inserts VALUES (1); RETURN NULL; END $$",
            "CREATE TRIGGER crm_t399_count AFTER INSERT ON email_deliveries \
             FOR EACH STATEMENT EXECUTE FUNCTION crm_t399_count()",
        ] {
            sqlx::query(sql).execute(pool).await.unwrap();
        }
        let run = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await;
        let statements: i64 = sqlx::query_scalar("SELECT count(*) FROM crm_t399_inserts")
            .fetch_one(pool)
            .await
            .unwrap();
        for sql in [
            "DROP TRIGGER crm_t399_count ON email_deliveries",
            "DROP FUNCTION crm_t399_count()",
            "DROP TABLE crm_t399_inserts",
        ] {
            sqlx::query(sql).execute(pool).await.unwrap();
        }
        run.assert_status_ok();
        let row: Value = run.json();
        assert_eq!(row["status"], "completed", "{row}");
        assert_eq!(recorder.sent().len(), 3);
        // One set-based insert for the run: the audience is fixed at its start (CRM-T399).
        assert_eq!(statements, 1, "insert statements across a three-batch run");

        // When every remaining send fails the job stops instead of spinning:
        // the call answers 202 and the campaign stays running for a later run.
        recorder.clear();
        recorder.fail_for("c0@example.test");
        recorder.fail_for("c1@example.test");
        recorder.fail_for("c2@example.test");
        let stalled = scheduled_campaign!(&request, Some("Again"));
        let run = request.post(&format!("/api/campaigns/{stalled}/run")).await;
        assert_eq!(run.status_code().as_u16(), 202);
        let row: Value = run.json();
        assert_eq!(row["status"], "running", "{row}");
        assert!(recorder.sent().is_empty());
    })
    .await;
    settings::update(|s| s.mail_batch = 200);
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn nurture_steps_are_really_mailed_once_and_a_failure_is_held_for_the_next_sweep() {
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let grace = seed_contact!(&request, "Grace Hopper").await;
        give_address!(&request, ada, "ada@example.test");
        give_address!(&request, grace, "grace@example.test");

        // With real mail on, a step with no body is refused at creation.
        request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Bad", "steps": [{ "delay_hours": 0, "template_ref": "t" }] }))
            .await
            .assert_status_unprocessable_entity();

        let sequence: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Welcome", "steps": [
                { "delay_hours": 0, "template_ref": "welcome-1",
                  "subject": "Welcome", "body": "Glad you are here." },
                { "delay_hours": 0, "template_ref": "welcome-2", "body": "Second note." },
            ] }))
            .await
            .json();
        let sequence_pid = sequence["pid"].as_str().unwrap().to_string();
        for contact in [&ada, &grace] {
            request
                .post(&format!(
                    "/api/nurture-sequences/{sequence_pid}/enrollments"
                ))
                .json(&json!({ "contact_pid": contact }))
                .await
                .assert_status_ok();
        }

        // Grace's mailbox is down: Ada is mailed, Grace is held, not skipped.
        recorder.fail_for("grace@example.test");
        let first: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(first["sent"], 1, "{first}");
        assert_eq!(first["held"], 1, "{first}");
        let sent = recorder.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].to, "ada@example.test");
        assert_eq!(sent[0].subject, "Welcome");
        assert!(sent[0].text.starts_with("Glad you are here."));
        assert!(sent[0].unsubscribe_url.is_some());

        // Healed: the next sweep sends Grace step 1 and Ada step 2, each once.
        recorder.heal("grace@example.test");
        let second: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(second["sent"], 2, "{second}");
        let mut got: Vec<(String, String)> = recorder
            .sent()
            .iter()
            .map(|m| (m.to.clone(), m.subject.clone()))
            .collect();
        got.sort();
        assert_eq!(
            got,
            [
                ("ada@example.test".to_string(), "Welcome".to_string()),
                ("ada@example.test".to_string(), "welcome-2".to_string()),
                ("grace@example.test".to_string(), "Welcome".to_string()),
            ]
        );

        // Nothing is mailed twice by a further sweep that has nothing new due
        // beyond Grace's second step.
        let third: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(third["sent"], 1, "{third}");
        assert_eq!(recorder.sent().len(), 4);
        let fourth: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(fourth["sent"], 0, "{fourth}");

        // Subject access lists the nurture messages with the campaign ones.
        let export: Value = request
            .get(&format!("/api/contacts/{ada}/subject-access"))
            .await
            .json();
        assert_eq!(
            export["email_deliveries"].as_array().unwrap().len(),
            2,
            "{export}"
        );
    })
    .await;
}

/// A `--worker` process never builds routes, so `after_routes` does not run there. The
/// worker hook must set up the real sender and the unsubscribe links itself; without
/// that a worker-only container sent campaigns with the simulated sender and marked
/// them delivered (found by `scripts/image-smoke.sh`, CRM-T72).
#[tokio::test]
#[serial]
#[ignore = "boots the app: needs PostgreSQL (see tests/main.rs)"]
async fn a_worker_only_process_sets_up_the_real_sender() {
    use axa::queue::{Queue, QueueOptions};

    let _restore = RestoreSender;
    mail::set(Sender::Simulated);
    unsubscribe::install(None);
    let settings = [
        ("CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE", "smtp"),
        (
            "CONTACT_RELATIONSHIP_MANAGEMENT_SMTP_HOST",
            "mail.example.test",
        ),
        (
            "CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_FROM",
            "CRM <crm@example.test>",
        ),
        ("CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET", SECRET),
        (
            "CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_URL",
            "https://crm.example.org",
        ),
    ];
    // SAFETY: `#[serial]` keeps every other test in this binary from reading the environment.
    for (k, v) in settings {
        unsafe { std::env::set_var(k, v) };
    }
    let outcome = async {
        let ctx = boot_test::<App>().await.unwrap().app_context;
        // Booting ran `after_routes`, which is what a server does and a worker does not:
        // put the process back to how a worker-only one starts.
        mail::set(Sender::Simulated);
        unsubscribe::install(None);
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let mut queue = Queue::connect(&uri, QueueOptions::default()).await.unwrap();
        // The worker hook, not `after_routes`.
        App::connect_workers(&ctx, &mut queue).unwrap();
        (
            mail::current().is_simulated(),
            unsubscribe::current().is_some(),
        )
    }
    .await;
    for (k, _) in settings {
        unsafe { std::env::remove_var(k) };
    }
    let (simulated, has_unsubscriber) = outcome;
    assert!(!simulated, "the worker kept the simulated sender");
    assert!(has_unsubscriber, "the worker has no unsubscribe links");
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn opens_and_clicks_a_provider_reports_become_attribution_touches_while_the_contact_consents()
{
    settings::update(|s| s.webhook_secret = Some(WEBHOOK_SECRET.to_string()));
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let grace = seed_contact!(&request, "Grace Hopper").await;
        give_address!(&request, ada, "ada@example.test");
        give_address!(&request, grace, "grace@example.test");
        let id_of = |to: &str| {
            recorder
                .sent()
                .into_iter()
                .find(|m| m.to == to)
                .unwrap()
                .message_id
        };
        // Two campaigns each mail both people.
        let first = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{first}/run"))
            .await
            .assert_status_ok();
        let (ada_first, grace_first) = (id_of("ada@example.test"), id_of("grace@example.test"));
        recorder.clear();
        let second = scheduled_campaign!(&request, Some("Again"));
        request
            .post(&format!("/api/campaigns/{second}/run"))
            .await
            .assert_status_ok();
        let ada_second = id_of("ada@example.test");

        // Ada opened the first and clicked the second; a repeat is the same open.
        let opened: Value = provider_event!(&request, &ada_first, "opened").json();
        assert_eq!(opened["result"], "recorded");
        let again: Value = provider_event!(&request, &ada_first, "opened").json();
        assert_eq!(again["result"], "duplicate");
        let clicked: Value = provider_event!(&request, &ada_second, "clicked").json();
        assert_eq!(clicked["result"], "recorded");
        // Grace withdraws, and then her open is not recorded.
        request
            .post(&format!("/api/contacts/{grace}/consent"))
            .json(&json!({ "action": "withdrawn", "source": "unsubscribe link" }))
            .await
            .assert_status_ok();
        let ignored: Value = provider_event!(&request, &grace_first, "opened").json();
        assert_eq!(ignored["result"], "ignored");
        let campaigns_after: Value = request.get("/api/campaigns").await.json();
        let row = |pid: &str, member: &str| {
            campaigns_after
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["pid"] == pid)
                .unwrap()[member]
                .as_i64()
                .unwrap()
        };
        assert_eq!(
            row(&first, "opened"),
            1,
            "Ada's open counts once, Grace's not at all"
        );
        assert_eq!(row(&second, "clicked"), 1);

        // Ada buys.
        let (pipeline, stages) = seed_pipeline!(&request).await;
        let deal: Value = request
            .post("/api/deals")
            .json(
                &json!({ "name": "Bought", "pipeline_pid": pipeline, "amount_minor": 10_000,
                           "currency": "GBP", "primary_contact_pid": ada }),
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

        let credit = |answer: &Value, campaign: &str| -> i64 {
            answer["campaigns"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["campaign_pid"] == campaign)
                .map_or(0, |c| c["credit"][0]["amount_minor"].as_i64().unwrap_or(0))
        };
        let ask = |touches: &'static str| {
            let request = &request;
            async move {
                request
                    .get(&format!("/api/attribution?touches={touches}"))
                    .await
                    .json::<Value>()
            }
        };
        // By default only sends count, as before: the two campaigns share equally.
        let sent: Value = request.get("/api/attribution").await.json();
        assert_eq!(sent["touches"], json!(["sent"]), "{sent}");
        assert_eq!(
            (credit(&sent, &first), credit(&sent, &second)),
            (5_000, 5_000)
        );
        // Opens alone credit the first campaign; clicks alone, the second.
        let opens = ask("opened").await;
        assert_eq!(
            (credit(&opens, &first), credit(&opens, &second)),
            (10_000, 0),
            "{opens}"
        );
        let clicks = ask("clicked").await;
        assert_eq!(
            (credit(&clicks, &first), credit(&clicks, &second)),
            (0, 10_000),
            "{clicks}"
        );
        // Sends, opens and clicks together: the first campaign has a send and an open, the second
        // a send and a click, so they still share equally, and every pound is accounted for.
        let all = ask("sent,opened,clicked").await;
        assert_eq!(all["touches"], json!(["sent", "opened", "clicked"]));
        assert_eq!(
            credit(&all, &first) + credit(&all, &second),
            10_000,
            "{all}"
        );
        // A name that is not a kind is refused naming the member.
        let refused = request.get("/api/attribution?touches=seen").await;
        refused.assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(refused.json::<Value>()["errors"][0]["pointer"], "/touches");
    })
    .await;
    settings::update(|s| s.webhook_secret = None);
}

/// A nurture sequence's steps are checked when it is made (CRM-R8): steps between 1 and 32, a
/// template or a subject and body but not both, no negative delay, a one-line subject, a body of a
/// sane length, and a template that exists.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_nurture_sequence_with_a_bad_step_is_refused() {
    request::<App, _, _>(|request, _ctx| async move {
        let step = json!({ "delay_hours": 0, "template_ref": "t", "body": "Hello." });
        let with = |change: Value| {
            let mut s = step.clone();
            for (k, v) in change.as_object().unwrap() {
                s[k] = v.clone();
            }
            json!({ "name": "Bad", "steps": [s] })
        };
        for bad in [
            json!({ "name": "Bad", "steps": [] }),
            json!({ "name": "Bad", "steps": vec![step.clone(); 33] }),
            with(json!({ "template_pid": Uuid::new_v4(), "subject": "Both" })),
            with(json!({ "delay_hours": -1 })),
            with(json!({ "subject": "Two\nlines" })),
            with(json!({ "body": "x".repeat(20_001) })),
            with(json!({ "template_pid": Uuid::new_v4(), "body": null })),
        ] {
            let answer = request.post("/api/nurture-sequences").json(&bad).await;
            assert_eq!(answer.status_code(), 422, "{bad}: {}", answer.text());
        }
        request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Good", "steps": vec![step; 32] }))
            .await
            .assert_status_ok();
    })
    .await;
}

/// Each way a real nurture send can end (CRM-R8, CRM-T39): sent from a template; held for no
/// address or no body, to be tried again; ended for a suppressed mailbox, a mailbox the sender
/// refuses outright, or a template that is gone.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_nurture_send_is_sent_held_or_ended_by_what_it_meets() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        // A step with no body can only be made while mail is simulated.
        let bodyless: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Bodyless", "steps": [{ "delay_hours": 0, "template_ref": "t" }] }))
            .await
            .json();
        let (recorder, _restore) = recording();
        let template = |name: &'static str| {
            let request = &request;
            async move {
                let made: Value = request
                    .post("/api/email-templates")
                    .json(&json!({ "name": name, "subject": "Hello {{given_name}}",
                                   "body": "Hi.\n\nStop: {{unsubscribe_url}}" }))
                    .await
                    .json();
                made["pid"].as_str().unwrap().to_string()
            }
        };
        let sequence = |name: &'static str, template: String| {
            let request = &request;
            async move {
                let made: Value = request
                    .post("/api/nurture-sequences")
                    .json(&json!({ "name": name, "steps": [
                        { "delay_hours": 0, "template_ref": "x", "template_pid": template }] }))
                    .await
                    .json();
                made["pid"].as_str().unwrap().to_string()
            }
        };
        let kept = sequence("Kept", template("Kept").await).await;
        let gone_template = template("Gone").await;
        let gone = sequence("Gone", gone_template.clone()).await;

        let mut contacts = Vec::new();
        for (name, address, sequence_pid) in [
            ("Sent Person", Some("sent@example.test"), kept.clone()),
            ("No Address", None, kept.clone()),
            ("Suppressed Person", Some("suppressed@example.test"), kept.clone()),
            ("Refused Person", Some("refused@example.test"), kept.clone()),
            ("Template Gone", Some("gone@example.test"), gone.clone()),
            ("No Body", Some("nobody@example.test"), bodyless["pid"].as_str().unwrap().to_string()),
        ] {
            let pid = seed_contact!(&request, name).await;
            if let Some(address) = address {
                give_address!(&request, pid, address);
            }
            request
                .post(&format!("/api/nurture-sequences/{sequence_pid}/enrollments"))
                .json(&json!({ "contact_pid": pid }))
                .await
                .assert_status_ok();
            contacts.push(pid);
        }
        recorder.refuse("refused@example.test");
        sqlx::query("INSERT INTO email_suppressions (contact_pid, reason) VALUES ($1::uuid, 'bounce_hard')")
            .bind(&contacts[2])
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM email_templates WHERE pid = $1::uuid")
            .bind(&gone_template)
            .execute(pool)
            .await
            .unwrap();

        let swept: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!((swept["sent"].as_u64(), swept["held"].as_u64()), (Some(1), Some(2)), "{swept}");
        let sent = recorder.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].to, "sent@example.test");
        assert!(sent[0].subject.starts_with("Hello"), "{}", sent[0].subject);

        let outcome = |pid: String| async move {
            sqlx::query_as::<_, (String, Option<String>, String)>(
                "SELECT d.state, d.error, e.status FROM email_deliveries d \
                 JOIN nurture_enrollments e ON e.contact_pid = d.contact_pid \
                 WHERE d.contact_pid = $1::uuid",
            )
            .bind(pid)
            .fetch_one(pool)
            .await
            .unwrap()
        };
        let (status, _, enrolment) = outcome(contacts[0].clone()).await;
        assert_eq!((status.as_str(), enrolment.as_str()), ("sent", "completed"));
        for (who, delivery, why, enrolment) in [
            (1, "no_address", "no address on file", "active"),
            (2, "suppressed", "mailbox suppressed", "exited"),
            (4, "failed", "permanent: the email template is gone", "exited"),
            (5, "failed", "permanent: step has no body", "active"),
        ] {
            let got = outcome(contacts[who].clone()).await;
            assert_eq!(
                (got.0.as_str(), got.1.as_deref(), got.2.as_str()),
                (delivery, Some(why), enrolment),
                "contact {who}"
            );
        }
        let (status, error, enrolment) = outcome(contacts[3].clone()).await;
        assert_eq!((status.as_str(), enrolment.as_str()), ("failed", "exited"), "{error:?}");
        assert!(error.unwrap_or_default().starts_with("permanent"));
    })
    .await;
}

/// The generic mail-event webhook's refusals (CRM-T39): no secret configured, a body that is not an
/// event, an event it does not know; an unknown provider; and engagement on a message that is not
/// ours (reported as unknown) or whose contact is gone (ignored, so nobody gone is profiled).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_mail_event_is_refused_when_it_cannot_be_trusted_or_read() {
    request::<App, _, _>(|request, ctx| async move {
        let signed = |body: String| {
            let request = &request;
            async move {
                let timestamp = jiff::Timestamp::now().as_second().to_string();
                let signature = webhook::sign(WEBHOOK_SECRET, &timestamp, body.as_bytes());
                request
                    .post("/webhooks/email")
                    .add_header("x-crm-timestamp", timestamp)
                    .add_header("x-crm-signature", signature)
                    .add_header("content-type", "application/json")
                    .bytes(body.into())
                    .await
            }
        };
        // No secret: the webhook is not there.
        settings::update(|s| s.webhook_secret = None);
        assert_eq!(signed("{}".into()).await.status_code(), 404);

        settings::update(|s| s.webhook_secret = Some(WEBHOOK_SECRET.to_string()));
        assert_eq!(signed("not json".into()).await.status_code(), 400);
        let unknown_kind = json!({ "message_id": "<m@x>", "event": "exploded" }).to_string();
        assert_eq!(signed(unknown_kind).await.status_code(), 400);
        request
            .post("/webhooks/email/carrier-pigeon")
            .json(&json!({}))
            .await
            .assert_status_not_found();

        // An open of a message we never sent is reported as unknown.
        let stranger =
            json!({ "message_id": "<never@crm.invalid>", "event": "opened" }).to_string();
        let answer: Value = signed(stranger).await.json();
        assert_eq!(answer["result"], "unknown_message");

        // An open of a message to a contact who is gone is ignored.
        let (recorder, _restore) = recording();
        let gone = seed_contact!(&request, "Gone Person").await;
        give_address!(&request, gone, "gone@example.test");
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .assert_status_ok();
        let message_id = recorder.sent()[0].message_id.clone();
        sqlx::query("UPDATE contacts SET deleted_at = now() WHERE pid = $1::uuid")
            .bind(&gone)
            .execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        let opened = json!({ "message_id": message_id, "event": "opened" }).to_string();
        let answer: Value = signed(opened).await.json();
        assert_eq!(answer["result"], "ignored");
    })
    .await;
    settings::update(|s| s.webhook_secret = None);
}

/// CRM-T363: a hard bounce stays in force when its contact is merged into another, and an unmerge
/// leaves both suppressed.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_merge_keeps_a_mailbox_suppression_and_an_unmerge_does_not_lift_it() {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let kept = seed_contact!(&request, "Ada Lovelace").await;
        let bounced = seed_contact!(&request, "A. Lovelace").await;
        give_address!(&request, kept, "ada@example.test");
        give_address!(&request, bounced, "ada@example.test");
        deliveries::suppress(
            contact_relationship_management::db::pool(&ctx),
            bounced.parse::<Uuid>().unwrap(),
            "bounce_hard",
        )
        .await
        .unwrap();

        request
            .post(&format!("/api/contacts/{bounced}/merge"))
            .json(&json!({ "into_pid": kept, "reason": "same person", "dry_run": false }))
            .await
            .assert_status_ok();
        let state: Value = request
            .get(&format!("/api/contacts/{kept}/email-suppression"))
            .await
            .json();
        assert_eq!(state["suppressed"], true, "{state}");
        assert_eq!(state["reason"], "bounce_hard");
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .assert_status_ok();
        assert_eq!(recorder.sent().len(), 0, "a suppressed mailbox was mailed");

        request
            .post(&format!("/api/contacts/{bounced}/unmerge"))
            .json(&json!({ "reason": "not the same", "dry_run": false }))
            .await
            .assert_status_ok();
        for pid in [&kept, &bounced] {
            let state: Value = request
                .get(&format!("/api/contacts/{pid}/email-suppression"))
                .await
                .json();
            assert_eq!(state["suppressed"], true, "{pid}: {state}");
        }

        // Both already suppressed: the merge keeps the survivor's own row and does not fail.
        request
            .post(&format!("/api/contacts/{bounced}/merge"))
            .json(&json!({ "into_pid": kept, "reason": "same person", "dry_run": false }))
            .await
            .assert_status_ok();
    })
    .await;
}

/// A person service that answers only when told to: `asked` fires when a lookup arrives, and the
/// answer waits for `answer`.
async fn paused_person_service() -> (
    String,
    std::sync::Arc<tokio::sync::Notify>,
    std::sync::Arc<tokio::sync::Notify>,
) {
    paused_person_response(StatusCode::OK).await
}

async fn paused_person_response(
    status: StatusCode,
) -> (
    String,
    std::sync::Arc<tokio::sync::Notify>,
    std::sync::Arc<tokio::sync::Notify>,
) {
    let asked = std::sync::Arc::new(tokio::sync::Notify::new());
    let answer = std::sync::Arc::new(tokio::sync::Notify::new());
    let (saw, go) = (asked.clone(), answer.clone());
    let app = axum::Router::new().fallback(move || {
        let (saw, go) = (saw.clone(), go.clone());
        async move {
            saw.notify_one();
            go.notified().await;
            (status, axum::Json(json!({ "email": "ada@example.test" })))
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, asked, answer)
}

/// POST `path` while the address lookup is paused, withdraw the contact's consent, then let the
/// lookup answer. Gives what `path` answered.
macro_rules! withdraw_during_lookup {
    ($request:expr, $path:expr, $contact:expr, $asked:expr, $answer:expr) => {{
        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Http;
        });
        let send = async { $request.post($path).await.json::<Value>() };
        let withdraw = async {
            $asked.notified().await;
            $request
                .post(&format!("/api/contacts/{}/consent", $contact))
                .json(&json!({ "action": "withdrawn", "source": "test" }))
                .await
                .assert_status_ok();
            $answer.notify_one();
        };
        let (answered, ()) = tokio::join!(send, withdraw);
        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Stub;
        });
        answered
    }};
}

/// CRM-T365: consent withdrawn while the person service is still answering. Nothing is handed to
/// the mail provider.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn consent_withdrawn_during_the_address_lookup_stops_a_nurture_send() {
    for status in [
        StatusCode::OK,
        StatusCode::NOT_FOUND,
        StatusCode::SERVICE_UNAVAILABLE,
    ] {
        check_nurture_withdrawal(status).await;
    }
}

async fn check_nurture_withdrawal(status: StatusCode) {
    let (url, asked, answer) = paused_person_response(status).await;
    let mut env = crate::scoped_env::ScopedEnv::default();
    env.set("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL", &url);

    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let sequence: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Welcome", "steps": [
                { "delay_hours": 0, "template_ref": "welcome-1", "body": "Hello" }] }))
            .await
            .json();
        let sequence_pid = sequence["pid"].as_str().unwrap().to_string();
        request
            .post(&format!(
                "/api/nurture-sequences/{sequence_pid}/enrollments"
            ))
            .json(&json!({ "contact_pid": ada }))
            .await
            .assert_status_ok();

        let swept = withdraw_during_lookup!(&request, "/api/nurture/advance", ada, asked, answer);

        assert_eq!(recorder.sent().len(), 0, "mailed after the withdrawal");
        let basis: Value = sqlx::query_scalar("SELECT basis FROM email_deliveries")
            .fetch_one(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        assert_eq!(basis["blocked"], "withdrawn", "{basis}");
        assert_eq!(swept["sent"], 0, "{swept}");
        let state: String = sqlx::query_scalar("SELECT state FROM email_deliveries")
            .fetch_one(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        assert_eq!(state, "failed", "the claim is settled, not left in flight");
    })
    .await;
}

/// The same for a campaign.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn consent_withdrawn_during_the_address_lookup_stops_a_campaign_send() {
    let (url, asked, answer) = paused_person_service().await;
    let mut env = crate::scoped_env::ScopedEnv::default();
    env.set("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL", &url);

    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let campaign = scheduled_campaign!(&request, Some("Hello"));

        let path = format!("/api/campaigns/{campaign}/run");
        withdraw_during_lookup!(&request, &path, ada, asked, answer);

        assert_eq!(recorder.sent().len(), 0, "mailed after the withdrawal");
        let basis: Value = sqlx::query_scalar("SELECT basis FROM email_deliveries")
            .fetch_one(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        assert_eq!(basis["blocked"], "withdrawn", "{basis}");
        let state: String = sqlx::query_scalar("SELECT state FROM email_deliveries")
            .fetch_one(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        assert_eq!(state, "suppressed");
    })
    .await;
}

/// CRM-T394: a campaign cancelled while a worker holds a claimed batch stays cancelled. The worker
/// reads the live status immediately before the hand-off, so nothing is sent, the claim goes back
/// to `pending`, and no completion is recorded.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_campaign_cancelled_before_the_hand_off_sends_nothing_and_stays_cancelled() {
    let (url, asked, answer) = paused_person_service().await;
    let mut env = crate::scoped_env::ScopedEnv::default();
    env.set("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL", &url);

    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let _ada = seed_contact!(&request, "Ada Lovelace").await;
        let campaign = scheduled_campaign!(&request, Some("Hello"));

        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Http;
        });
        let send = async {
            request
                .post(&format!("/api/campaigns/{campaign}/run"))
                .await
                .json::<Value>()
        };
        let cancel = async {
            // The worker has claimed the delivery and is waiting for the address.
            asked.notified().await;
            request
                .post(&format!("/api/campaigns/{campaign}/status"))
                .json(&json!({ "to": "cancelled" }))
                .await
                .assert_status_ok();
            answer.notify_one();
        };
        let (answered, ()) = tokio::join!(send, cancel);
        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Stub;
        });

        assert_eq!(recorder.sent().len(), 0, "mailed after the cancellation");
        assert_eq!(answered["status"], "cancelled", "{answered}");
        let pool = contact_relationship_management::db::pool(&ctx);
        let state: String = sqlx::query_scalar("SELECT state FROM email_deliveries")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(
            state, "pending",
            "the claim is given back, not left in flight"
        );
        let actions: Vec<String> = sqlx::query_scalar(
            "SELECT action FROM audit_logs WHERE entity = 'campaign' ORDER BY id",
        )
        .fetch_all(pool)
        .await
        .unwrap();
        assert!(
            !actions.iter().any(|action| action == "campaign_completed"),
            "{actions:?}"
        );
        let touches: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM activities WHERE kind = 'email'")
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(touches, 0);

        // A cancelled campaign cannot be run again.
        let again = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await;
        assert_eq!(again.status_code().as_u16(), 422);
        assert!(recorder.sent().is_empty());
    })
    .await;
}

/// CRM-T384: a job waiting for a person shows on the metrics of a process that has a queue, and
/// a process with none says its job gauges are not a reading.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_job_waiting_for_review_shows_on_the_metrics() {
    use contact_relationship_management::controllers::metrics::refresh_job_counts;
    use contact_relationship_management::metrics::Metrics;
    request::<App, _, _>(|request, ctx| async move {
        let has = |body: &str, line: &str| body.lines().any(|l| l == line);
        let queue = axa::queue::Queue::connect(
            &ctx.config.database.uri,
            axa::queue::QueueOptions::default(),
        )
        .await
        .unwrap();
        let pool = contact_relationship_management::db::pool(&ctx);
        sqlx::query("DELETE FROM axa_queue")
            .execute(pool)
            .await
            .unwrap();
        // As the queue leaves a campaign send whose worker was lost (here with arguments that name no
        // campaign).
        sqlx::query(
            "INSERT INTO axa_queue (id, name, args, status, error) \
             VALUES (gen_random_uuid(), 'CampaignSendWorker', '{}', 'needs_review', \
                     'abandoned by its worker')",
        )
        .execute(pool)
        .await
        .unwrap();

        refresh_job_counts(Some(&queue)).await;
        let body = Metrics::global().render();
        assert!(has(&body, "job_queue_counts_read 1"), "{body}");
        assert!(has(&body, "jobs_needs_review 1"), "{body}");
        assert!(has(&body, "jobs_failed 0"), "{body}");

        // An administrator can list it: the worker, why it waits and since when, not its arguments.
        let listed: Value = request.get("/api/operations/jobs/waiting").await.json();
        assert_eq!(listed["read"], true, "{listed}");
        assert_eq!(listed["truncated"], false);
        let jobs = listed["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), 1, "{listed}");
        assert_eq!(jobs[0]["name"], "CampaignSendWorker");
        assert_eq!(jobs[0]["reason"], "abandoned by its worker");
        assert!(jobs[0].get("args").is_none());
        assert!(jobs[0]["campaign_pid"].is_null(), "{listed}");
        assert!(jobs[0]["waiting_since"].as_str().unwrap().ends_with('Z'));

        // Past 200 the list stops at the 200 that have waited longest and says it was cut off.
        sqlx::query(
            "INSERT INTO axa_queue (id, name, args, status, error, updated_at) \
             SELECT gen_random_uuid(), 'CampaignSendWorker', '{}', 'needs_review', 'later', \
                    now() + make_interval(secs => n) FROM generate_series(1, 200) AS n",
        )
        .execute(pool)
        .await
        .unwrap();
        let listed: Value = request.get("/api/operations/jobs/waiting").await.json();
        assert_eq!(listed["truncated"], true, "201 wait");
        let jobs = listed["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), 200);
        assert_eq!(jobs[0]["reason"], "abandoned by its worker", "oldest first");
        sqlx::query("DELETE FROM axa_queue WHERE error = 'later' AND updated_at = (SELECT max(updated_at) FROM axa_queue)")
            .execute(pool)
            .await
            .unwrap();
        let listed: Value = request.get("/api/operations/jobs/waiting").await.json();
        assert_eq!(listed["truncated"], false, "exactly 200 wait");
        assert_eq!(listed["jobs"].as_array().unwrap().len(), 200);

        // A database whose queue table does not exist says the list was not read, rather than
        // that nothing waits.
        sqlx::query("ALTER TABLE axa_queue RENAME TO axa_queue_aside")
            .execute(pool)
            .await
            .unwrap();
        let listed = request.get("/api/operations/jobs/waiting").await;
        sqlx::query("ALTER TABLE axa_queue_aside RENAME TO axa_queue")
            .execute(pool)
            .await
            .unwrap();
        let listed: Value = listed.json();
        assert_eq!(listed["read"], false, "{listed}");
        assert_eq!(listed["jobs"].as_array().unwrap().len(), 0);

        // The test server has no queue: its scrape says the job gauges were not read.
        let scraped = request.get("/metrics.prom").await;
        scraped.assert_status_ok();
        let body = scraped.text();
        assert!(has(&body, "job_queue_counts_read 0"), "{body}");
        assert!(has(&body, "jobs_needs_review 0"), "{body}");

        sqlx::query("DELETE FROM axa_queue")
            .execute(pool)
            .await
            .unwrap();
    })
    .await;
}

/// CRM-T384: an administrator runs a waiting job again or gives it up. A released campaign job goes
/// on where it stopped; one whose campaign can no longer be run is refused rather than queued to
/// fail; a cleared one never runs; each act is audited with the change or not made.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_waiting_job_is_released_or_cleared_by_a_person() {
    use axa::worker::BackgroundWorker as _;
    use contact_relationship_management::controllers::marketing::{
        CampaignSendArgs, CampaignSendWorker,
    };
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let _queue = axa::queue::Queue::connect(
            &ctx.config.database.uri,
            axa::queue::QueueOptions::default(),
        )
        .await
        .unwrap();
        let pool = contact_relationship_management::db::pool(&ctx);
        sqlx::query("DELETE FROM axa_queue")
            .execute(pool)
            .await
            .unwrap();
        let ada = seed_contact!(&request, "Ada").await;
        give_address!(&request, ada, "ada@example.test");
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        let lost = || async {
            sqlx::query_scalar::<_, uuid::Uuid>(
                "INSERT INTO axa_queue (id, name, args, status, attempts, error) \
                 VALUES (gen_random_uuid(), 'CampaignSendWorker', $1, 'needs_review', 1, \
                         'abandoned by its worker') RETURNING id",
            )
            .bind(json!({ "campaign_pid": campaign, "actor": "person:who-asked" }))
            .fetch_one(pool)
            .await
            .unwrap()
        };
        let state = |id: uuid::Uuid| async move {
            sqlx::query_scalar::<_, String>("SELECT status FROM axa_queue WHERE id = $1")
                .bind(id)
                .fetch_one(pool)
                .await
                .unwrap()
        };
        let acts = |id: uuid::Uuid| async move {
            sqlx::query_scalar::<_, String>(
                "SELECT act FROM axa_job_acts WHERE job_id = $1 ORDER BY id",
            )
            .bind(id)
            .fetch_all(pool)
            .await
            .unwrap()
        };
        let act = |id: uuid::Uuid, what: &'static str| {
            request.post(&format!("/api/operations/jobs/{id}/{what}"))
        };

        // The list names the campaign, and not who asked for the send.
        let job = lost().await;
        let listed: Value = request.get("/api/operations/jobs/waiting").await.json();
        assert_eq!(listed["jobs"][0]["campaign_pid"], campaign, "{listed}");
        assert_eq!(listed["jobs"][0]["campaign_name"], "Autumn news");
        assert!(!listed.to_string().contains("who-asked"), "{listed}");

        // A release that cannot be audited is not made.
        for statement in [
            "CREATE FUNCTION t384_refuse() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN \
               IF NEW.entity = 'job' THEN RAISE EXCEPTION 't384'; END IF; RETURN NEW; END $$",
            "CREATE TRIGGER t384_refuse BEFORE INSERT ON audit_logs \
             FOR EACH ROW EXECUTE FUNCTION t384_refuse()",
        ] {
            sqlx::query(statement).execute(pool).await.unwrap();
        }
        let refused = [
            act(job, "release").await.status_code().as_u16(),
            act(job, "clear").await.status_code().as_u16(),
        ];
        for statement in [
            "DROP TRIGGER t384_refuse ON audit_logs",
            "DROP FUNCTION t384_refuse()",
        ] {
            sqlx::query(statement).execute(pool).await.unwrap();
        }
        assert_eq!(refused, [500, 500]);
        assert_eq!(state(job).await, "needs_review");
        assert!(acts(job).await.is_empty());

        // Released, it is queued once, and what it then runs sends the campaign.
        let released = act(job, "release").await;
        released.assert_status_ok();
        assert_eq!(released.json::<Value>()["status"], "queued");
        assert_eq!(state(job).await, "queued");
        assert_eq!(acts(job).await, ["released"]);
        assert_eq!(act(job, "release").await.status_code().as_u16(), 409);
        assert_eq!(act(job, "clear").await.status_code().as_u16(), 409);
        assert_eq!(state(job).await, "queued");
        let audits: Value = request.get(&format!("/api/audits/{job}")).await.json();
        let actions: Vec<&Value> = audits
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["action"] == "job_released")
            .collect();
        assert_eq!(actions.len(), 1, "{audits}");
        assert_eq!(actions[0]["snapshot"]["campaign"], campaign, "{audits}");
        let args: Value = sqlx::query_scalar("SELECT args FROM axa_queue WHERE id = $1")
            .bind(job)
            .fetch_one(pool)
            .await
            .unwrap();
        let args: CampaignSendArgs = serde_json::from_value(args).unwrap();
        CampaignSendWorker::build(&ctx).perform(args).await.unwrap();
        assert_eq!(recorder.sent().len(), 1);

        // The campaign is complete now, so another lost job of it is refused, and can be cleared.
        let late = lost().await;
        let refused = act(late, "release").await;
        assert_eq!(refused.status_code().as_u16(), 422, "{}", refused.text());
        assert_eq!(state(late).await, "needs_review");
        let cleared = act(late, "clear").await;
        cleared.assert_status_ok();
        assert_eq!(cleared.json::<Value>()["status"], "cancelled");
        assert_eq!(state(late).await, "cancelled");
        assert_eq!(acts(late).await, ["released", "cancelled"]);
        assert_eq!(act(late, "release").await.status_code().as_u16(), 409);
        let audits: Value = request.get(&format!("/api/audits/{late}")).await.json();
        assert!(audits.to_string().contains("job_cleared"), "{audits}");
        let listed: Value = request.get("/api/operations/jobs/waiting").await.json();
        assert_eq!(listed["jobs"].as_array().unwrap().len(), 0, "{listed}");

        // A send that failed waits too, without the error's own text; a failed sweep does not, as the
        // next one does its work (CRM-T437).
        for (name, safe) in [
            ("CampaignSendWorker", false),
            ("NotificationSweepWorker", true),
        ] {
            sqlx::query(
                "INSERT INTO axa_queue (id, name, args, status, attempts, error, safe_to_repeat) \
                 VALUES (gen_random_uuid(), $1, $2, 'failed', 1, 'key (ada@example.test)', $3)",
            )
            .bind(name)
            .bind(json!({ "campaign_pid": campaign, "actor": null }))
            .bind(safe)
            .execute(pool)
            .await
            .unwrap();
        }
        let listed: Value = request.get("/api/operations/jobs/waiting").await.json();
        let jobs = listed["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), 1, "{listed}");
        assert_eq!(jobs[0]["name"], "CampaignSendWorker");
        assert_eq!(jobs[0]["status"], "failed");
        assert!(!listed.to_string().contains("ada@example.test"), "{listed}");
        let sweep: uuid::Uuid = sqlx::query_scalar(
            "SELECT id FROM axa_queue WHERE status = 'failed' AND safe_to_repeat",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(act(sweep, "clear").await.status_code().as_u16(), 409);
        let failed: uuid::Uuid = jobs[0]["id"].as_str().unwrap().parse().unwrap();
        // Its campaign can be run once more, as when the cause of the failure is gone.
        sqlx::query("UPDATE campaigns SET status = 'running' WHERE pid = $1::uuid")
            .bind(&campaign)
            .execute(pool)
            .await
            .unwrap();
        act(failed, "release").await.assert_status_ok();
        assert_eq!(state(failed).await, "queued");
        assert_eq!(acts(failed).await, ["retried"]);

        // A job that is not there, and a database with no queue, are both `404`.
        let none = uuid::Uuid::from_u128(384);
        assert_eq!(act(none, "release").await.status_code().as_u16(), 404);
        sqlx::query("ALTER TABLE axa_queue RENAME TO axa_queue_aside")
            .execute(pool)
            .await
            .unwrap();
        let without = act(late, "clear").await;
        sqlx::query("ALTER TABLE axa_queue_aside RENAME TO axa_queue")
            .execute(pool)
            .await
            .unwrap();
        assert_eq!(without.status_code().as_u16(), 404);
        sqlx::query("DELETE FROM axa_queue")
            .execute(pool)
            .await
            .unwrap();
    })
    .await;
}

/// CRM-T396: a run goes on while deliveries not yet tried remain. With batches of one, contacts
/// with no address do not end the run before the contact who has one is reached, in whatever
/// order the three are claimed.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_run_reaches_a_deliverable_contact_past_ones_with_no_address() {
    settings::update(|s| s.mail_batch = 1);
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let _ada = seed_contact!(&request, "Ada").await;
        let grace = seed_contact!(&request, "Grace").await;
        give_address!(&request, grace, "grace@example.test");
        let _alan = seed_contact!(&request, "Alan").await;
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        let run = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await;
        run.assert_status_ok();
        let row: Value = run.json();
        assert_eq!(row["status"], "completed", "{row}");
        assert_eq!(recorder.sent().len(), 1);
        let progress: Value = request
            .get(&format!("/api/campaigns/{campaign}/deliveries"))
            .await
            .json();
        assert_eq!(progress["by_state"]["no_address"], 2, "{progress}");
        assert_eq!(progress["by_state"]["sent"], 1, "{progress}");
    })
    .await;
    settings::update(|s| s.mail_batch = 200);
}

/// One contact enrolled in a two-step sequence, with a claim on the first step left in flight
/// `age` ago as a stopped process would leave it. `note` is what the claim had recorded.
macro_rules! left_in_flight {
    ($request:expr, $ctx:expr, $age:expr, $note:expr) => {{
        let ada = seed_contact!($request, "Ada Lovelace").await;
        give_address!($request, ada, "ada@example.test");
        let sequence: Value = $request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Welcome", "steps": [
                { "delay_hours": 0, "template_ref": "welcome-1", "body": "One" },
                { "delay_hours": 0, "template_ref": "welcome-2", "body": "Two" } ] }))
            .await
            .json();
        let sequence_pid = sequence["pid"].as_str().unwrap().to_string();
        $request
            .post(&format!("/api/nurture-sequences/{sequence_pid}/enrollments"))
            .json(&json!({ "contact_pid": ada }))
            .await
            .assert_status_ok();
        sqlx::query(
            "INSERT INTO email_deliveries (pid, campaign_pid, contact_pid, state, attempts, \
             updated_at, error, handed_off) SELECT $1, s.pid, $2::uuid, 'sending', 1, \
             now() - $3::interval, $4, $5 FROM nurture_steps s WHERE s.position = 0",
        )
        .bind(Uuid::new_v4())
        .bind(&ada)
        .bind($age)
        .bind($note)
        .bind($note.is_none())
        .execute(contact_relationship_management::db::pool($ctx))
        .await
        .unwrap();
    }};
}

async fn first_delivery(pool: &sqlx::PgPool) -> (String, Option<String>) {
    sqlx::query_as("SELECT state, error FROM email_deliveries ORDER BY id LIMIT 1")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// CRM-T366: a claim abandoned before the message reached the provider is taken up again.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_nurture_claim_abandoned_before_the_hand_off_is_sent_once() {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        left_in_flight!(
            &request,
            &ctx,
            "11 minutes",
            Some(deliveries::NOT_YET_HANDED_OFF)
        );
        let swept: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(swept["sent"], 1, "{swept}");
        assert_eq!(recorder.sent().len(), 1);
        assert_eq!(recorder.sent()[0].subject, "welcome-1");
        let (state, _) = first_delivery(contact_relationship_management::db::pool(&ctx)).await;
        assert_eq!(state, "sent");
    })
    .await;
}

/// CRM-T366: a claim still inside its lease is left alone.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_nurture_claim_inside_its_lease_is_left_alone() {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        left_in_flight!(
            &request,
            &ctx,
            "1 minute",
            Some(deliveries::NOT_YET_HANDED_OFF)
        );
        let swept: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(swept["held"], 1, "{swept}");
        assert_eq!(recorder.sent().len(), 0);
    })
    .await;
}

/// CRM-T366: when it is not known whether the provider got the message, it is not sent again; the
/// sequence goes on to the next step.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_nurture_step_with_an_unknown_outcome_is_not_sent_again() {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        left_in_flight!(&request, &ctx, "11 minutes", None::<&str>);
        let first: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(first["sent"], 0, "{first}");
        assert_eq!(recorder.sent().len(), 0, "the step may already have gone");
        let (state, why) = first_delivery(contact_relationship_management::db::pool(&ctx)).await;
        assert_eq!(state, "failed");
        assert!(why.unwrap().starts_with("permanent: outcome unknown"));

        let second: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(second["sent"], 1, "{second}");
        let subjects: Vec<String> = recorder.sent().iter().map(|m| m.subject.clone()).collect();
        assert_eq!(subjects, ["welcome-2"]);
    })
    .await;
}

/// CRM-T366: an attempt that has lost its claim to a later one hands nothing over.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_superseded_nurture_attempt_sends_nothing() {
    let (url, asked, answer) = paused_person_service().await;
    let mut env = crate::scoped_env::ScopedEnv::default();
    env.set("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL", &url);

    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let sequence: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Welcome", "steps": [
                { "delay_hours": 0, "template_ref": "welcome-1", "body": "Hello" }] }))
            .await
            .json();
        let sequence_pid = sequence["pid"].as_str().unwrap().to_string();
        request
            .post(&format!(
                "/api/nurture-sequences/{sequence_pid}/enrollments"
            ))
            .json(&json!({ "contact_pid": ada }))
            .await
            .assert_status_ok();
        let pool = contact_relationship_management::db::pool(&ctx);

        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Http;
        });
        let send = async { request.post("/api/nurture/advance").await.json::<Value>() };
        let take_over = async {
            asked.notified().await;
            sqlx::query("UPDATE email_deliveries SET attempts = attempts + 1")
                .execute(pool)
                .await
                .unwrap();
            answer.notify_one();
        };
        let (swept, ()) = tokio::join!(send, take_over);
        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Stub;
        });

        assert_eq!(swept["sent"], 0, "{swept}");
        assert_eq!(recorder.sent().len(), 0);
        assert_eq!(
            first_delivery(pool).await.0,
            "sending",
            "left to the later attempt"
        );
    })
    .await;
}

/// CRM-T385: unsubscribe, double-opt-in confirm (including form submissions), and preference links
/// follow merged contacts to the live survivor while staying idempotent on erased contacts.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn unsubscribe_confirm_and_preferences_follow_merged_contacts() {
    request::<App, _, _>(|request, ctx| async move {
        let (_recorder, _restore) = recording();
        let pool = contact_relationship_management::db::pool(&ctx);
        let a = seed_contact!(&request, "A").await;
        let b = seed_contact!(&request, "B").await;
        let c = seed_contact!(&request, "C").await;
        for pid in [&a, &b, &c] {
            request
                .post(&format!("/api/contacts/{pid}/consent"))
                .json(&json!({ "action": "granted", "source": "preference page", "purpose": "newsletter" }))
                .await
                .assert_status_ok();
        }
        let seg: Value = request
            .post("/api/segments")
            .json(&json!({ "name": "All", "filter": {} }))
            .await
            .json();
        let camp: Value = request
            .post("/api/campaigns")
            .json(&json!({
                "name": "News", "currency": "GBP", "purpose": "newsletter",
                "segment_pid": seg["pid"], "subject": "News", "body": "Body"
            }))
            .await
            .json();
        let camp_pid = camp["pid"].as_str().unwrap().parse::<Uuid>().unwrap();
        let token = Unsubscriber::new(SECRET, "https://crm.example.org", true)
            .unwrap()
            .token(a.parse().unwrap(), camp_pid);

        request
            .post(&format!("/api/contacts/{a}/merge"))
            .json(&json!({ "into_pid": b, "reason": "dup", "dry_run": false }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/contacts/{b}/merge"))
            .json(&json!({ "into_pid": c, "reason": "dup", "dry_run": false }))
            .await
            .assert_status_ok();

        let unsub = request.post(&format!("/unsubscribe/{token}")).await;
        unsub.assert_status_ok();
        assert!(unsub.text().contains("unsubscribed"));
        // Repeat submission stays idempotent.
        request
            .post(&format!("/unsubscribe/{token}"))
            .await
            .assert_status_ok();

        let consents: Value = request
            .get(&format!("/api/contacts/{c}/consents"))
            .await
            .json();
        let purposes = consents["purposes"].as_array().unwrap();
        assert_eq!(
            purposes.iter().find(|p| p["purpose"] == "newsletter").unwrap()["state"],
            "withdrawn"
        );
        assert_eq!(
            purposes.iter().find(|p| p["purpose"] == "marketing").unwrap()["state"],
            "granted"
        );
        let events: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM consent_events \
             WHERE contact_pid = $1::uuid AND purpose = 'newsletter' AND action = 'withdrawn'",
        )
        .bind(&c)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(events, 1, "one withdrawal event across repeat posts");

        // Erased contact stays idempotent 200.
        let d = seed_contact!(&request, "Erased").await;
        let d_token = Unsubscriber::new(SECRET, "https://crm.example.org", true)
            .unwrap()
            .token(d.parse().unwrap(), camp_pid);
        request
            .post(&format!("/api/contacts/{d}/erase"))
            .await
            .assert_status_ok();
        request
            .post(&format!("/unsubscribe/{d_token}"))
            .await
            .assert_status_ok();

        // Confirm link and form submission on merged contact enrol survivor.
        let e = seed_contact!(&request, "E").await;
        let f = seed_contact!(&request, "F").await;
        for pid in [&e, &f] {
            sqlx::query(
                "INSERT INTO contact_consents (contact_pid, purpose, channel, state) \
                 VALUES ($1::uuid, 'events', 'email', 'pending') \
                 ON CONFLICT (contact_pid, purpose, channel) DO UPDATE SET state = 'pending'",
            )
            .bind(pid)
            .execute(pool)
            .await
            .unwrap();
        }
        let seq: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({
                "name": "EvSeq", "purpose": "events",
                "steps": [{ "delay_hours": 0, "template_ref": "ev-1", "body": "Hi" }]
            }))
            .await
            .json();
        let seq_pid = seq["pid"].as_str().unwrap().parse::<Uuid>().unwrap();
        sqlx::query(
            "INSERT INTO form_submissions (pid, form, contact_pid, lead_pid, purpose, sequence_pid) \
             VALUES (gen_random_uuid(), 'signup', $1::uuid, gen_random_uuid(), 'events', $2)",
        )
        .bind(&e)
        .bind(seq_pid)
        .execute(pool)
        .await
        .unwrap();
        let mut conn = pool.acquire().await.unwrap();
        let confirm_tok = contact_relationship_management::link_tokens::issue(
            &mut *conn,
            contact_relationship_management::link_tokens::CONFIRM,
            e.parse().unwrap(),
            2, // events
            contact_relationship_management::clock::now() + jiff::SignedDuration::from_hours(24),
        )
        .await
        .unwrap();
        let prefs_tok = contact_relationship_management::link_tokens::issue(
            &mut *conn,
            contact_relationship_management::link_tokens::PREFERENCES,
            e.parse().unwrap(),
            0,
            contact_relationship_management::clock::now() + jiff::SignedDuration::from_hours(24),
        )
        .await
        .unwrap();
        drop(conn);

        request
            .post(&format!("/api/contacts/{e}/merge"))
            .json(&json!({ "into_pid": f, "reason": "dup", "dry_run": false }))
            .await
            .assert_status_ok();

        request
            .get(&format!("/confirm/{confirm_tok}"))
            .await
            .assert_status_ok();
        request
            .post(&format!("/confirm/{confirm_tok}"))
            .await
            .assert_status_ok();
        let confirmed_at: Option<contact_relationship_management::models::DateTimeWithTimeZone> =
            sqlx::query_scalar(
                "SELECT confirmed_at FROM form_submissions WHERE contact_pid = $1::uuid",
            )
            .bind(&e)
            .fetch_one(pool)
            .await
            .unwrap();
        assert!(confirmed_at.is_some(), "merged submission marked confirmed");
        let enrolled: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM nurture_enrollments \
             WHERE contact_pid = $1::uuid AND sequence_pid = $2 AND deleted_at IS NULL",
        )
        .bind(&f)
        .bind(seq_pid)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(enrolled, 1, "survivor enrolled on form confirmation");

        request
            .get(&format!("/preferences/{prefs_tok}"))
            .await
            .assert_status_ok();
        request
            .post(&format!("/preferences/{prefs_tok}"))
            .form(&[("purpose", "events"), ("action", "withdrawn")])
            .await
            .assert_status_ok();
        let f_consents: Value = request
            .get(&format!("/api/contacts/{f}/consents"))
            .await
            .json();
        assert_eq!(
            f_consents["purposes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["purpose"] == "events")
                .unwrap()["state"],
            "withdrawn"
        );
    })
    .await;
}

/// CRM-T386: open/click webhooks on a nurture delivery use the sequence's consent purpose, not
/// `marketing`.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn nurture_open_and_click_webhooks_check_the_sequences_consent_purpose() {
    settings::update(|s| s.webhook_secret = Some(WEBHOOK_SECRET.to_string()));
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let pool = contact_relationship_management::db::pool(&ctx);
        let pid = seed_contact!(&request, "Ada").await;
        give_address!(&request, pid, "ada-nurture@example.test");
        request
            .post(&format!("/api/contacts/{pid}/consent"))
            .json(&json!({ "action": "granted", "source": "preference page", "purpose": "newsletter" }))
            .await
            .assert_status_ok();
        let seq: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({
                "name": "Newsletter Drip", "purpose": "newsletter",
                "steps": [{ "delay_hours": 0, "template_ref": "news-1", "body": "Hello" }]
            }))
            .await
            .json();
        let seq_pid = seq["pid"].as_str().unwrap();
        request
            .post(&format!("/api/nurture-sequences/{seq_pid}/enrollments"))
            .json(&json!({ "contact_pid": pid }))
            .await
            .assert_status_ok();
        request
            .post("/api/nurture/advance")
            .await
            .assert_status_ok();
        let msg_id = recorder.sent().pop().expect("sent").message_id;

        // 1. marketing=withdrawn, newsletter=granted -> recorded.
        request
            .post(&format!("/api/contacts/{pid}/consent"))
            .json(&json!({ "action": "withdrawn", "source": "preference page", "purpose": "marketing" }))
            .await
            .assert_status_ok();
        let r1: Value = provider_event!(&request, &msg_id, "opened").json();
        assert_eq!(r1["result"], "recorded", "{r1}");

        // 2. marketing=granted, newsletter=withdrawn -> ignored.
        request
            .post(&format!("/api/contacts/{pid}/consent"))
            .json(&json!({ "action": "granted", "source": "preference page", "purpose": "marketing" }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/contacts/{pid}/consent"))
            .json(&json!({ "action": "withdrawn", "source": "preference page", "purpose": "newsletter" }))
            .await
            .assert_status_ok();
        let r2: Value = provider_event!(&request, &msg_id, "clicked").json();
        assert_eq!(r2["result"], "ignored", "{r2}");

        // 3. marketing=withdrawn, newsletter=withdrawn -> ignored.
        request
            .post(&format!("/api/contacts/{pid}/consent"))
            .json(&json!({ "action": "withdrawn", "source": "preference page", "purpose": "marketing" }))
            .await
            .assert_status_ok();
        let r3: Value = provider_event!(&request, &msg_id, "clicked").json();
        assert_eq!(r3["result"], "ignored", "{r3}");

        // 4. marketing=granted, newsletter=granted -> recorded.
        request
            .post(&format!("/api/contacts/{pid}/consent"))
            .json(&json!({ "action": "granted", "source": "preference page", "purpose": "marketing" }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/contacts/{pid}/consent"))
            .json(&json!({ "action": "granted", "source": "preference page", "purpose": "newsletter" }))
            .await
            .assert_status_ok();
        let r4: Value = provider_event!(&request, &msg_id, "clicked").json();
        assert_eq!(r4["result"], "recorded", "{r4}");

        let mut events: Vec<String> = sqlx::query_scalar(
            "SELECT event FROM email_events WHERE message_id = $1 ORDER BY event",
        )
        .bind(&msg_id)
        .fetch_all(pool)
        .await
        .unwrap();
        events.sort();
        assert_eq!(events, vec!["clicked", "opened"]);
    })
    .await;
    settings::update(|s| s.webhook_secret = None);
}

/// CRM-T389: 500 held nurture enrolments (employee pause or missing address) cannot starve ID 501,
/// and a held row resumes once its hold clears.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn held_nurture_enrolments_do_not_starve_later_recipients() {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let pool = contact_relationship_management::db::pool(&ctx);
        let seq: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({
                "name": "Fairness", "steps": [{ "delay_hours": 0, "template_ref": "fair-1", "body": "Hi" }]
            }))
            .await
            .json();
        let seq_pid = seq["pid"].as_str().unwrap().parse::<Uuid>().unwrap();

        // Seed 501 contacts directly in SQL for speed, first 500 paused by employment.
        let mut contacts = Vec::with_capacity(501);
        for idx in 0..501 {
            let pid = Uuid::new_v4();
            let pref = format!("person:{}", Uuid::new_v4());
            contacts.push((idx, pid, pref));
        }
        for (idx, pid, pref) in &contacts {
            sqlx::query(
                "INSERT INTO contacts (pid, person_ref, display_name, status, preferred_channel, marketing_consent) \
                 VALUES ($1, $2, $3, 'active', 'email', 'granted')",
            )
            .bind(pid)
            .bind(pref)
            .bind(format!("Contact {idx}"))
            .execute(pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO nurture_enrollments (pid, sequence_pid, contact_pid, status, current_step, next_due_at) \
                 VALUES (gen_random_uuid(), $1, $2, 'active', 0, now() - interval '1 minute')",
            )
            .bind(seq_pid)
            .bind(pid)
            .execute(pool)
            .await
            .unwrap();
            if *idx < 500 {
                sqlx::query(
                    "INSERT INTO contact_employments (contact_pid, person_ref, organization_ref, since, source_event_id) \
                     VALUES ($1, $2, 'organization:00000000-0000-0000-0000-000000000001', '2026-01-01', $3)",
                )
                .bind(pid)
                .bind(pref)
                .bind(format!("ev-{idx}"))
                .execute(pool)
                .await
                .unwrap();
            }
        }
        contact_relationship_management::clients::prime_email(&contacts[500].2, "c500@example.test");
        let s1: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(s1["sent"], 0, "{s1}");
        assert_eq!(s1["held"], 500, "{s1}");
        let s2: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(s2["sent"], 1, "501st contact advances on second sweep: {s2}");
        assert_eq!(recorder.sent().last().unwrap().to, "c500@example.test");

        // End employment on contact 0 and give them an address; next sweeps wrap and send it.
        sqlx::query("DELETE FROM contact_employments WHERE contact_pid = $1")
            .bind(contacts[0].1)
            .execute(pool)
            .await
            .unwrap();
        contact_relationship_management::clients::prime_email(&contacts[0].2, "c0@example.test");
        let s3: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(s3["sent"], 1, "contact 0 resumes when hold clears: {s3}");
        assert_eq!(recorder.sent().last().unwrap().to, "c0@example.test");

        // Now test retryable no_address hold (remaining 499 active contacts have no primed address,
        // add one eligible 502nd contact and verify it isn't starved either).
        sqlx::query("DELETE FROM contact_employments")
            .execute(pool)
            .await
            .unwrap();
        let pid_502 = Uuid::new_v4();
        let pref_502 = format!("person:{}", Uuid::new_v4());
        sqlx::query(
            "INSERT INTO contacts (pid, person_ref, display_name, status, preferred_channel, marketing_consent) \
             VALUES ($1, $2, 'Contact 502', 'active', 'email', 'granted')",
        )
        .bind(pid_502)
        .bind(&pref_502)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO nurture_enrollments (pid, sequence_pid, contact_pid, status, current_step, next_due_at) \
             VALUES (gen_random_uuid(), $1, $2, 'active', 0, now() - interval '1 minute')",
        )
        .bind(seq_pid)
        .bind(pid_502)
        .execute(pool)
        .await
        .unwrap();
        contact_relationship_management::clients::prime_email(&pref_502, "c502@example.test");
        // Clear cursor to simulate starting at the top of 499 no-address rows + c502.
        sqlx::query("UPDATE nurture_sweep SET scan_after_id = 0 WHERE id = 1")
            .execute(pool)
            .await
            .unwrap();
        let _ = request.post("/api/nurture/advance").await;
        // Even if cursor landed on row 500/502, at most two sweeps reach 502 and then supply address
        // for contact 1 -> advances on wrap.
        let mut saw_502 = recorder.sent().iter().any(|m| m.to == "c502@example.test");
        if !saw_502 {
            let _ = request.post("/api/nurture/advance").await;
            saw_502 = recorder.sent().iter().any(|m| m.to == "c502@example.test");
        }
        assert!(saw_502, "502nd contact must advance past no-address rows");
        contact_relationship_management::clients::prime_email(&contacts[1].2, "c1@example.test");
        for _ in 0..2 {
            let _ = request.post("/api/nurture/advance").await;
            if recorder.sent().iter().any(|m| m.to == "c1@example.test") {
                break;
            }
        }
        assert!(
            recorder.sent().iter().any(|m| m.to == "c1@example.test"),
            "contact 1 must resume once address is supplied"
        );
    })
    .await;
}

/// CRM-T380: a delivery whose run was lost at or after the hand-off has an unknown outcome. A
/// campaign that must reach the person (`resend`) sends it again; one where a second copy does more
/// harm (`do_not_resend`, the default) records it as failed and sends nothing. A claim lost before
/// the hand-off was never sent, and goes in both.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_unknown_outcome_is_sent_again_only_when_the_campaign_resends() {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let pool = contact_relationship_management::db::pool(&ctx);
        let mut people = Vec::new();
        for name in ["Ada", "Grace", "Mary"] {
            let pid = seed_contact!(&request, name).await;
            give_address!(
                &request,
                pid,
                &format!("{}@example.test", name.to_lowercase())
            );
            people.push(Uuid::parse_str(&pid).unwrap());
        }
        let segment: Value = request
            .post("/api/segments")
            .json(&json!({ "name": "Everyone", "filter": {} }))
            .await
            .json();

        // The rule is checked, and a campaign that names none does not resend.
        let refused = request
            .post("/api/campaigns")
            .json(&json!({ "name": "Odd", "currency": "GBP", "unknown_outcome": "sometimes" }))
            .await;
        refused.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
        let plain: Value = request
            .post("/api/campaigns")
            .json(&json!({ "name": "Plain", "currency": "GBP" }))
            .await
            .json();
        let listed: Value = request.get("/api/campaigns").await.json();
        let plain_row = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["pid"] == plain["pid"])
            .unwrap();
        assert_eq!(plain_row["unknown_outcome"], "do_not_resend", "{plain_row}");

        for (rule, expect_sent) in [("do_not_resend", 1_usize), ("resend", 3_usize)] {
            let made: Value = request
                .post("/api/campaigns")
                .json(&json!({
                    "name": format!("Reminder {rule}"),
                    "currency": "GBP",
                    "segment_pid": segment["pid"],
                    "subject": "Your appointment",
                    "body": "Please confirm.",
                    "unknown_outcome": rule,
                }))
                .await
                .json();
            let pid = made["pid"].as_str().unwrap().to_string();
            let campaign = Uuid::parse_str(&pid).unwrap();
            request
                .post(&format!("/api/campaigns/{pid}/status"))
                .json(&json!({ "to": "scheduled" }))
                .await
                .assert_status_ok();

            // A run claims all three, hands Ada's and Grace's messages to the provider, and is
            // lost before it settles any; Mary's claim is lost before its hand-off.
            deliveries::ensure_rows(&mut pool.acquire().await.unwrap(), campaign, &people)
                .await
                .unwrap();
            let claims = claim_due(pool, campaign, 10).await;
            assert_eq!(claims.len(), 3);
            for claim in claims.iter().filter(|c| c.contact_pid != people[2]) {
                let id = format!("<{}@example.test>", claim.contact_pid);
                assert!(deliveries::hold(pool, claim, &id).await.unwrap());
            }
            sqlx::query(
                "UPDATE email_deliveries SET updated_at = now() - interval '11 minutes' \
                 WHERE campaign_pid = $1",
            )
            .bind(campaign)
            .execute(pool)
            .await
            .unwrap();
            let remaining = deliveries::retriable(pool, campaign).await.unwrap();
            assert_eq!(remaining, if rule == "resend" { 3 } else { 1 }, "{rule}");
            if rule == "do_not_resend" {
                // A claim takes up only the delivery lost before its hand-off; give it back.
                let again = claim_due(pool, campaign, 10).await;
                assert_eq!(again.len(), 1, "{again:?}");
                assert_eq!(again[0].contact_pid, people[2]);
                deliveries::release(pool, &again[0]).await.unwrap();
            }

            let before = recorder.sent().len();
            let run = request.post(&format!("/api/campaigns/{pid}/run")).await;
            assert!(run.status_code().is_success(), "{rule}: {}", run.text());
            let sent: Vec<String> = recorder.sent()[before..]
                .iter()
                .map(|m| m.to.clone())
                .collect();
            assert_eq!(sent.len(), expect_sent, "{rule}: {sent:?}");
            assert!(
                sent.contains(&"mary@example.test".to_string()),
                "{rule}: {sent:?}"
            );

            let states: Vec<(String, Option<String>)> = sqlx::query_as(
                "SELECT state, error FROM email_deliveries WHERE campaign_pid = $1 \
                 AND contact_pid <> $2 ORDER BY id",
            )
            .bind(campaign)
            .bind(people[2])
            .fetch_all(pool)
            .await
            .unwrap();
            let audits: Value = request.get(&format!("/api/audits/{pid}")).await.json();
            let run_row = audits
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["action"] == "campaign_run")
                .unwrap()
                .clone();
            let status: String = sqlx::query_scalar("SELECT status FROM campaigns WHERE pid = $1")
                .bind(campaign)
                .fetch_one(pool)
                .await
                .unwrap();
            assert_eq!(status, "completed", "{rule}");
            if rule == "resend" {
                assert!(states.iter().all(|(s, _)| s == "sent"), "{states:?}");
                assert_eq!(run_row["snapshot"]["unknown_not_resent"], 0, "{run_row}");
            } else {
                for (state, error) in &states {
                    assert_eq!(state, "failed");
                    assert_eq!(error.as_deref(), Some(deliveries::UNKNOWN_NOT_RESENT));
                }
                assert_eq!(run_row["snapshot"]["unknown_not_resent"], 2, "{run_row}");
                // A further run finds nothing to send: the outcome stays unknown, not retried.
                assert_eq!(deliveries::retriable(pool, campaign).await.unwrap(), 0);
                assert!(claim_due(pool, campaign, 10).await.is_empty());
            }
        }
    })
    .await;
}

/// CRM-T413: an existing campaign's unknown-outcome rule can be changed while it can still send,
/// audited with the rule before and after, and not once it has stopped.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_campaigns_unknown_outcome_rule_changes_until_it_stops_sending() {
    request::<App, _, _>(|request, _ctx| async move {
        let made: Value = request
            .post("/api/campaigns")
            .json(&json!({ "name": "Recall", "currency": "GBP" }))
            .await
            .json();
        let pid = made["pid"].as_str().unwrap().to_string();
        let path = format!("/api/campaigns/{pid}/unknown-outcome");
        let changed = request
            .put(&path)
            .json(&json!({ "unknown_outcome": "resend" }))
            .await;
        changed.assert_status_ok();
        let changed: Value = changed.json();
        assert_eq!(changed["unknown_outcome"], "resend", "{changed}");
        let listed: Value = request.get("/api/campaigns").await.json();
        let row = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["pid"] == pid.as_str())
            .unwrap();
        assert_eq!(row["unknown_outcome"], "resend");
        let audits: Value = request.get(&format!("/api/audits/{pid}")).await.json();
        let change = audits
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["action"] == "campaign_unknown_outcome_changed")
            .unwrap_or_else(|| panic!("no change row: {audits}"));
        assert_eq!(change["snapshot"]["from"], "do_not_resend", "{change}");
        assert_eq!(change["snapshot"]["to"], "resend", "{change}");

        request
            .put(&path)
            .json(&json!({ "unknown_outcome": "sometimes" }))
            .await
            .assert_status(StatusCode::UNPROCESSABLE_ENTITY);
        request
            .put(&path)
            .json(&json!({}))
            .await
            .assert_status(StatusCode::UNPROCESSABLE_ENTITY);
        request
            .put(&format!(
                "/api/campaigns/{}/unknown-outcome",
                Uuid::new_v4()
            ))
            .json(&json!({ "unknown_outcome": "resend" }))
            .await
            .assert_status(StatusCode::NOT_FOUND);

        // A scheduled campaign may still change; a cancelled one sends nothing more.
        request
            .post(&format!("/api/campaigns/{pid}/status"))
            .json(&json!({ "to": "scheduled" }))
            .await
            .assert_status_ok();
        request
            .put(&path)
            .json(&json!({ "unknown_outcome": "do_not_resend" }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/campaigns/{pid}/status"))
            .json(&json!({ "to": "cancelled" }))
            .await
            .assert_status_ok();
        let refused = request
            .put(&path)
            .json(&json!({ "unknown_outcome": "resend" }))
            .await;
        refused.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
        let listed: Value = request.get("/api/campaigns").await.json();
        let row = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["pid"] == pid.as_str())
            .unwrap();
        assert_eq!(
            row["unknown_outcome"], "do_not_resend",
            "unchanged once cancelled"
        );
    })
    .await;
}

/// CRM-T414: a campaign send gives its database connection back before it calls the provider, so
/// a provider that takes its time holds no connection. The test app's pool has one connection: a
/// query made while the provider holds the message waits for nothing.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_campaign_send_holds_no_connection_while_the_provider_has_the_message() {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let pool = contact_relationship_management::db::pool(&ctx);
        let ada = seed_contact!(&request, "Ada").await;
        give_address!(&request, ada, "ada@example.test");
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        let stall = recorder.stall_at("ada@example.test");
        let path = format!("/api/campaigns/{campaign}/run");
        let probe = async {
            stall.entered().await;
            let answer = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(pool),
            )
            .await;
            stall.release();
            answer
        };
        let (run, probe) = tokio::join!(request.post(&path), probe);
        assert!(run.status_code().is_success(), "{}", run.text());
        assert!(
            matches!(probe, Ok(Ok(1))),
            "the send held the only connection while the provider had the message: {probe:?}"
        );
        assert_eq!(recorder.sent().len(), 1);
    })
    .await;
}

/// CRM-T395, with two real runs at once: two requests run the same campaign together, with the
/// recording sender. Each recipient gets one message and one touch, whichever run sent it.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn two_runs_at_once_send_each_message_once() {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let pool = contact_relationship_management::db::pool(&ctx);
        let mut addresses = Vec::new();
        let mut people = Vec::new();
        for name in ["Ada", "Grace", "Mary", "Radia", "Joan", "Hedy"] {
            let pid = seed_contact!(&request, name).await;
            let address = format!("{}@example.test", name.to_lowercase());
            give_address!(&request, pid, &address);
            addresses.push(address);
            people.push(pid);
        }
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        let path = format!("/api/campaigns/{campaign}/run");
        let (a, b) = tokio::join!(request.post(&path), request.post(&path));
        assert!(a.status_code().is_success(), "{}", a.text());
        assert!(b.status_code().is_success(), "{}", b.text());
        let mut sent: Vec<String> = recorder.sent().iter().map(|m| m.to.clone()).collect();
        sent.sort();
        addresses.sort();
        assert_eq!(sent, addresses, "each recipient once, none twice");
        for pid in &people {
            let touches: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM activities WHERE subject_pid = $1::uuid \
                 AND summary LIKE '%Autumn news%'",
            )
            .bind(pid)
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(touches, 1, "one touch for {pid}");
        }
        let sent_rows: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM email_deliveries WHERE campaign_pid = $1::uuid AND state = 'sent'",
        )
        .bind(&campaign)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(sent_rows, 6);
        let counters: (String, i32) =
            sqlx::query_as("SELECT status,recipients FROM campaigns WHERE pid=$1::uuid")
                .bind(&campaign)
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(counters, ("completed".to_owned(), 6));
        let audit: Value = request.get(&format!("/api/audits/{campaign}")).await.json();
        let completed: Vec<_> = audit
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["action"] == "campaign_completed")
            .collect();
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0]["snapshot"]["recipients"], 6);
    })
    .await;
}

/// CRM-T412: a run handed to the job queue answers for itself in the audit trail. The request
/// records `campaign_run_requested` with the actor and the queued job, so under
/// `CONTACT_RELATIONSHIP_MANAGEMENT_WRITE_AUDIT=strict` it is not refused as a change without an
/// audit row, and a send whose job is later lost still shows who asked for it.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_run_queued_for_a_worker_is_audited_when_it_is_asked_for() {
    // SAFETY: `#[serial]` keeps every other test in this binary from reading the environment.
    unsafe { std::env::set_var("WORKER_MODE", "BackgroundQueue") };
    request::<App, _, _>(|request, ctx| async move {
        unsafe { std::env::remove_var("WORKER_MODE") };
        assert_eq!(ctx.config.workers, axa::worker::WorkerMode::BackgroundQueue);
        let (_recorder, _restore) = recording();
        // The test boot resets the schema after the queue made its table: connecting makes it again.
        let _queue = axa::queue::Queue::connect(
            &ctx.config.database.uri,
            axa::queue::QueueOptions::default(),
        )
        .await
        .unwrap();
        let pool = contact_relationship_management::db::pool(&ctx);
        sqlx::query("DELETE FROM axa_queue")
            .execute(pool)
            .await
            .unwrap();
        let ada = seed_contact!(&request, "Ada").await;
        give_address!(&request, ada, "ada@example.test");
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        let run = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await;
        run.assert_status(axum::http::StatusCode::ACCEPTED);
        let job: (uuid::Uuid,) = sqlx::query_as(
            "SELECT id FROM axa_queue WHERE name = 'CampaignSendWorker' AND status = 'queued'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        let audits: Value = request.get(&format!("/api/audits/{campaign}")).await.json();
        let requested: Vec<&Value> = audits
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["action"] == "campaign_run_requested")
            .collect();
        assert_eq!(requested.len(), 1, "{audits}");
        assert_eq!(
            requested[0]["snapshot"]["job"],
            job.0.to_string(),
            "{audits}"
        );

        // The job and the row are one write: when the row cannot be written, no job is queued.
        sqlx::query(
            "CREATE FUNCTION t412_refuse() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN \
               IF NEW.action = 'campaign_run_requested' THEN RAISE EXCEPTION 't412'; END IF; \
               RETURN NEW; END $$",
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "CREATE TRIGGER t412_refuse BEFORE INSERT ON audit_logs \
             FOR EACH ROW EXECUTE FUNCTION t412_refuse()",
        )
        .execute(pool)
        .await
        .unwrap();
        let again = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await;
        for statement in [
            "DROP TRIGGER t412_refuse ON audit_logs",
            "DROP FUNCTION t412_refuse()",
        ] {
            sqlx::query(statement).execute(pool).await.unwrap();
        }
        again.assert_status(axum::http::StatusCode::INTERNAL_SERVER_ERROR);
        let queued: i64 =
            sqlx::query_scalar("SELECT count(*) FROM axa_queue WHERE name = 'CampaignSendWorker'")
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(queued, 1, "a job was queued with no audit row");
        sqlx::query("DELETE FROM axa_queue")
            .execute(pool)
            .await
            .unwrap();
    })
    .await;
    unsafe { std::env::remove_var("WORKER_MODE") };
}

/// CRM-T395: a run claims a delivery at its turn, not a batch at once. While the provider has one
/// message, only that row is claimed, and a second run sends all the others; nobody is mailed twice.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_held_send_claims_one_delivery_and_leaves_the_rest_to_another_run() {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let pool = contact_relationship_management::db::pool(&ctx);
        let mut addresses = Vec::new();
        let mut people = Vec::new();
        for name in ["Ada", "Grace", "Mary"] {
            let pid = seed_contact!(&request, name).await;
            let address = format!("{}@example.test", name.to_lowercase());
            give_address!(&request, pid, &address);
            addresses.push(address);
            people.push(Uuid::parse_str(&pid).unwrap());
        }
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        let path = format!("/api/campaigns/{campaign}/run");
        // Ada's row is made first, so hers is the first message and the rest are still to come. All
        // three are made here: a run adds nobody to a campaign that has rows (CRM-T399).
        for listed in [&people[..1], &people[..]] {
            deliveries::ensure_rows(
                &mut pool.acquire().await.unwrap(),
                Uuid::parse_str(&campaign).unwrap(),
                listed,
            )
            .await
            .unwrap();
        }
        let stall = recorder.stall_at("ada@example.test");
        let meanwhile = async {
            stall.entered().await;
            let states: Vec<(String, i32)> = sqlx::query_as(
                "SELECT state, attempts FROM email_deliveries \
                 WHERE campaign_pid = $1::uuid ORDER BY state",
            )
            .bind(&campaign)
            .fetch_all(pool)
            .await
            .unwrap();
            let second = request.post(&path).await;
            let sent_meanwhile = recorder.sent().len();
            stall.release();
            (states, second, sent_meanwhile)
        };
        let (first, (states, second, sent_meanwhile)) =
            tokio::join!(request.post(&path), meanwhile);
        assert!(first.status_code().is_success(), "{}", first.text());
        assert!(second.status_code().is_success(), "{}", second.text());
        assert_eq!(
            states,
            [
                ("pending".to_string(), 0),
                ("pending".to_string(), 0),
                ("sending".to_string(), 1)
            ],
            "only the message in hand is claimed"
        );
        assert_eq!(sent_meanwhile, 2, "the second run sent the other two");
        let mut sent: Vec<String> = recorder.sent().iter().map(|m| m.to.clone()).collect();
        sent.sort();
        assert_eq!(sent, addresses, "each recipient once, none twice");
        let status: String =
            sqlx::query_scalar("SELECT status FROM campaigns WHERE pid = $1::uuid")
                .bind(&campaign)
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(status, "completed");
    })
    .await;
}

/// A send that outlives the abandonment time while its run is still alive, and a second run
/// meanwhile, under one unknown-outcome rule. The first run wakes to find its claim gone.
async fn an_expired_claim_with_both_runs_alive(
    rule: &'static str,
    messages: usize,
    touches: i64,
    state: &'static str,
) {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let pool = contact_relationship_management::db::pool(&ctx);
        let ada = seed_contact!(&request, "Ada").await;
        give_address!(&request, ada, "ada@example.test");
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        sqlx::query("UPDATE campaigns SET unknown_outcome = $2 WHERE pid = $1::uuid")
            .bind(&campaign)
            .bind(rule)
            .execute(pool)
            .await
            .unwrap();
        let path = format!("/api/campaigns/{campaign}/run");
        let stall = recorder.stall_at("ada@example.test");
        let meanwhile = async {
            stall.entered().await;
            sqlx::query(
                "UPDATE email_deliveries SET updated_at = now() - interval '11 minutes' \
                 WHERE campaign_pid = $1::uuid",
            )
            .bind(&campaign)
            .execute(pool)
            .await
            .unwrap();
            let second = request.post(&path).await;
            stall.release();
            second
        };
        let (first, second) = tokio::join!(request.post(&path), meanwhile);
        assert!(second.status_code().is_success(), "{}", second.text());
        // The first run's send returns after the second has settled the row and closed the campaign.
        assert!(first.status_code().is_success(), "{}", first.text());
        assert_eq!(recorder.sent().len(), messages, "{rule}");
        let touched: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM activities WHERE subject_pid = $1::uuid \
             AND summary LIKE '%Autumn news%'",
        )
        .bind(&ada)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(touched, touches, "{rule}");
        let row: String =
            sqlx::query_scalar("SELECT state FROM email_deliveries WHERE campaign_pid = $1::uuid")
                .bind(&campaign)
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(row, state, "the stale run's settlement was refused: {rule}");
    })
    .await;
}

/// CRM-T395, CRM-T380: a campaign that does not resend makes one provider call, and the outcome
/// the second run recorded (unknown) stands.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_expired_claim_is_not_sent_again_when_the_campaign_does_not_resend() {
    an_expired_claim_with_both_runs_alive("do_not_resend", 1, 0, "failed").await;
}

/// CRM-T395, CRM-T380: a campaign that resends mails the person again, by its own choice, and
/// still records one touch.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_expired_claim_is_sent_again_once_when_the_campaign_resends() {
    an_expired_claim_with_both_runs_alive("resend", 2, 1, "sent").await;
}

/// A stand-in for Brevo's API on this machine. It reads each message and answers `201`, except the
/// first `lost`, whose answer never comes: the connection closes, as when it is cut after the
/// provider took the message. Gives the sender to install and the bodies it was sent.
async fn provider_losing_answers(
    lost: usize,
) -> (Sender, std::sync::Arc<std::sync::Mutex<Vec<Value>>>) {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    contact_relationship_management::tls::install_provider();
    let taken = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v3/smtp/email", listener.local_addr().unwrap());
    let seen = taken.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut raw = Vec::new();
            let body = loop {
                let mut chunk = [0_u8; 4096];
                let read = stream.read(&mut chunk).await.unwrap();
                raw.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&raw).to_string();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let length: usize = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(str::to_string)
                    })
                    .unwrap()
                    .trim()
                    .parse()
                    .unwrap();
                if body.len() >= length {
                    break body.to_string();
                }
            };
            let count = {
                let mut all = seen.lock().unwrap();
                all.push(serde_json::from_str(&body).unwrap());
                all.len()
            };
            if count > lost {
                stream
                    .write_all(
                        b"HTTP/1.1 201 Created\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}",
                    )
                    .await
                    .unwrap();
            }
        }
    });
    let sender = mail::from_settings(
        &|name| match name.trim_start_matches("CONTACT_RELATIONSHIP_MANAGEMENT_") {
            "MAIL_MODE" => Some("brevo".to_string()),
            "MAIL_FROM" => Some("CRM <crm@example.test>".to_string()),
            "BREVO_API_KEY" => Some("key".to_string()),
            "MAIL_API_URL" => Some(url.clone()),
            _ => None,
        },
        false,
    )
    .unwrap();
    (sender, taken)
}

/// The `Message-ID` a body sent to the stand-in carries, as the events name it.
fn message_id_in(body: &Value) -> String {
    format!("<{}>", body["tags"][0].as_str().unwrap())
}

/// CRM-T426: the provider took the message and its answer was lost. That is an unknown outcome, not a
/// failure to try again: a campaign that does not resend leaves it, and one that resends sends it
/// again. A complaint about any copy, the first included, finds the contact.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_lost_provider_answer_is_an_unknown_outcome_and_its_complaint_still_counts() {
    settings::update(|s| s.webhook_secret = Some(WEBHOOK_SECRET.to_string()));
    for rule in ["do_not_resend", "resend"] {
        request::<App, _, _>(|request, ctx| async move {
            let (_recorder, _restore) = recording();
            let (sender, taken) = provider_losing_answers(1).await;
            mail::set(sender);
            let ada = seed_contact!(&request, "Ada Lovelace").await;
            give_address!(&request, ada, "ada@example.test");
            let campaign = scheduled_campaign!(&request, Some("Hello"));
            request
                .put(&format!("/api/campaigns/{campaign}/unknown-outcome"))
                .json(&json!({ "unknown_outcome": rule }))
                .await
                .assert_status_ok();
            let run = || request.post(&format!("/api/campaigns/{campaign}/run"));

            let first: Value = run().await.json();
            let (state, error) =
                first_delivery(contact_relationship_management::db::pool(&ctx)).await;
            assert_eq!(state, "failed", "{rule}");
            let error = error.unwrap();
            if rule == "do_not_resend" {
                assert!(error.starts_with("permanent: outcome unknown"), "{error}");
                assert_eq!(first["status"], "completed", "{first}");
            } else {
                assert!(error.starts_with("unknown:"), "{error}");
                // Wording is not a state transition (CRM-T475).
                sqlx::query(
                    "UPDATE email_deliveries SET error = 'permanent: misleading diagnostic'",
                )
                .execute(contact_relationship_management::db::pool(&ctx))
                .await
                .unwrap();
                assert_eq!(first["status"], "running", "{first}");
                let second: Value = run().await.json();
                assert_eq!(second["status"], "completed", "{second}");
            }
            let bodies = taken.lock().unwrap().clone();
            assert_eq!(bodies.len(), if rule == "resend" { 2 } else { 1 }, "{rule}");

            let report: Value =
                provider_event!(&request, &message_id_in(&bodies[0]), "complaint").json();
            assert_eq!(report["result"], "recorded", "{rule}: {report}");
            let after: Value = request.get(&format!("/api/contacts/{ada}")).await.json();
            assert_eq!(after["contact"]["marketing_consent"], "withdrawn", "{rule}");
        })
        .await;
    }
    settings::update(|s| s.webhook_secret = None);
}

/// CRM-T426: the same for a nurture step, which is never sent again: the enrolment goes on to its
/// next step, no touch is recorded, and a bounce of the message suppresses the mailbox.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_nurture_step_whose_answer_was_lost_is_not_sent_again_and_its_bounce_counts() {
    settings::update(|s| s.webhook_secret = Some(WEBHOOK_SECRET.to_string()));
    request::<App, _, _>(|request, ctx| async move {
        let (_recorder, _restore) = recording();
        let (sender, taken) = provider_losing_answers(1).await;
        mail::set(sender);
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        give_address!(&request, ada, "ada@example.test");
        let sequence: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Welcome", "steps": [
                { "delay_hours": 0, "template_ref": "welcome-1", "body": "One" },
                { "delay_hours": 1, "template_ref": "welcome-2", "body": "Two" } ] }))
            .await
            .json();
        request
            .post(&format!(
                "/api/nurture-sequences/{}/enrollments",
                sequence["pid"].as_str().unwrap()
            ))
            .json(&json!({ "contact_pid": ada }))
            .await
            .assert_status_ok();
        for _ in 0..2 {
            let swept: Value = request.post("/api/nurture/advance").await.json();
            assert_eq!(swept["sent"], 0, "{swept}");
        }
        let pool = contact_relationship_management::db::pool(&ctx);
        let (state, error) = first_delivery(pool).await;
        assert_eq!(state, "failed");
        let error = error.unwrap();
        assert!(error.starts_with("permanent: outcome unknown"), "{error}");
        let (step, status): (i32, String) =
            sqlx::query_as("SELECT current_step, status FROM nurture_enrollments")
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!((step, status.as_str()), (1, "active"));
        let touches: i64 =
            sqlx::query_scalar("SELECT count(*) FROM activities WHERE kind = 'email'")
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(touches, 0);
        let bodies = taken.lock().unwrap().clone();
        assert_eq!(bodies.len(), 1);
        let report: Value =
            provider_event!(&request, &message_id_in(&bodies[0]), "bounce_hard").json();
        assert_eq!(report["result"], "recorded", "{report}");
        let found: Value = request
            .get(&format!("/api/contacts/{ada}/email-suppression"))
            .await
            .json();
        assert_eq!(found["suppressed"], true, "{found}");
    })
    .await;
    settings::update(|s| s.webhook_secret = None);
}

/// CRM-T426: the person service is down during a run. The contact has not been found to have no
/// address: the delivery is retried when the service is back, and the campaign waits for it. A
/// person the service does not know has no address.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_address_lookup_that_failed_is_retried_and_the_campaign_stays_open() {
    use std::sync::atomic::{AtomicU16, Ordering};
    let status = std::sync::Arc::new(AtomicU16::new(503));
    let answers = status.clone();
    let app = axum::Router::new().fallback(move || {
        let status = StatusCode::from_u16(answers.load(Ordering::SeqCst)).unwrap();
        async move { (status, axum::Json(json!({ "email": "ada@example.test" }))) }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut env = crate::scoped_env::ScopedEnv::default();
    env.set("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL", &url);

    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let pool = contact_relationship_management::db::pool(&ctx);
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let sequence: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Welcome", "steps": [
                { "delay_hours": 0, "template_ref": "welcome-1", "body": "One" }] }))
            .await
            .json();
        request
            .post(&format!(
                "/api/nurture-sequences/{}/enrollments",
                sequence["pid"].as_str().unwrap()
            ))
            .json(&json!({ "contact_pid": ada }))
            .await
            .assert_status_ok();
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        let gone = scheduled_campaign!(&request, Some("Hello again"));
        let run = |pid: &str| request.post(&format!("/api/campaigns/{pid}/run"));
        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Http;
        });

        let down: Value = run(&campaign).await.json();
        let swept: Value = request.post("/api/nurture/advance").await.json();
        let during: Vec<(String, Option<String>)> =
            sqlx::query_as("SELECT state, error FROM email_deliveries ORDER BY id")
                .fetch_all(pool)
                .await
                .unwrap();
        status.store(200, Ordering::SeqCst);
        let up: Value = run(&campaign).await.json();
        let sent = recorder.sent().len();
        let swept_again: Value = request.post("/api/nurture/advance").await.json();
        status.store(404, Ordering::SeqCst);
        let unknown: Value = run(&gone).await.json();
        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Stub;
        });

        assert_eq!(down["status"], "running", "{down}");
        assert_eq!(swept["held"], 1, "{swept}");
        assert_eq!(during.len(), 2);
        for (state, error) in &during {
            assert_eq!(state, "failed", "{during:?}");
            assert!(
                error.as_deref().unwrap().starts_with("transient:"),
                "{during:?}"
            );
        }
        assert_eq!(up["status"], "completed", "{up}");
        assert_eq!(sent, 1, "sent once the service was back");
        assert_eq!(swept_again["sent"], 1, "{swept_again}");
        assert_eq!(unknown["status"], "completed", "{unknown}");
        let progress: Value = request
            .get(&format!("/api/campaigns/{gone}/deliveries"))
            .await
            .json();
        assert_eq!(progress["by_state"]["no_address"], 1, "{progress}");
    })
    .await;
}

/// CRM-T426: a failed delivery is tried again before the ones with no address, which a run would
/// otherwise list for ever in its place when there are more of them than a batch holds.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_failed_delivery_is_retried_before_more_than_a_batch_with_no_address() {
    settings::update(|s| s.mail_batch = 2);
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        for name in ["No Address One", "No Address Two", "No Address Three"] {
            let _ = seed_contact!(&request, name).await;
        }
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        give_address!(&request, ada, "ada@example.test");
        recorder.fail_for("ada@example.test");
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        let first: Value = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .json();
        assert_eq!(first["status"], "running", "{first}");
        recorder.heal("ada@example.test");
        let second: Value = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .json();
        assert_eq!(recorder.sent().len(), 1, "{second}");
        assert_eq!(second["status"], "completed", "{second}");
    })
    .await;
    settings::update(|s| s.mail_batch = 200);
}

/// CRM-T426: a contact is in a sequence once at a time. One who finished it may start again, and a
/// step already sent to them is passed over: not sent, and no second touch for a message that did not go.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_contact_is_in_a_sequence_once_and_a_step_already_sent_leaves_no_second_touch() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let (recorder, _restore) = recording();
        for (simulated, name) in [(true, "Ada Lovelace"), (false, "Grace Hopper")] {
            let pid = seed_contact!(&request, name).await;
            give_address!(&request, pid, &format!("{}@example.test", Uuid::new_v4()));
            let sequence: Value = request
                .post("/api/nurture-sequences")
                .json(&json!({ "name": "Welcome", "steps": [
                    { "delay_hours": 0, "template_ref": "welcome-1", "body": "One" }] }))
                .await
                .json();
            let path = format!(
                "/api/nurture-sequences/{}/enrollments",
                sequence["pid"].as_str().unwrap()
            );
            let enrol = || request.post(&path).json(&json!({ "contact_pid": pid }));
            enrol().await.assert_status_ok();
            enrol()
                .await
                .assert_status(StatusCode::UNPROCESSABLE_ENTITY);
            if simulated {
                mail::set(Sender::Simulated);
            } else {
                mail::set(Sender::Recording(recorder.clone()));
            }
            let first: Value = request.post("/api/nurture/advance").await.json();
            assert_eq!(first["sent"], 1, "{name}: {first}");

            enrol().await.assert_status_ok();
            let retained: Value = request.post("/api/nurture/advance").await.json();
            assert_eq!(retained["sent"], 0, "{name}: {retained}");
            sqlx::query("UPDATE email_deliveries SET sent_at = now() - interval '800 days' WHERE contact_pid = $1::uuid")
                .bind(&pid).execute(pool).await.unwrap();
            let swept: Value = request.post("/api/retention/sweep").await.json();
            assert_eq!(swept["logs_deleted"]["email_deliveries"], 1, "{swept}");
            enrol().await.assert_status_ok();
            let again: Value = request.post("/api/nurture/advance").await.json();
            assert_eq!(again["sent"], 0, "{name}: {again}");
            let touches: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM activities WHERE kind = 'email' AND subject_pid = $1::uuid",
            )
            .bind(&pid)
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(touches, 1, "{name}");
            let active: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM nurture_enrollments WHERE status = 'active'",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(active, 0, "{name}");
        }
        assert_eq!(recorder.sent().len(), 1);
    })
    .await;
}

/// CRM-T426: an enrolment the sweep cannot advance is held and logged, and the others go on; one
/// whose contact is gone ends.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn one_bad_enrolment_does_not_stop_the_sweep() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let sequence: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Welcome", "steps": [
                { "delay_hours": 0, "template_ref": "welcome-1" }] }))
            .await
            .json();
        let path = format!(
            "/api/nurture-sequences/{}/enrollments",
            sequence["pid"].as_str().unwrap()
        );
        let mut people = Vec::new();
        for name in ["Broken", "Gone", "Ada Lovelace"] {
            let pid = seed_contact!(&request, name).await;
            request
                .post(&path)
                .json(&json!({ "contact_pid": pid }))
                .await
                .assert_status_ok();
            people.push(pid);
        }
        sqlx::query(
            "UPDATE nurture_enrollments SET current_step = -1 WHERE contact_pid = $1::uuid",
        )
        .bind(&people[0])
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("UPDATE contacts SET deleted_at = now() WHERE pid = $1::uuid")
            .bind(&people[1])
            .execute(pool)
            .await
            .unwrap();
        let answer = request.post("/api/nurture/advance").await;
        answer.assert_status_ok();
        let swept: Value = answer.json();
        assert_eq!(
            (swept["sent"].as_u64(), swept["held"].as_u64()),
            (Some(1), Some(1)),
            "{swept}"
        );
        let states: Vec<String> =
            sqlx::query_scalar("SELECT status FROM nurture_enrollments ORDER BY id")
                .fetch_all(pool)
                .await
                .unwrap();
        assert_eq!(states, ["active", "exited", "completed"]);
    })
    .await;
}

/// CRM-T426: a step's delay is at most a year; a longer one is refused, not shortened.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_nurture_delay_over_a_year_is_refused() {
    request::<App, _, _>(|request, _ctx| async move {
        for (hours, expected) in [(8_760, 200), (8_761, 422), (i32::MAX, 422)] {
            let answer = request
                .post("/api/nurture-sequences")
                .json(&json!({ "name": "Slow", "steps": [
                    { "delay_hours": hours, "template_ref": "t" }] }))
                .await;
            assert_eq!(answer.status_code(), expected, "{hours}: {}", answer.text());
        }
    })
    .await;
}

/// Add a contact for `person_ref` and record that they consent to marketing.
macro_rules! consenting_contact {
    ($request:expr, $person_ref:expr) => {{
        let made: Value = $request
            .post("/api/contacts")
            .json(&json!({ "person_ref": $person_ref, "display_name": "Back again" }))
            .await
            .json();
        let pid = made["pid"].as_str().unwrap().to_string();
        $request
            .post(&format!("/api/contacts/{pid}/consent"))
            .json(&json!({ "action": "granted", "source": "recorded by mistake" }))
            .await
            .assert_status_ok();
        pid
    }};
}

/// CRM-T379: with a key, a person who had asked not to be contacted before their erasure is sent no
/// marketing when they come back, whatever consent is recorded, until a user lifts it. Someone who
/// had not asked is mailed. No reference is stored.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn do_not_contact_outlasts_an_erasure_when_a_key_is_set() {
    let _scope = crate::scoped_auth::scoped(|s| s.do_not_contact_key = Some("k".repeat(32)));
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let pool = contact_relationship_management::db::pool(&ctx);
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let grace = seed_contact!(&request, "Grace Hopper").await;
        let ada_ref = give_address!(&request, ada, "ada@example.test");
        let grace_ref = give_address!(&request, grace, "grace@example.test");
        request
            .post(&format!("/api/contacts/{ada}/consent"))
            .json(&json!({ "action": "withdrawn", "source": "phone" }))
            .await
            .assert_status_ok();
        for (pid, kept) in [(&ada, true), (&grace, false)] {
            let erased: Value = request
                .post(&format!("/api/contacts/{pid}/erase"))
                .await
                .json();
            assert_eq!(erased["do_not_contact_kept"], kept, "{erased}");
        }
        let held: Vec<String> =
            sqlx::query_scalar("SELECT fingerprint FROM do_not_contact_fingerprints")
                .fetch_all(pool)
                .await
                .unwrap();
        assert_eq!(held.len(), 1);
        let id = ada_ref.trim_start_matches("person:");
        assert!(!held[0].contains(id), "{held:?}");

        // Both come back, and a consent is recorded for each.
        let ada = consenting_contact!(&request, &ada_ref);
        let grace = consenting_contact!(&request, &grace_ref);
        let suppression = format!("/api/contacts/{ada}/email-suppression");
        let state: Value = request.get(&suppression).await.json();
        assert_eq!(state["suppressed"], true, "{state}");
        assert_eq!(state["reason"], "do_not_contact", "{state}");
        let export: Value = request
            .get(&format!("/api/contacts/{ada}/subject-access"))
            .await
            .json();
        assert_eq!(
            export["email_suppressions"][0]["reason"], "do_not_contact",
            "{export}"
        );

        let campaign = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .assert_status_success();
        let sequence: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Welcome", "steps": [
                { "delay_hours": 0, "template_ref": "w", "subject": "Welcome", "body": "Hi." } ] }))
            .await
            .json();
        for pid in [&ada, &grace] {
            request
                .post(&format!(
                    "/api/nurture-sequences/{}/enrollments",
                    sequence["pid"].as_str().unwrap()
                ))
                .json(&json!({ "contact_pid": pid }))
                .await
                .assert_status_ok();
        }
        request
            .post("/api/nurture/advance")
            .await
            .assert_status_ok();
        let to: Vec<String> = recorder.sent().iter().map(|m| m.to.clone()).collect();
        assert_eq!(to, ["grace@example.test", "grace@example.test"]);

        // Merged into another contact, they are still not mailed: the stop follows the merge.
        let duplicate = seed_contact!(&request, "Ada, again").await;
        request
            .post(&format!("/api/contacts/{ada}/merge"))
            .json(&json!({ "into_pid": duplicate, "reason": "same person", "dry_run": false }))
            .await
            .assert_status_ok();
        let state: Value = request
            .get(&format!("/api/contacts/{duplicate}/email-suppression"))
            .await
            .json();
        assert_eq!(state["reason"], "do_not_contact", "{state}");
        let ada = duplicate;

        // Erased again while it still stands, it is kept although their consent says granted.
        let again: Value = request
            .post(&format!("/api/contacts/{ada}/erase"))
            .await
            .json();
        assert_eq!(again["do_not_contact_kept"], true, "{again}");
        let ada = consenting_contact!(&request, &ada_ref);

        // Lifted by a user, they are mailed.
        let suppression = format!("/api/contacts/{ada}/email-suppression");
        request.delete(&suppression).await.assert_status_ok();
        request.delete(&suppression).await.assert_status_not_found();
        recorder.clear();
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .assert_status_success();
        assert!(recorder.sent().iter().any(|m| m.to == "ada@example.test"));
    })
    .await;
}

/// CRM-T379: without a key an erasure keeps nothing, so a person who comes back and consents is
/// mailed.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_erasure_keeps_nothing_without_a_do_not_contact_key() {
    let _scope = crate::scoped_auth::scoped(|s| s.do_not_contact_key = None);
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let pool = contact_relationship_management::db::pool(&ctx);
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let ada_ref = give_address!(&request, ada, "ada@example.test");
        request
            .post(&format!("/api/contacts/{ada}/consent"))
            .json(&json!({ "action": "withdrawn", "source": "phone" }))
            .await
            .assert_status_ok();
        let erased: Value = request
            .post(&format!("/api/contacts/{ada}/erase"))
            .await
            .json();
        assert_eq!(erased["do_not_contact_kept"], false, "{erased}");
        let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM do_not_contact_fingerprints")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(kept, 0);
        consenting_contact!(&request, &ada_ref);
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .assert_status_success();
        assert_eq!(recorder.sent().len(), 1);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn audit_450_an_interrupted_empty_selection_stays_empty() {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let campaign = scheduled_campaign!(&request, Some("News"));
        let db = contact_relationship_management::db::pool(&ctx);
        let pid = Uuid::parse_str(&campaign).unwrap();
        deliveries::fix_audience(db, pid, &[]).await.unwrap();
        sqlx::query("UPDATE campaigns SET status='running' WHERE pid=$1")
            .bind(pid)
            .execute(db)
            .await
            .unwrap();
        let late = seed_contact!(&request, "Late").await;
        give_address!(&request, late, "late@example.test");
        let result: Value = request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .json();
        assert_eq!(result["status"], "completed");
        assert_eq!(result["recipients"], 0);
        assert!(recorder.sent().is_empty());
    })
    .await;
}

/// A second run reaches completion while the last claim is still in flight.
/// It must see the other worker's committed total when it gets the campaign lock.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn audit_450_late_batch_keeps_the_completed_count() {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let contact = seed_contact!(&request, "Ada").await;
        let campaign = scheduled_campaign!(&request, Some("News"));
        let db = contact_relationship_management::db::pool(&ctx);
        let pid = Uuid::parse_str(&campaign).unwrap();
        deliveries::fix_audience(db, pid, &[Uuid::parse_str(&contact).unwrap()]).await.unwrap();
        sqlx::query("UPDATE campaigns SET status='running' WHERE pid=$1")
            .bind(pid).execute(db).await.unwrap();
        sqlx::query("UPDATE email_deliveries SET state='sending', attempts=1, updated_at=now() WHERE campaign_pid=$1")
            .bind(pid).execute(db).await.unwrap();
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        let mut txn = other.begin().await.unwrap();
        sqlx::query("UPDATE campaigns SET status='completed', recipients=1 WHERE pid=$1")
            .bind(pid).execute(&mut *txn).await.unwrap();
        sqlx::query("UPDATE email_deliveries SET state='sent' WHERE campaign_pid=$1")
            .bind(pid).execute(&mut *txn).await.unwrap();
        let path = format!("/api/campaigns/{campaign}/run");
        let (response, ()) = tokio::join!(request.post(&path), super::commit_once_blocked(&other, txn));
        response.assert_status_ok();
        let row: Value = response.json();
        assert_eq!(row["status"], "completed");
        assert_eq!(row["recipients"], 1);
        assert!(recorder.sent().is_empty());
    })
    .await;
}

macro_rules! enrol_in_one_step {
    ($request:expr, $contact:expr $(, $code:expr)?) => {{
        let sequence: Value = $request.post("/api/nurture-sequences")
            .json(&json!({"name":"Welcome", $("consent_jurisdiction":$code,)?
                          "steps":[{"delay_hours":0,"template_ref":"welcome-1","body":"One"}]}))
            .await.json();
        let path = format!("/api/nurture-sequences/{}/enrollments", sequence["pid"].as_str().unwrap());
        $request.post(&path).json(&json!({"contact_pid":$contact})).await.assert_status_ok();
        path
    }};
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn nurture_progress_survives_lost_answers_and_log_retention() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let (recorder, _restore) = recording();
        let (sender, taken) = provider_losing_answers(1).await;
        mail::set(sender);
        let ada = seed_contact!(&request, "Ada").await;
        give_address!(&request, ada, "ada@example.test");
        let path = enrol_in_one_step!(&request, ada);
        let first: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(first["completed"], 1, "{first}");
        assert_eq!(taken.lock().unwrap().len(), 1);
        assert_eq!(first_delivery(pool).await.0, "failed");
        // No new mail is due on re-enrolment. A newly required sender setting cannot
        // hold up recorded progress, with or without the original delivery log.
        sqlx::query("INSERT INTO consent_jurisdictions (code, layer) VALUES ('XA', 'national')")
            .execute(pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO consent_profile_rows (code, key, value, effective_from, source, status)
            VALUES ('XA','message.postal_address','\"required\"','2020-01-01','guidance','read')",
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("UPDATE nurture_sequences SET consent_jurisdiction = 'XA'")
            .execute(pool)
            .await
            .unwrap();
        for prune in [false, true] {
            if prune {
                sqlx::query("UPDATE email_deliveries SET updated_at = now() - interval '800 days'")
                    .execute(pool)
                    .await
                    .unwrap();
                let swept: Value = request.post("/api/retention/sweep").await.json();
                assert_eq!(swept["logs_deleted"]["email_deliveries"], 1, "{swept}");
                mail::set(Sender::Simulated);
            } else {
                mail::set(Sender::Recording(recorder.clone()));
            }
            request
                .post(&path)
                .json(&json!({"contact_pid":ada}))
                .await
                .assert_status_ok();
            let again: Value = request.post("/api/nurture/advance").await.json();
            assert_eq!(again["sent"], 0, "{again}");
            assert_eq!(again["completed"], 1, "{again}");
            assert!(recorder.sent().is_empty());
        }
        let touches: i64 =
            sqlx::query_scalar("SELECT count(*) FROM activities WHERE kind = 'email'")
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(touches, 0);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn nurture_progress_stops_at_five_failed_attempts() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada").await;
        give_address!(&request, ada, "ada@example.test");
        recorder.fail_for("ada@example.test");
        let path = enrol_in_one_step!(&request, ada);
        for _ in 0..5 {
            request
                .post("/api/nurture/advance")
                .await
                .assert_status_ok();
        }
        recorder.heal("ada@example.test");
        request
            .post("/api/nurture/advance")
            .await
            .assert_status_ok();
        assert!(recorder.sent().is_empty());
        let state: (i32, String) = sqlx::query_as(
            "SELECT attempts, status FROM email_deliveries CROSS JOIN nurture_enrollments",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(state, (5, "exited".to_string()));
        request
            .post(&path)
            .json(&json!({"contact_pid":ada}))
            .await
            .assert_status_ok();
        request
            .post("/api/nurture/advance")
            .await
            .assert_status_ok();
        assert!(recorder.sent().is_empty());
    })
    .await;
}

async fn check_recipient_at_handoff(nurture: bool) {
    let (url, asked, answer) = paused_person_service().await;
    let mut env = crate::scoped_env::ScopedEnv::default();
    env.set("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL", &url);
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        let pid = seed_contact!(&request, "Ada").await;
        let path = if nurture {
            enrol_in_one_step!(&request, pid);
            "/api/nurture/advance".to_string()
        } else {
            let campaign = scheduled_campaign!(&request, Some("Hello"));
            format!("/api/campaigns/{campaign}/run")
        };
        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Http
        });
        let change = async {
            asked.notified().await;
            request
                .post(&format!("/api/contacts/{pid}/repoint"))
                .json(&json!({"person_ref": super::a_person(), "reason":"Registry change"}))
                .await
                .assert_status_ok();
            answer.notify_one();
        };
        let (response, ()) = tokio::join!(async { request.post(&path).await }, change);
        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Stub
        });
        if nurture {
            response.assert_status_ok();
        } else {
            response.assert_status(StatusCode::ACCEPTED);
            assert_eq!(response.json::<Value>()["status"], "running");
        }
        assert!(recorder.sent().is_empty());
        give_address!(&request, pid, "current@example.test");
        request.post(&path).await.assert_status_ok();
        let sent = recorder.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].to, "current@example.test");
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn campaign_checks_recipient_at_handoff() {
    check_recipient_at_handoff(false).await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn nurture_checks_recipient_at_handoff() {
    check_recipient_at_handoff(true).await;
}

/// Cross a local day during lookup without sleeping until midnight. These two
/// zones are one day apart. Both the new profile and new day are required.
async fn profile_changed_at_handoff(nurture: bool) {
    let (url, asked, answer) = paused_person_service().await;
    let mut env = crate::scoped_env::ScopedEnv::default();
    env.set("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL", &url);
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let (recorder, _restore) = recording();
        let pid = seed_contact!(&request, "Ada").await;
        sqlx::query("INSERT INTO consent_jurisdictions (code, layer) VALUES ('ZZ', 'national'), ('XA', 'national')")
            .execute(pool).await.unwrap();
        let contact = format!("/api/contacts/{pid}");
        request.put(&contact).json(&json!({"consent_jurisdiction":"XA"})).await.assert_status_ok();
        sqlx::query("INSERT INTO organization_settings (id, time_zone, fiscal_year_start_month, stalled_after_days, set_by)
                     VALUES (1, 'Pacific/Honolulu', 1, 30, 'test') ON CONFLICT (id) DO UPDATE SET time_zone = EXCLUDED.time_zone")
            .execute(pool).await.unwrap();
        let path = if nurture {
            enrol_in_one_step!(&request, pid, "ZZ");
            "/api/nurture/advance".to_string()
        } else {
            let campaign = scheduled_campaign!(&request, Some("Hello"), "ZZ");
            format!("/api/campaigns/{campaign}/run")
        };
        settings::update(|s| s.upstream_mode = contact_relationship_management::clients::Mode::Http);
        let change = async {
            asked.notified().await;
            // The contact's code won initially. Clearing it while the address lookup
            // is in flight must restore the send default for the final decision.
            let before: String = sqlx::query_scalar("SELECT basis->>'consent_jurisdiction' FROM email_deliveries")
                .fetch_one(pool).await.unwrap();
            assert_eq!(before, "XA");
            request.put(&contact).json(&json!({"consent_jurisdiction":null})).await.assert_status_ok();
            sqlx::query("INSERT INTO consent_profile_rows (code, key, value, effective_from, source, status)
                VALUES ('ZZ', 'consent.regime.email', '\"opt_in\"', (now() AT TIME ZONE 'Pacific/Kiritimati')::date, 'statute', 'read')")
                .execute(pool).await.unwrap();
            sqlx::query("INSERT INTO consent_profile_rows (code, key, value, effective_from, source, status)
                VALUES ('ZZ', 'message.advertising_label', '{\"en\":\"[Ad]\"}', (now() AT TIME ZONE 'Pacific/Kiritimati')::date, 'guidance', 'read')")
                .execute(pool).await.unwrap();
            sqlx::query("UPDATE organization_settings SET time_zone = 'Pacific/Kiritimati', sender_name = 'New sender'")
                .execute(pool).await.unwrap();
            answer.notify_one();
        };
        let (response, ()) = tokio::join!(async {request.post(&path).await}, change);
        settings::update(|s| s.upstream_mode = contact_relationship_management::clients::Mode::Stub);
        response.assert_status_ok();
        assert_eq!(recorder.sent().len(), 1);
        let message = &recorder.sent()[0];
        assert!(message.subject.starts_with("[Ad] "), "{}", message.subject);
        assert!(message.text.ends_with("\n\n--\nNew sender"), "{}", message.text);
        assert_eq!(message.text.matches(message.unsubscribe_url.as_deref().unwrap()).count(), 1);
        let basis: Value = sqlx::query_scalar("SELECT basis FROM email_deliveries")
            .fetch_one(pool).await.unwrap();
        assert_eq!(basis["profile"]["source"], "statute", "{basis}");
        assert_eq!(basis["consent_jurisdiction"], "ZZ");
        assert_eq!(basis["purpose"], "marketing");
        assert_eq!(basis["channel"], "email");
        assert_eq!(basis["time_zone"], "Pacific/Kiritimati");
        assert_eq!(basis["as_of"], basis["profile"]["effective_from"]);
    }).await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn profile_and_day_at_handoff_are_recorded() {
    profile_changed_at_handoff(false).await;
    profile_changed_at_handoff(true).await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn required_sender_settings_block_before_queueing_and_do_not_starve_other_steps() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let (recorder, _restore) = recording();
        let ada = seed_contact!(&request, "Ada").await;
        give_address!(&request, ada, "ada@example.test");
        sqlx::query("INSERT INTO consent_jurisdictions (code, layer) VALUES ('XA', 'national')")
            .execute(pool).await.unwrap();
        sqlx::query("INSERT INTO consent_profile_rows (code, key, value, effective_from, source, status)
                     VALUES ('XA','message.sender_identification','\"required\"','2020-01-01','example','example'),
                            ('XA','message.postal_address','\"required\"','2020-01-01','example','example')")
            .execute(pool).await.unwrap();
        let campaign = scheduled_campaign!(&request, Some("News"), "XA");
        let run = format!("/api/campaigns/{campaign}/run");
        enrol_in_one_step!(&request, ada, "XA");

        let mut settings = json!({"time_zone":"UTC","fiscal_year_start_month":1});
        for (field, value) in [("sender_name","Example"),("contact_link","a@example.test"),("postal_address","Office 1")] {
            for path in [run.as_str(), "/api/nurture/advance"] {
                let refused = request.post(path).await;
                refused.assert_status_unprocessable_entity();
                assert!(refused.text().contains(field));
            }
            assert!(recorder.sent().is_empty());
            let queued: i64 = sqlx::query_scalar("SELECT count(*) FROM email_deliveries")
                .fetch_one(pool).await.unwrap();
            assert_eq!(queued, 0);
            if field == "postal_address" {
                // A sequence without a requirement can still advance in the same sweep.
                let grace = seed_contact!(&request, "Grace").await;
                give_address!(&request, grace, "grace@example.test");
                // A contact's own code takes precedence over both send defaults.
                sqlx::query("INSERT INTO consent_jurisdictions (code, layer) VALUES ('XB', 'national')")
                    .execute(pool).await.unwrap();
                request.put(&format!("/api/contacts/{grace}"))
                    .json(&json!({"consent_jurisdiction":"XB"})).await.assert_status_ok();
                enrol_in_one_step!(&request, grace, "XA");
                let sweep: Value = request.post("/api/nurture/advance").await.json();
                assert_eq!(sweep["sent"], 1, "{sweep}");
                assert_eq!(sweep["held"], 1, "{sweep}");
                assert_eq!(recorder.sent()[0].to, "grace@example.test");
                recorder.clear();
            }
            settings[field] = json!(value);
            request.put("/api/settings/organization").json(&settings).await.assert_status_ok();
        }
        request.post(&run).await.assert_status_ok();
        let sweep: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(sweep["sent"], 1, "{sweep}");
        assert_eq!(recorder.sent().len(), 3);
        assert!(recorder.sent().iter().all(|m| m.text.ends_with("Example\nOffice 1\na@example.test")));
        let codes: Vec<String> = sqlx::query_scalar(
            "SELECT basis->>'consent_jurisdiction' FROM email_deliveries ORDER BY 1"
        ).fetch_all(pool).await.unwrap();
        assert_eq!(codes, ["XA", "XA", "XB", "XB"]);
    }).await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn required_sender_settings_are_rechecked_after_address_lookup() {
    for nurture in [false, true] {
        let (url, asked, answer) = paused_person_service().await;
        let mut env = crate::scoped_env::ScopedEnv::default();
        env.set("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL", &url);
        request::<App, _, _>(|request, ctx| async move {
            let pool = contact_relationship_management::db::pool(&ctx);
            let (recorder, _restore) = recording();
            let pid = seed_contact!(&request, "Ada").await;
            sqlx::query("INSERT INTO consent_jurisdictions (code, layer) VALUES ('XA', 'national')")
                .execute(pool).await.unwrap();
            sqlx::query("UPDATE contacts SET consent_jurisdiction = 'XA' WHERE pid = $1::uuid")
                .bind(&pid).execute(pool).await.unwrap();
            sqlx::query("INSERT INTO consent_profile_rows (code, key, value, effective_from, source, status)
                VALUES ('XA','message.postal_address','\"required\"','2020-01-01','guidance','read')")
                .execute(pool).await.unwrap();
            request.put("/api/settings/organization").json(&json!({
                "time_zone":"UTC","fiscal_year_start_month":1,"postal_address":"Office 1"
            })).await.assert_status_ok();
            let path = if nurture {
                enrol_in_one_step!(&request, pid);
                "/api/nurture/advance".to_string()
            } else {
                let campaign = scheduled_campaign!(&request, Some("Hello"));
                format!("/api/campaigns/{campaign}/run")
            };
            settings::update(|s| s.upstream_mode = contact_relationship_management::clients::Mode::Http);
            let change = async {
                asked.notified().await;
                sqlx::query("UPDATE organization_settings SET postal_address = NULL")
                    .execute(pool).await.unwrap();
                answer.notify_one();
            };
            let (response, ()) = tokio::join!(async {request.post(&path).await}, change);
            settings::update(|s| s.upstream_mode = contact_relationship_management::clients::Mode::Stub);
            if nurture {
                response.assert_status_unprocessable_entity();
            } else {
                response.assert_status(axum::http::StatusCode::ACCEPTED);
            }
            assert!(recorder.sent().is_empty());
            let (basis, handed_off): (Value, bool) = sqlx::query_as("SELECT basis, handed_off FROM email_deliveries")
                .fetch_one(pool).await.unwrap();
            assert!(!handed_off);
            assert_eq!(basis["missing_sender_setting"], "postal_address");
            assert_eq!(basis["message_rules"]["postal_address_required"], true);
        }).await;
    }
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn tightening_the_resend_rule_closes_an_unknown_even_after_a_diagnostic_edit() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let (_recorder, _restore) = recording();
        let (sender, taken) = provider_losing_answers(1).await;
        mail::set(sender);
        let pid = seed_contact!(&request, "Ada").await;
        give_address!(&request, pid, "ada@example.test");
        let campaign = scheduled_campaign!(&request, Some("Hello"));
        let policy = format!("/api/campaigns/{campaign}/unknown-outcome");
        let run = format!("/api/campaigns/{campaign}/run");
        request
            .put(&policy)
            .json(&json!({"unknown_outcome":"resend"}))
            .await
            .assert_status_ok();
        let uncertain = request.post(&run).await;
        uncertain.assert_status(StatusCode::ACCEPTED);
        assert_eq!(uncertain.json::<Value>()["status"], "running");
        sqlx::query("UPDATE email_deliveries SET error = 'diagnostic rewritten'")
            .execute(pool)
            .await
            .unwrap();
        request
            .put(&policy)
            .json(&json!({"unknown_outcome":"do_not_resend"}))
            .await
            .assert_status_ok();
        request.post(&run).await.assert_status_ok();
        assert_eq!(taken.lock().unwrap().len(), 1);
        let kind: String = sqlx::query_scalar("SELECT failure_kind FROM email_deliveries")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(kind, "unknown_final");
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn a_failed_nurture_lookup_is_retryable_without_recording_a_hand_off() {
    let (url, _asked, answer) = paused_person_response(StatusCode::SERVICE_UNAVAILABLE).await;
    let mut env = crate::scoped_env::ScopedEnv::default();
    env.set("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL", &url);
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let pid = seed_contact!(&request, "Ada").await;
        enrol_in_one_step!(&request, pid);
        let _scope = crate::scoped_auth::scoped(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Http;
        });
        for attempt in 1..=deliveries::MAX_ATTEMPTS {
            answer.notify_one();
            request
                .post("/api/nurture/advance")
                .await
                .assert_status_ok();
            let (attempts, kind, handed_off, status, basis): (i32, String, bool, String, Value) =
                sqlx::query_as(
                    "SELECT attempts, failure_kind, handed_off, status, basis \
                     FROM email_deliveries CROSS JOIN nurture_enrollments",
                )
                .fetch_one(contact_relationship_management::db::pool(&ctx))
                .await
                .unwrap();
            assert_eq!(attempts, attempt);
            assert_eq!(kind, "transient");
            assert!(!handed_off);
            assert_eq!(
                status,
                if attempt == deliveries::MAX_ATTEMPTS {
                    "exited"
                } else {
                    "active"
                }
            );
            assert_eq!(basis["basis"], "granted");
        }
        assert!(recorder.sent().is_empty());
    })
    .await;
}
