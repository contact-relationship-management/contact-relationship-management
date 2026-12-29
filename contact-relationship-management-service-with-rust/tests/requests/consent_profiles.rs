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

/// CRM-T166 / CRM-D21: administrator API for jurisdiction codes, append-only profile rows,
/// and acknowledgements: RBAC (`destructive` only), validation (cycles, layers, registry,
/// dates, `read` requiring `checked_on`, `through_id` existing for the code), audited writes,
/// and live effect on campaign preview acknowledgements with synthetic `XA`, `XB`, `XB-01`.
#[cfg(feature = "paseto")]
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
#[allow(clippy::too_many_lines)]
async fn consent_profile_admin_api_enforces_rbac_validation_audits_and_acknowledgements() {
    use super::enforcement::{keys_and_kid, sign_as};
    use crate::scoped_auth::scoped;
    use serde_json::{Value, json};

    let (keys, kid) = keys_and_kid();
    let policy = include_str!("../../config/abac-policy.reference.json");
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(policy.to_string());
    });
    let admin = sign_as(&kid, "profile-admin", &[("access", &["admin"])]);
    let writer = sign_as(&kid, "profile-writer", &[("access", &["write"])]);
    let marketing = sign_as(&kid, "profile-mkt", &[("marketing", &["true"])]);

    request::<App, _, _>(|request, ctx| async move {
        let pool = db::pool(&ctx);
        let auth = |token: &str| format!("Bearer {token}");

        // Non-admin callers cannot read or write consent profiles.
        for token in [&writer, &marketing] {
            assert_eq!(
                request
                    .get("/api/consent-profiles")
                    .add_header("authorization", auth(token))
                    .await
                    .status_code(),
                403
            );
            assert_eq!(
                request
                    .put("/api/consent-profiles/jurisdictions")
                    .add_header("authorization", auth(token))
                    .json(&json!({ "code": "XA", "layer": "national" }))
                    .await
                    .status_code(),
                403
            );
            assert_eq!(
                request
                    .post("/api/consent-profiles/rows")
                    .add_header("authorization", auth(token))
                    .json(&json!({
                        "code": "XA",
                        "key": "consent.regime.email",
                        "value": "soft_opt_in",
                        "effective_from": "2026-01-01",
                        "source": "CRM-D21 example",
                        "status": "example"
                    }))
                    .await
                    .status_code(),
                403
            );
            assert_eq!(
                request
                    .post("/api/consent-profiles/acknowledgements")
                    .add_header("authorization", auth(token))
                    .json(&json!({ "code": "XA", "through_id": 1 }))
                    .await
                    .status_code(),
                403
            );
        }

        // Register synthetic XA, XB and XB-01 (subnational under XB).
        for body in [
            json!({ "code": "XA", "layer": "national", "name": "Synthetic XA" }),
            json!({ "code": "XB", "layer": "national", "name": "Synthetic XB" }),
            json!({ "code": "XB-01", "layer": "subnational", "parent": "XB", "name": "Synthetic XB-01" }),
        ] {
            let res = request
                .put("/api/consent-profiles/jurisdictions")
                .add_header("authorization", auth(&admin))
                .json(&body)
                .await;
            res.assert_status_ok();
        }

        // Reject malformed code, layer/code mismatch, unregistered parent, self-parent,
        // layer inversion, cycle, and chain > 8.
        for bad in [
            json!({ "code": "xa", "layer": "national" }),
            json!({ "code": "XA", "layer": "subnational" }),
            json!({ "code": "XB-02", "layer": "national" }),
            json!({ "code": "XC", "layer": "national", "parent": "ZZ" }),
            json!({ "code": "XA", "layer": "national", "parent": "XA" }),
            json!({ "code": "XB", "layer": "national", "parent": "XB-01" }),
            json!({ "code": "XA", "layer": "national", "name": "   " }),
        ] {
            let res = request
                .put("/api/consent-profiles/jurisdictions")
                .add_header("authorization", auth(&admin))
                .json(&bad)
                .await;
            assert_eq!(res.status_code(), 422, "{bad}: {}", res.text());
        }

        // Chain of 8 is allowed; a 9th is refused.
        for i in 0..8 {
            let code = format!("S{i}");
            let parent = (i > 0).then(|| format!("S{}", i - 1));
            request
                .put("/api/consent-profiles/jurisdictions")
                .add_header("authorization", auth(&admin))
                .json(&json!({ "code": code, "layer": "supranational", "parent": parent }))
                .await
                .assert_status_ok();
        }
        assert_eq!(
            request
                .put("/api/consent-profiles/jurisdictions")
                .add_header("authorization", auth(&admin))
                .json(&json!({ "code": "S8", "layer": "supranational", "parent": "S7" }))
                .await
                .status_code(),
            422
        );
        // Closing S0 -> S7 would introduce a cycle.
        assert_eq!(
            request
                .put("/api/consent-profiles/jurisdictions")
                .add_header("authorization", auth(&admin))
                .json(&json!({ "code": "S0", "layer": "supranational", "parent": "S7" }))
                .await
                .status_code(),
            422
        );

        // Append-only profile rows: invalid shapes and rules are refused.
        for bad in [
            // Unregistered code
            json!({ "code": "ZZ", "key": "consent.regime.email", "value": "opt_in", "effective_from": "2026-01-01", "source": "s", "status": "example" }),
            // Unknown key
            json!({ "code": "XA", "key": "unknown.key", "value": "opt_in", "effective_from": "2026-01-01", "source": "s", "status": "example" }),
            // Invalid value for key
            json!({ "code": "XA", "key": "consent.regime.email", "value": "maybe", "effective_from": "2026-01-01", "source": "s", "status": "example" }),
            // effective_to before effective_from
            json!({ "code": "XA", "key": "consent.regime.email", "value": "opt_in", "effective_from": "2026-06-01", "effective_to": "2026-05-31", "source": "s", "status": "example" }),
            // status=read requires checked_on
            json!({ "code": "XA", "key": "consent.regime.email", "value": "opt_in", "effective_from": "2026-01-01", "source": "statute", "status": "read" }),
            // blank source
            json!({ "code": "XA", "key": "consent.regime.email", "value": "opt_in", "effective_from": "2026-01-01", "source": "  ", "status": "example" }),
        ] {
            let res = request
                .post("/api/consent-profiles/rows")
                .add_header("authorization", auth(&admin))
                .json(&bad)
                .await;
            assert_eq!(res.status_code(), 422, "{bad}: {}", res.text());
        }

        // Record example rows for XA and XB/XB-01, plus a read row with checked_on.
        let xa_row: Value = request
            .post("/api/consent-profiles/rows")
            .add_header("authorization", auth(&admin))
            .json(&json!({
                "code": "XA",
                "key": "consent.regime.email",
                "value": "soft_opt_in",
                "effective_from": "2026-01-01",
                "source": "CRM-D21 example",
                "status": "example"
            }))
            .await
            .json();
        let xa_id = xa_row["id"].as_i64().unwrap();
        let xb_row: Value = request
            .post("/api/consent-profiles/rows")
            .add_header("authorization", auth(&admin))
            .json(&json!({
                "code": "XB",
                "key": "consent.regime.email",
                "value": "opt_out",
                "effective_from": "2026-01-01",
                "source": "CRM-D21 example",
                "status": "example"
            }))
            .await
            .json();
        let xb_id = xb_row["id"].as_i64().unwrap();
        let xb01_row: Value = request
            .post("/api/consent-profiles/rows")
            .add_header("authorization", auth(&admin))
            .json(&json!({
                "code": "XB-01",
                "key": "consent.regime.email",
                "value": "implied",
                "effective_from": "2026-01-01",
                "effective_to": "2099-12-31",
                "source": "CRM-D21 checked",
                "checked_on": "2026-01-01",
                "status": "read"
            }))
            .await
            .json();
        assert_eq!(xb01_row["status"], "read");

        // Acknowledgements refuse non-existent or wrong-code through_id.
        for bad in [
            json!({ "code": "ZZ", "through_id": xa_id }),
            json!({ "code": "XA", "through_id": 0 }),
            json!({ "code": "XA", "through_id": xb_id }),
            json!({ "code": "XA", "through_id": 999_999 }),
        ] {
            assert_eq!(
                request
                    .post("/api/consent-profiles/acknowledgements")
                    .add_header("authorization", auth(&admin))
                    .json(&bad)
                    .await
                    .status_code(),
                422,
                "{bad}"
            );
        }

        // Campaign preview shows XA as unacknowledged before acknowledgement, then acknowledged after.
        let contact: Value = request
            .post("/api/contacts")
            .add_header("authorization", auth(&admin))
            .json(&json!({
                "person_ref": format!("person:{}", Uuid::new_v4()),
                "display_name": "XA Subject",
                "consent_jurisdiction": "XA"
            }))
            .await
            .json();
        let contact_pid = contact["pid"].as_str().unwrap();
        request
            .post(&format!("/api/contacts/{contact_pid}/consent"))
            .add_header("authorization", auth(&admin))
            .json(&json!({ "action": "granted", "source": "test" }))
            .await
            .assert_status_ok();
        let segment: Value = request
            .post("/api/segments")
            .add_header("authorization", auth(&admin))
            .json(&json!({ "name": "All" }))
            .await
            .json();
        let campaign: Value = request
            .post("/api/campaigns")
            .add_header("authorization", auth(&admin))
            .json(&json!({
                "name": "XA Check",
                "currency": "GBP",
                "segment_pid": segment["pid"]
            }))
            .await
            .json();
        let camp_pid = campaign["pid"].as_str().unwrap();

        let before: Value = request
            .get(&format!("/api/campaigns/{camp_pid}/preview"))
            .add_header("authorization", auth(&admin))
            .await
            .json();
        assert_eq!(before["groups"][0]["regime"], "opt_in");
        assert_eq!(before["groups"][0]["unacknowledged_regime"], "soft_opt_in");

        let ack: Value = request
            .post("/api/consent-profiles/acknowledgements")
            .add_header("authorization", auth(&admin))
            .json(&json!({ "code": "XA", "through_id": xa_id }))
            .await
            .json();
        assert_eq!(ack["code"], "XA");
        assert_eq!(ack["through_id"], xa_id);

        let after: Value = request
            .get(&format!("/api/campaigns/{camp_pid}/preview"))
            .add_header("authorization", auth(&admin))
            .await
            .json();
        assert_eq!(after["groups"][0]["regime"], "soft_opt_in");
        assert!(after["groups"][0]["unacknowledged_regime"].is_null());

        // Appending a later example row for XA requires a fresh acknowledgement.
        let newer: Value = request
            .post("/api/consent-profiles/rows")
            .add_header("authorization", auth(&admin))
            .json(&json!({
                "code": "XA",
                "key": "consent.regime.email",
                "value": "opt_out",
                "effective_from": "2026-01-01",
                "source": "CRM-D21 newer example",
                "status": "example"
            }))
            .await
            .json();
        assert!(newer["id"].as_i64().unwrap() > xa_id);
        let after_new_row: Value = request
            .get(&format!("/api/campaigns/{camp_pid}/preview"))
            .add_header("authorization", auth(&admin))
            .await
            .json();
        assert_eq!(after_new_row["groups"][0]["regime"], "opt_in");
        assert_eq!(after_new_row["groups"][0]["unacknowledged_regime"], "opt_out");

        // GET /api/consent-profiles returns registry, jurisdictions, rows, and acknowledgements.
        let listed: Value = request
            .get("/api/consent-profiles")
            .add_header("authorization", auth(&admin))
            .await
            .json();
        assert_eq!(listed["registry"].as_array().unwrap().len(), 13);
        assert!(listed["jurisdictions"].as_array().unwrap().iter().any(|j| j["code"] == "XB-01"));
        assert!(listed["rows"].as_array().unwrap().len() >= 4);
        assert_eq!(listed["acknowledgements"].as_array().unwrap().len(), 1);

        // Every write was audited.
        for (entity, action) in [
            ("consent_jurisdiction", "set"),
            ("consent_profile_row", "recorded"),
            ("consent_profile_acknowledgement", "acknowledged"),
        ] {
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM audit_logs WHERE entity = $1 AND action = $2",
            )
            .bind(entity)
            .bind(action)
            .fetch_one(pool)
            .await
            .unwrap();
            assert!(count >= 1, "missing audit row for {entity}/{action}");
        }
    })
    .await;
}

/// CRM-T166 / CRM-D21 decisions 4 & 7: editable consent purposes (create, update, retire;
/// `marketing` cannot be retired; retired purposes rejected on new campaigns/sequences/grants
/// while withdrawal stays allowed) and per-channel consent (`email`, `sms`, `phone`, `post`).
#[cfg(feature = "paseto")]
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn editable_consent_purposes_and_per_channel_consent_work_end_to_end() {
    use super::enforcement::{keys_and_kid, sign_as};
    use crate::scoped_auth::scoped;
    use serde_json::{Value, json};

    let (keys, kid) = keys_and_kid();
    let policy = include_str!("../../config/abac-policy.reference.json");
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(policy.to_string());
    });
    let admin = sign_as(&kid, "purpose-admin", &[("access", &["admin"])]);
    let writer = sign_as(&kid, "purpose-writer", &[("access", &["write"])]);

    request::<App, _, _>(|request, _ctx| async move {
        let auth = |token: &str| format!("Bearer {token}");

        // Writer can read purposes but cannot edit them.
        let initial: Value = request
            .get("/api/consent-purposes")
            .add_header("authorization", auth(&writer))
            .await
            .json();
        assert_eq!(initial.as_array().unwrap().len(), 4);
        assert_eq!(
            request
                .put("/api/consent-purposes")
                .add_header("authorization", auth(&writer))
                .json(&json!({
                    "key": "engagement",
                    "names": { "en": "Public engagement" },
                    "descriptions": {},
                    "active": true,
                    "soft_opt_in_eligible": false
                }))
                .await
                .status_code(),
            403
        );

        // Marketing cannot be retired.
        assert_eq!(
            request
                .put("/api/consent-purposes")
                .add_header("authorization", auth(&admin))
                .json(&json!({
                    "key": "marketing",
                    "names": { "en": "Marketing" },
                    "descriptions": {},
                    "active": false,
                    "soft_opt_in_eligible": true
                }))
                .await
                .status_code(),
            422
        );

        // Admin creates a custom purpose, uses it on a contact and campaign, then retires it.
        let created: Value = request
            .put("/api/consent-purposes")
            .add_header("authorization", auth(&admin))
            .json(&json!({
                "key": "community_updates",
                "names": { "en": "Community updates", "fr": "Nouvelles communautaires" },
                "descriptions": { "en": "Periodic partner engagement notices" },
                "active": true,
                "soft_opt_in_eligible": false
            }))
            .await
            .json();
        assert_eq!(created["position"], 4);

        let contact: Value = request
            .post("/api/contacts")
            .add_header("authorization", auth(&admin))
            .json(&json!({
                "person_ref": format!("person:{}", Uuid::new_v4()),
                "display_name": "Channel Subject"
            }))
            .await
            .json();
        let pid = contact["pid"].as_str().unwrap();

        // Grant on email and sms independently; phone stays never.
        request
            .post(&format!("/api/contacts/{pid}/consent"))
            .add_header("authorization", auth(&admin))
            .json(&json!({
                "purpose": "community_updates",
                "channel": "email",
                "action": "granted",
                "source": "test"
            }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/contacts/{pid}/consent"))
            .add_header("authorization", auth(&admin))
            .json(&json!({
                "purpose": "community_updates",
                "channel": "sms",
                "action": "granted",
                "source": "test"
            }))
            .await
            .assert_status_ok();
        assert_eq!(
            request
                .post(&format!("/api/contacts/{pid}/consent"))
                .add_header("authorization", auth(&admin))
                .json(&json!({
                    "purpose": "community_updates",
                    "channel": "fax",
                    "action": "granted",
                    "source": "test"
                }))
                .await
                .status_code(),
            422
        );

        let sms: Value = request
            .get(&format!("/api/contacts/{pid}/consents?channel=sms"))
            .add_header("authorization", auth(&admin))
            .await
            .json();
        let sms_state = sms["purposes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["purpose"] == "community_updates")
            .unwrap()["state"]
            .as_str()
            .unwrap();
        assert_eq!(sms_state, "granted");
        let phone: Value = request
            .get(&format!("/api/contacts/{pid}/consents?channel=phone"))
            .add_header("authorization", auth(&admin))
            .await
            .json();
        let phone_state = phone["purposes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["purpose"] == "community_updates")
            .unwrap()["state"]
            .as_str()
            .unwrap();
        assert_eq!(phone_state, "never");

        // Retire community_updates: new campaigns and new grants are refused, withdrawal stays allowed.
        let retired: Value = request
            .put("/api/consent-purposes")
            .add_header("authorization", auth(&admin))
            .json(&json!({
                "key": "community_updates",
                "names": { "en": "Community updates" },
                "descriptions": {},
                "active": false,
                "soft_opt_in_eligible": false
            }))
            .await
            .json();
        assert_eq!(retired["position"], 4);
        assert_eq!(retired["active"], false);

        assert_eq!(
            request
                .post("/api/campaigns")
                .add_header("authorization", auth(&admin))
                .json(&json!({
                    "name": "Retired Purpose Push",
                    "currency": "GBP",
                    "purpose": "community_updates"
                }))
                .await
                .status_code(),
            422
        );
        assert_eq!(
            request
                .post(&format!("/api/contacts/{pid}/consent"))
                .add_header("authorization", auth(&admin))
                .json(&json!({
                    "purpose": "community_updates",
                    "channel": "post",
                    "action": "granted",
                    "source": "test"
                }))
                .await
                .status_code(),
            422
        );
        request
            .post(&format!("/api/contacts/{pid}/consent"))
            .add_header("authorization", auth(&admin))
            .json(&json!({
                "purpose": "community_updates",
                "channel": "sms",
                "action": "withdrawn",
                "source": "test"
            }))
            .await
            .assert_status_ok();
    })
    .await;
}
