//! The stored consent profile adapter (CRM-D21): database rows become pure rules, evidence is
//! gathered without copying identity data, and every channel reaches one auditable decision.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use contact_relationship_management::consent_profiles::{self, Decision};
use contact_relationship_management::db;
use contact_relationship_management::models::rows;
use contact_relationship_management::rules::consent_regime::{Basis, Blocked, Layer, Regime};
use contact_relationship_management::time::Date;
use serial_test::serial;
use uuid::Uuid;

use super::seed_contact;

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn stored_profiles_drive_one_auditable_decision_per_channel() {
    request::<App, _, _>(|request, ctx| async move {
        let pid = seed_contact!(&request, "Profile subject").await;
        let pid = Uuid::parse_str(&pid).unwrap();
        let mut tx = db::pool(&ctx).begin().await.unwrap();

        sqlx::query("UPDATE contacts SET consent_jurisdiction = 'ZZ-1' WHERE pid = $1")
            .bind(pid)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO consent_jurisdictions (code, layer, parent) VALUES \
             ('ZZ', 'national', NULL), ('ZZ-1', 'subnational', 'ZZ')",
        )
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO consent_purposes \
             (key, position, names, descriptions, active, soft_opt_in_eligible) VALUES \
             ('marketing-profile-test', 999, '{\"en\":\"Marketing\"}', \
              '{\"en\":\"Product news\"}', true, true)",
        )
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO consent_profile_rows \
             (code, key, value, effective_from, source, status) VALUES \
             ('ZZ', 'consent.regime.sms', '\"implied\"', '2020-01-01', 'statute', 'read'), \
             ('ZZ', 'consent.implied.expiry_days.inquiry', '30', '2020-01-01', 'statute', 'read'), \
             ('ZZ-1', 'message.postal_address', '\"required\"', '2020-01-01', 'guidance', 'read'), \
             ('ZZ-1', 'message.advertising_label', '{\"en\":\"Ad\"}', '2020-01-01', 'guidance', 'read'), \
             ('ZZ', 'unknown.parameter', 'true', '2020-01-01', 'bad import', 'read')",
        )
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO consent_profile_acknowledgements (code, through_id) \
             SELECT 'ZZ', max(id) FROM consent_profile_rows WHERE code = 'ZZ'",
        )
        .execute(&mut *tx)
        .await
        .unwrap();

        let evidence_pid = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO tickets (pid, contact_pid, title, priority, channel, status, opened_at) \
             VALUES ($1, $2, 'Question', 'normal', 'web', 'open', now())",
        )
        .bind(evidence_pid)
        .bind(pid)
        .execute(&mut *tx)
        .await
        .unwrap();

        let loaded = consent_profiles::load(&mut tx).await.unwrap();
        assert!(
            loaded
                .links
                .iter()
                .any(|link| link.code == "ZZ"
                    && link.layer == Layer::National
                    && link.parent.is_none())
        );
        assert!(!loaded.rows.iter().any(|row| row.key == "unknown.parameter"));
        assert!(loaded.acks.iter().any(|ack| ack.code == "ZZ"));

        let chain = loaded.chain_for(Some("ZZ-1")).unwrap();
        assert_eq!(chain.iter().map(|step| step.code.as_str()).collect::<Vec<_>>(), ["ZZ-1", "ZZ"]);
        assert_eq!(loaded.chain_for(None), None);
        let malformed = consent_profiles::Loaded {
            links: vec![
                contact_relationship_management::rules::consent_regime::Link {
                    code: "AA".into(),
                    layer: Layer::National,
                    parent: Some("AA".into()),
                },
            ],
            ..Default::default()
        };
        assert_eq!(malformed.chain_for(Some("AA")).unwrap().len(), 1);

        let day = Date::parse_ymd("2026-11-19").unwrap();
        let rules = loaded.rules("sms", Some("ZZ-1"), day);
        assert_eq!(rules.regime, Regime::Implied);
        assert_eq!(rules.expiry_days.get("inquiry"), Some(&30));
        let message = loaded.message_rules(Some("ZZ-1"), day);
        assert!(message.postal_address_required);
        assert_eq!(message.advertising_label.unwrap()["en"], "Ad");

        let all_purposes = consent_profiles::purposes(&mut *tx).await.unwrap();
        let marketing = consent_profiles::purpose(&mut *tx, "marketing-profile-test")
            .await
            .unwrap()
            .unwrap();
        assert!(all_purposes.iter().any(|purpose| purpose.key == marketing.key));
        assert_eq!(
            consent_profiles::purpose_at(&mut *tx, marketing.position)
                .await
                .unwrap()
                .unwrap()
                .key,
            "marketing-profile-test"
        );
        assert!(consent_profiles::purpose(&mut *tx, "missing").await.unwrap().is_none());
        assert!(consent_profiles::purpose_at(&mut *tx, -1).await.unwrap().is_none());

        let contact = rows::contact(&mut *tx, pid).await.unwrap().unwrap();
        assert_eq!(
            consent_profiles::state_on(&mut *tx, &contact, "marketing", "email")
                .await
                .unwrap(),
            "granted"
        );
        assert_eq!(
            consent_profiles::state_on(&mut *tx, &contact, "marketing", "sms")
                .await
                .unwrap(),
            "never"
        );
        let evidence = consent_profiles::evidence(&mut *tx, pid).await.unwrap();
        assert!(evidence.iter().any(|item| item.pid == evidence_pid.to_string()));

        // The database's own clock, which stamped the evidence (`now()`, this transaction's start):
        // the service's follows it only to within half a round trip, so a few milliseconds behind
        // would put the evidence in the future (seen once, 2026-11-26, as `NoEvidence`).
        // `clock_timestamp()` is the time now, read on this transaction's connection, the pool's
        // only one.
        let decided_at: contact_relationship_management::time::Timestamp =
            sqlx::query_scalar("SELECT clock_timestamp()")
                .fetch_one(&mut *tx)
                .await
                .unwrap();
        let decision = consent_profiles::decide(
            &mut tx,
            &loaded,
            &contact,
            "marketing",
            "sms",
            None,
            decided_at,
            day,
        )
        .await
        .unwrap();
        assert!(decision.sends(), "{:?}", decision.outcome);
        assert!(matches!(decision.outcome, Ok(Basis::Implied { .. })));
        let record = decision.record().unwrap();
        assert_eq!(record["basis"], "implied");
        assert_eq!(record["consent_jurisdiction"], "ZZ-1");
        assert_eq!(record["regime"], "implied");
        assert_eq!(record["expiry_days"], serde_json::json!({"inquiry": 30}));

        let blocked = Decision {
            code: None,
            rules,
            outcome: Err(Blocked::Withdrawn),
        };
        assert!(!blocked.sends());
        assert_eq!(blocked.record().unwrap()["blocked"], "withdrawn");

        tx.rollback().await.unwrap();
    })
    .await;
}

/// CRM-T426: a purpose left `pending` by a form or a staff request after a withdrawal is still withdrawn
/// under every regime, and a web-form submission nobody has confirmed is no evidence.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_pending_purpose_that_was_withdrawn_before_is_blocked_under_every_regime() {
    request::<App, _, _>(|request, ctx| async move {
        let pid = seed_contact!(&request, "Withdrew before").await;
        let pid = Uuid::parse_str(&pid).unwrap();
        let mut tx = db::pool(&ctx).begin().await.unwrap();
        for sql in [
            "INSERT INTO consent_jurisdictions (code, layer, parent) VALUES \
             ('YA', 'national', NULL), ('YB', 'national', NULL), ('YC', 'national', NULL)",
            "INSERT INTO consent_profile_rows (code, key, value, effective_from, source, status) VALUES \
             ('YA', 'consent.regime.email', '\"opt_out\"', '2020-01-01', 'statute', 'read'), \
             ('YB', 'consent.regime.email', '\"implied\"', '2020-01-01', 'statute', 'read'), \
             ('YB', 'consent.implied.expiry_days.inquiry', '30', '2020-01-01', 'statute', 'read'), \
             ('YC', 'consent.regime.email', '\"soft_opt_in\"', '2020-01-01', 'statute', 'read'), \
             ('YC', 'consent.soft_opt_in.window_days.email', '730', '2020-01-01', 'statute', 'read')",
            "INSERT INTO consent_profile_acknowledgements (code, through_id) \
             SELECT code, max(id) FROM consent_profile_rows GROUP BY code",
            "INSERT INTO consent_purposes (key, position, names, descriptions, active, soft_opt_in_eligible) \
             VALUES ('newsletter', 1, '{}', '{}', true, true) \
             ON CONFLICT (key) DO UPDATE SET soft_opt_in_eligible = true",
            "INSERT INTO contact_consents (contact_pid, purpose, state, changed_at) \
             SELECT pid, 'newsletter', 'pending', now() FROM contacts",
        ] {
            sqlx::query(sql).execute(&mut *tx).await.unwrap();
        }
        sqlx::query(
            "INSERT INTO form_submissions (pid, form, contact_pid, lead_pid, purpose, confirmed_at) \
             VALUES (gen_random_uuid(), 'f', $1, gen_random_uuid(), 'newsletter', NULL)",
        )
        .bind(pid)
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO deals (pid, name, amount_minor, currency, primary_contact_pid, won, closed_at, \
             pipeline_pid, stage_pid) VALUES \
             (gen_random_uuid(), 'Won', 1, 'GBP', $1, true, now(), gen_random_uuid(), gen_random_uuid())",
        )
        .bind(pid)
        .execute(&mut *tx)
        .await
        .unwrap();
        let loaded = consent_profiles::load(&mut tx).await.unwrap();
        let contact = rows::contact(&mut *tx, pid).await.unwrap().unwrap();
        let day = Date::parse_ymd("2026-12-22").unwrap();
        // Nothing withdrawn yet: a form's own submission, unconfirmed, is no inquiry.
        for (withdrawn, code, sends) in [
            (false, "YA", true),
            (false, "YB", false),
            (false, "YC", true),
            (true, "YA", false),
            (true, "YB", false),
            (true, "YC", false),
        ] {
            if withdrawn {
                sqlx::query(
                    "INSERT INTO consent_events (pid, contact_pid, action, source, purpose, occurred_at) \
                     VALUES (gen_random_uuid(), $1, 'withdrawn', 'unsubscribe-link', 'newsletter', \
                     now() - interval '1 day'), \
                     (gen_random_uuid(), $1, 'pending', 'web_form:f', 'newsletter', now())",
                )
                .bind(pid)
                .execute(&mut *tx)
                .await
                .unwrap();
            }
            let now: contact_relationship_management::time::Timestamp =
                sqlx::query_scalar("SELECT clock_timestamp()")
                    .fetch_one(&mut *tx)
                    .await
                    .unwrap();
            let decision = consent_profiles::decide(
                &mut tx, &loaded, &contact, "newsletter", "email", Some(code), now, day,
            )
            .await
            .unwrap();
            assert_eq!(decision.sends(), sends, "{code} {withdrawn}: {:?}", decision.outcome);
            let record = decision.record().unwrap();
            if code == "YC" {
                assert_eq!(record["window_days"], 730);
            } else if code == "YB" {
                assert_eq!(record["expiry_days"], serde_json::json!({"inquiry": 30}));
            }
            if withdrawn {
                assert_eq!(decision.outcome, Err(Blocked::Withdrawn), "{code}");
            }
        }
        tx.rollback().await.unwrap();
    })
    .await;
}
