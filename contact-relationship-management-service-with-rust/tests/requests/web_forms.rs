//! Web form lead capture (CRM-R31): the origin check, the limits, the honeypot, double opt-in
//! before any mail, the nurture enrolment on confirmation, and the audit rows.

use axa_test::prelude::*;
use axum::http::StatusCode;
use contact_relationship_management::app::App;
use contact_relationship_management::mail::{self, Recorder, Sender};
use contact_relationship_management::settings::{self, Settings, WebForm};
use contact_relationship_management::unsubscribe::{self, Unsubscriber};
use serde_json::{Value, json};
use serial_test::serial;
use sqlx::Row as _;

use super::a_user;

const SECRET: &str = "0123456789abcdef0123456789abcdef";
const BASE: &str = "https://crm.example.org";
const ORIGIN: &str = "https://www.example.org";

/// Puts the process-wide settings and the sender back when a test ends, even by panic.
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        settings::install(Settings::default());
        mail::set(Sender::Simulated);
        unsubscribe::install(None);
    }
}

/// Makes the test client a proxy, as a form behind an ingress has one, so `X-Forwarded-For` names
/// each visitor. Read when the app boots. Safe as in `tests/rate_limit.rs`: `#[serial]`.
fn behind_a_proxy() {
    unsafe { std::env::set_var("TRUSTED_PROXIES", "127.0.0.1") };
}

fn arrange(forms: Vec<WebForm>) -> (Recorder, Restore) {
    let recorder = Recorder::default();
    mail::set(Sender::Recording(recorder.clone()));
    unsubscribe::install(Some(Unsubscriber::new(SECRET, BASE, true).unwrap()));
    settings::update(|s| {
        s.web_forms = forms;
    });
    (recorder, Restore)
}

/// Names the forms before the app boots: the service lists each form's path for `axa`'s
/// cross-site write guard when it starts, as it reads `CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORMS` then (CRM-T237). `arrange`
/// gives the full entries, with the same slugs, once the test has what they need.
fn forms_before_boot(slugs: &[&str]) -> Restore {
    let forms = slugs
        .iter()
        .map(|slug| form(slug, "marketing", None))
        .collect();
    settings::update(|s| s.web_forms = forms);
    Restore
}

fn form(slug: &str, purpose: &str, sequence: Option<uuid::Uuid>) -> WebForm {
    WebForm {
        slug: slug.to_string(),
        origins: vec![ORIGIN.to_string()],
        purpose: purpose.to_string(),
        sequence,
        consent_jurisdiction: None,
        sensitive_concerns_notice: None,
        sensitive_concerns_url: None,
    }
}

fn path_of(message_text: &str) -> String {
    let start = message_text.find(BASE).expect("a link in the message");
    let link: String = message_text[start..]
        .chars()
        .take_while(|c| !c.is_whitespace())
        .collect();
    link.strip_prefix(BASE).unwrap().to_string()
}

macro_rules! submit {
    ($request:expr, $slug:expr, $client:expr, $body:expr) => {
        $request
            .post(&format!("/forms/{}", $slug))
            .add_header("origin", ORIGIN)
            .add_header("x-forwarded-for", $client)
            .json(&$body)
            .await
    };
}

async fn count(db: &sqlx::PgPool, sql: &str) -> i64 {
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_optional(db)
        .await
        .unwrap()
        .unwrap()
        .try_get("n")
        .unwrap()
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_submission_makes_a_pending_lead_mails_one_confirmation_and_enrols_only_after_it() {
    behind_a_proxy();
    let _boot = forms_before_boot(&["news-signup"]);
    request::<App, _, _>(|request, ctx| async move {
        let sequence: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({
                "name": "Welcome", "purpose": "newsletter",
                "steps": [{ "delay_hours": 0, "template_ref": "w1",
                           "subject": "Welcome", "body": "Hello there" }],
            }))
            .await
            .json();
        let sequence_pid: uuid::Uuid = sequence["pid"].as_str().unwrap().parse().unwrap();
        let (recorder, _restore) =
            arrange(vec![form("news-signup", "newsletter", Some(sequence_pid))]);
        let before = count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM leads").await;

        let answer = submit!(
            request,
            "news-signup",
            "203.0.113.1",
            json!({ "name": "Ada Lovelace", "email": "ada@analytical.test" })
        );
        assert_eq!(answer.status_code(), StatusCode::ACCEPTED);
        assert_eq!(
            answer
                .header("access-control-allow-origin")
                .to_str()
                .unwrap(),
            ORIGIN
        );
        let first_answer: Value = answer.json();

        // A web lead, scored, linked to a contact, with no address stored anywhere in the CRM.
        assert_eq!(
            count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM leads").await,
            before + 1
        );
        assert_eq!(
            count(
                contact_relationship_management::db::pool(&ctx),
                "SELECT count(*) AS n FROM leads WHERE source = 'web' AND email IS NULL \
                 AND email_domain = 'analytical.test' AND contact_pid IS NOT NULL \
                 AND display_name = 'Ada Lovelace'"
            )
            .await,
            1
        );
        let contact_pid: String = sqlx::query("SELECT contact_pid::text AS p FROM leads WHERE source = 'web' LIMIT 1").fetch_optional(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap()
            .unwrap()
            .try_get("p")
            .unwrap();
        let states: Value = request
            .get(&format!("/api/contacts/{contact_pid}/consents"))
            .await
            .json();
        let newsletter = states["purposes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["purpose"] == "newsletter")
            .unwrap();
        assert_eq!(newsletter["state"], "pending");

        // One mail, the confirmation, to the address in the request; it is not marketing.
        let sent = recorder.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].to, "ada@analytical.test");
        assert!(sent[0].unsubscribe_url.is_none());
        let confirm = path_of(&sent[0].text);
        assert!(confirm.starts_with("/confirm/"));

        // No nurture mail and no enrolment before the visitor confirms.
        let advanced: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(advanced["sent"], 0);
        assert_eq!(recorder.sent().len(), 1);
        assert_eq!(
            count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM nurture_enrollments").await,
            0
        );

        // Opening the link changes nothing; pressing the button grants and enrols.
        request.get(&confirm).await.assert_status_ok();
        assert_eq!(
            count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM nurture_enrollments").await,
            0
        );
        request.post(&confirm).await.assert_status_ok();
        assert_eq!(
            count(
                contact_relationship_management::db::pool(&ctx),
                "SELECT count(*) AS n FROM nurture_enrollments WHERE status = 'active'"
            )
            .await,
            1
        );
        assert_eq!(
            count(
                contact_relationship_management::db::pool(&ctx),
                "SELECT count(*) AS n FROM form_submissions WHERE confirmed_at IS NOT NULL"
            )
            .await,
            1
        );
        let advanced: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(advanced["sent"], 1);
        assert_eq!(recorder.sent().len(), 2);
        assert_eq!(recorder.sent()[1].to, "ada@analytical.test");

        // The same visitor again: the same answer, no second lead, no second confirmation (they
        // are already confirmed), and the granted purpose is untouched.
        let again = submit!(
            request,
            "news-signup",
            "203.0.113.1",
            json!({ "name": "Ada Lovelace", "email": "ADA@analytical.test" })
        );
        assert_eq!(again.status_code(), StatusCode::ACCEPTED);
        assert_eq!(again.json::<Value>(), first_answer);
        assert_eq!(
            count(contact_relationship_management::db::pool(&ctx), "SELECT count(*) AS n FROM leads").await,
            before + 1
        );
        assert_eq!(recorder.sent().len(), 2);
        let states: Value = request
            .get(&format!("/api/contacts/{contact_pid}/consents"))
            .await
            .json();
        assert!(
            states["purposes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| { p["purpose"] == "newsletter" && p["state"] == "granted" })
        );

        // The audit row names the form and purpose and holds neither name nor address.
        let audit = sqlx::query("SELECT actor, snapshot::text AS d FROM audit_logs \
                 WHERE action = 'web_form_submitted' ORDER BY id LIMIT 1").fetch_optional(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap()
            .expect("an audit row");
        let detail: String = audit.try_get("d").unwrap();
        assert!(detail.contains("news-signup") && detail.contains("newsletter"));
        assert!(!detail.contains("Ada") && !detail.contains("analytical"));
        let actor: String = audit.try_get("actor").unwrap();
        assert_eq!(actor, "web_form:news-signup");
        assert_eq!(
            count(
                contact_relationship_management::db::pool(&ctx),
                "SELECT count(*) AS n FROM audit_logs WHERE snapshot::text ILIKE '%analytical.test%'"
            )
            .await,
            0
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn only_the_form_can_set_a_new_contacts_jurisdiction() {
    let _boot = forms_before_boot(&["plain", "first", "second"]);
    request::<App, _, _>(|request, ctx| async move {
        let db = contact_relationship_management::db::pool(&ctx);
        sqlx::query(
            "INSERT INTO consent_jurisdictions (code, layer) VALUES \
             ('XA','national'), ('XB','national')",
        )
        .execute(db)
        .await
        .unwrap();
        let (recorder, _restore) = arrange(vec![
            form("plain", "marketing", None),
            WebForm {
                consent_jurisdiction: Some("XA".into()),
                ..form("first", "marketing", None)
            },
            WebForm {
                consent_jurisdiction: Some("XB".into()),
                ..form("second", "marketing", None)
            },
        ]);
        // A visitor cannot choose a code, fill a blank or replace an existing one.
        let mut answers = Vec::new();
        for (slug, name) in [
            ("plain", "Ada"),
            ("first", "Lin"),
            ("second", "Ada"),
            ("second", "Lin"),
        ] {
            let response = submit!(
                request,
                slug,
                "192.0.2.185",
                json!({
                    "name": name, "email": format!("{name}@codes.test"),
                    "language": "fr", "consent_jurisdiction": "XB"
                })
            );
            assert_eq!(response.status_code(), StatusCode::ACCEPTED);
            answers.push(response.json::<Value>());
        }
        assert!(answers.iter().all(|a| *a == answers[0]));
        let created: Vec<(String, Option<String>, String, Option<Value>)> = sqlx::query_as(
            "SELECT a.actor, c.consent_jurisdiction, c.marketing_consent, a.snapshot \
             FROM contacts c JOIN audit_logs a ON a.entity_pid = c.pid \
             WHERE a.action = 'created' ORDER BY c.id",
        )
        .fetch_all(db)
        .await
        .unwrap();
        assert_eq!(
            created,
            vec![
                ("web_form:plain".into(), None, "pending".into(), None),
                (
                    "web_form:first".into(),
                    Some("XA".into()),
                    "pending".into(),
                    Some(json!({"fields":["consent_jurisdiction"]}))
                ),
            ]
        );
        assert_eq!(recorder.sent().len(), 2);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn a_missing_form_jurisdiction_stops_capture_before_and_after_person_lookup() {
    let _boot = forms_before_boot(&["retiring"]);
    request::<App, _, _>(|request, ctx| async move {
        let db = contact_relationship_management::db::pool(&ctx);
        let (recorder, _restore) = arrange(vec![WebForm {
            consent_jurisdiction: Some("XA".into()),
            ..form("retiring", "marketing", None)
        }]);
        let (tx, mut calls) = tokio::sync::mpsc::unbounded_channel();
        let pool = db.clone();
        let lookup = move |axum::Json(body): axum::Json<Value>| {
            let (pool, tx) = (pool.clone(), tx.clone());
            async move {
                tx.send(body).unwrap();
                sqlx::query("DELETE FROM consent_jurisdictions WHERE code = 'XA'")
                    .execute(&pool)
                    .await
                    .unwrap();
                axum::Json(json!({"pid":uuid::Uuid::new_v4()}))
            }
        };
        let router = axum::Router::new().route("/api/persons", axum::routing::post(lookup));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let mut env = crate::scoped_env::ScopedEnv::default();
        env.set("CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL", &url);
        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Http
        });

        let visitor = json!({"name":"Ada","email":"ada@retiring.test","language":"fr"});
        for registered in [false, true] {
            if registered {
                sqlx::query(
                    "INSERT INTO consent_jurisdictions (code, layer) VALUES ('XA','national')",
                )
                .execute(db)
                .await
                .unwrap();
            }
            let answer = submit!(request, "retiring", "192.0.2.186", visitor);
            assert_eq!(answer.status_code(), StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(answer.header("content-language"), "fr");
            let body: Value = answer.json();
            let fr = contact_relationship_management::rules::public_text::text_for("fr").unwrap();
            assert_eq!(body["error"], "unavailable");
            assert_eq!(body["detail"], fr.form_unavailable);
            assert!(!body.to_string().contains("XA"));
            if registered {
                assert_eq!(
                    calls.try_recv().unwrap(),
                    json!({"name":"Ada","email":"ada@retiring.test"})
                );
            }
            assert!(calls.try_recv().is_err());
        }
        server.abort();
        for table in ["contacts", "leads", "form_submissions"] {
            assert_eq!(
                count(db, &format!("SELECT count(*) AS n FROM {table}")).await,
                0
            );
        }
        assert!(recorder.sent().is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_origin_the_form_the_honeypot_and_the_input_are_checked() {
    behind_a_proxy();
    let _boot = forms_before_boot(&["contact-us"]);
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = arrange(vec![form("contact-us", "marketing", None)]);
        let contacts_before = count(
            contact_relationship_management::db::pool(&ctx),
            "SELECT count(*) AS n FROM contacts",
        )
        .await;
        let body = json!({ "name": "Grace", "email": "grace@navy.test" });

        // No such form: `404` to a caller that is no browser. From a page on another site,
        // `axa`'s cross-site write guard answers first, as only configured forms are left to
        // the form's own check (CRM-T237), so another site cannot learn which slugs exist.
        let unknown = request
            .post("/forms/nope")
            .add_header("x-forwarded-for", "198.51.100.1")
            .json(&body)
            .await;
        assert_eq!(unknown.status_code(), StatusCode::NOT_FOUND);
        let unknown_from_a_page = submit!(request, "nope", "198.51.100.1", body);
        assert_eq!(unknown_from_a_page.status_code(), StatusCode::FORBIDDEN);
        assert_eq!(
            unknown_from_a_page.json::<Value>()["code"],
            "origin_mismatch"
        );
        // Another website, and no origin at all.
        let foreign = request
            .post("/forms/contact-us")
            .add_header("origin", "https://evil.example")
            .add_header("x-forwarded-for", "198.51.100.1")
            .json(&body)
            .await;
        assert_eq!(foreign.status_code(), StatusCode::FORBIDDEN);
        assert!(
            foreign
                .maybe_header("access-control-allow-origin")
                .is_none()
        );
        let none = request
            .post("/forms/contact-us")
            .add_header("x-forwarded-for", "198.51.100.1")
            .json(&body)
            .await;
        assert_eq!(none.status_code(), StatusCode::FORBIDDEN);

        // The preflight is answered for the allowed origin only.
        let allowed = request
            .method(axum::http::Method::OPTIONS, "/forms/contact-us")
            .add_header("origin", ORIGIN)
            .await;
        assert_eq!(allowed.status_code(), StatusCode::NO_CONTENT);
        assert_eq!(
            allowed
                .header("access-control-allow-origin")
                .to_str()
                .unwrap(),
            ORIGIN
        );
        let refused = request
            .method(axum::http::Method::OPTIONS, "/forms/contact-us")
            .add_header("origin", "https://evil.example")
            .await;
        assert_eq!(refused.status_code(), StatusCode::FORBIDDEN);

        // Unusable input is a 422 and creates nothing.
        for bad in [
            json!({ "name": "G", "email": "not-an-address" }),
            json!({ "name": "G\nBcc: x@y.z", "email": "g@navy.test" }),
            json!({ "name": " ", "email": "g@navy.test" }),
        ] {
            let answer = submit!(request, "contact-us", "198.51.100.2", bad);
            assert_eq!(answer.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        }

        // A filled honeypot gets the normal answer and creates and sends nothing, even with an
        // address that would otherwise be refused.
        let trap = submit!(
            request,
            "contact-us",
            "198.51.100.3",
            json!({ "name": "Bot", "email": "bot@spam.test", "website": "http://spam.test" })
        );
        assert_eq!(trap.status_code(), StatusCode::ACCEPTED);
        let real = submit!(request, "contact-us", "198.51.100.4", body);
        assert_eq!(real.status_code(), StatusCode::ACCEPTED);
        assert_eq!(trap.json::<Value>(), real.json::<Value>());
        assert_eq!(
            count(
                contact_relationship_management::db::pool(&ctx),
                "SELECT count(*) AS n FROM contacts"
            )
            .await,
            contacts_before + 1,
            "only the real submission made a contact"
        );
        assert_eq!(recorder.sent().len(), 1);
        assert_eq!(recorder.sent()[0].to, "grace@navy.test");
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_client_and_a_form_are_limited_and_a_stranger_is_not_mailed_twice() {
    behind_a_proxy();
    let _boot = forms_before_boot(&["limited", "busy"]);
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = arrange(vec![
            form("limited", "marketing", None),
            form("busy", "marketing", None),
        ]);
        settings::update(|s| {
            s.web_form_client_limit = 3;
            s.web_form_limit = 5;
        });
        // One client: three in, the fourth is told when to come back.
        for n in 0..3 {
            let answer = submit!(
                request,
                "limited",
                "192.0.2.10",
                json!({ "name": "Hal", "email": format!("hal{n}@example.test") })
            );
            assert_eq!(answer.status_code(), StatusCode::ACCEPTED, "{n}");
        }
        let fourth = submit!(
            request,
            "limited",
            "192.0.2.10",
            json!({ "name": "Hal", "email": "hal3@example.test" })
        );
        assert_eq!(fourth.status_code(), StatusCode::TOO_MANY_REQUESTS);
        assert!(
            fourth
                .header("retry-after")
                .to_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
                >= 1
        );
        assert_eq!(
            fourth
                .header("access-control-allow-origin")
                .to_str()
                .unwrap(),
            ORIGIN,
            "the page can read the refusal"
        );
        // Another client is not affected, and another form is counted on its own.
        assert_eq!(
            submit!(
                request,
                "limited",
                "192.0.2.11",
                json!({ "name": "Hal", "email": "other@example.test" })
            )
            .status_code(),
            StatusCode::ACCEPTED
        );
        assert_eq!(
            submit!(
                request,
                "busy",
                "192.0.2.10",
                json!({ "name": "Hal", "email": "hal9@example.test" })
            )
            .status_code(),
            StatusCode::ACCEPTED
        );
        // The whole form: five an hour however many clients (four were counted above).
        assert_eq!(
            submit!(
                request,
                "limited",
                "192.0.2.12",
                json!({ "name": "Hal", "email": "fifth@example.test" })
            )
            .status_code(),
            StatusCode::ACCEPTED
        );
        assert_eq!(
            submit!(
                request,
                "limited",
                "192.0.2.13",
                json!({ "name": "Hal", "email": "sixth@example.test" })
            )
            .status_code(),
            StatusCode::TOO_MANY_REQUESTS
        );

        // Someone else's address cannot be flooded: a second submission for the same address
        // within the hour creates a second submission record but no second mail.
        settings::update(|s| s.web_form_client_limit = 50);
        let sent_before = recorder.sent().len();
        for client in ["192.0.2.20", "192.0.2.21"] {
            let _ = submit!(
                request,
                "busy",
                client,
                json!({ "name": "Victim", "email": "victim@example.test" })
            );
        }
        let to_victim = recorder
            .sent()
            .iter()
            .skip(sent_before)
            .filter(|m| m.to == "victim@example.test")
            .count();
        assert_eq!(to_victim, 1);
        assert_eq!(
            count(
                contact_relationship_management::db::pool(&ctx),
                "SELECT count(*) AS n FROM leads WHERE source = 'web' AND display_name = 'Victim'"
            )
            .await,
            1,
            "one open web lead per contact"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_unreachable_person_service_creates_nothing_and_erasure_removes_the_submissions() {
    behind_a_proxy();
    let _boot = forms_before_boot(&["signup"]);
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = arrange(vec![form("signup", "marketing", None)]);
        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Http
        });
        let contacts_before = count(
            contact_relationship_management::db::pool(&ctx),
            "SELECT count(*) AS n FROM contacts",
        )
        .await;
        let answer = submit!(
            request,
            "signup",
            "192.0.2.30",
            json!({ "name": "Alan", "email": "alan@bletchley.test" })
        );
        assert_eq!(answer.status_code(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            count(
                contact_relationship_management::db::pool(&ctx),
                "SELECT count(*) AS n FROM contacts"
            )
            .await,
            contacts_before
        );
        assert!(recorder.sent().is_empty());

        // Back to the stub: a submission, then erasure takes the record of it away.
        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Stub
        });
        assert_eq!(
            submit!(
                request,
                "signup",
                "192.0.2.31",
                json!({ "name": "Alan", "email": "alan@bletchley.test" })
            )
            .status_code(),
            StatusCode::ACCEPTED
        );
        let contact_pid: String = sqlx::query(
            "SELECT contact_pid::text AS p FROM form_submissions ORDER BY id DESC LIMIT 1",
        )
        .fetch_optional(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap()
        .unwrap()
        .try_get("p")
        .unwrap();
        request
            .post(&format!("/api/contacts/{contact_pid}/consent"))
            .json(&json!({ "action": "withdrawn", "source": "test" }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/contacts/{contact_pid}/erase"))
            .await
            .assert_status_ok();
        assert_eq!(
            count(
                contact_relationship_management::db::pool(&ctx),
                &format!(
                    "SELECT count(*) AS n FROM form_submissions WHERE contact_pid = '{contact_pid}'"
                )
            )
            .await,
            0
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_confirmation_mail_is_in_the_language_of_the_request_that_asked_for_it() {
    // CRM-T180: the form page's `language`, else the request's Accept-Language, else English;
    // the link opens the confirmation page in the same language; nothing about it is stored.
    behind_a_proxy();
    let _boot = forms_before_boot(&["lang-signup"]);
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = arrange(vec![form("lang-signup", "newsletter", None)]);

        // The browser asks for French: the answer and the mail are French.
        let answer = request
            .post("/forms/lang-signup")
            .add_header("origin", ORIGIN)
            .add_header("x-forwarded-for", "192.0.2.10")
            .add_header("accept-language", "fr-CA, en;q=0.5")
            .json(&json!({ "name": "Marie Curie", "email": "marie@radium.test" }))
            .await;
        assert_eq!(answer.status_code(), StatusCode::ACCEPTED);
        assert_eq!(answer.header("content-language").to_str().unwrap(), "fr");
        assert_eq!(answer.header("vary").to_str().unwrap(), "accept-language");
        let french: Value = answer.json();
        let words = contact_relationship_management::rules::public_text::text_for("fr").unwrap();
        assert_eq!(french["message"], words.form_received);
        assert_ne!(
            words.form_received,
            contact_relationship_management::rules::public_text::english().form_received
        );
        let sent = recorder.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].subject, "Veuillez confirmer votre abonnement");
        // Nothing the visitor typed is in it but the address it goes to (CRM-R31).
        assert!(sent[0].text.starts_with("Bonjour,\n"), "{}", sent[0].text);
        assert!(!sent[0].text.contains("Curie"), "{}", sent[0].text);
        assert_eq!(sent[0].to_name, "");
        assert!(sent[0].text.contains("La lettre d"), "{}", sent[0].text);
        let confirm = path_of(&sent[0].text);
        assert!(confirm.ends_with("?lang=fr"), "{confirm}");
        // The page the link opens is French, whatever the browser that opens it asks for.
        let page = request
            .get(&confirm)
            .add_header("accept-language", "de")
            .await;
        page.assert_status_ok();
        assert!(page.text().contains("<html lang=\"fr\""), "{}", page.text());

        // The form page names its language: it wins over the browser's.
        let answer = request
            .post("/forms/lang-signup")
            .add_header("origin", ORIGIN)
            .add_header("x-forwarded-for", "192.0.2.11")
            .add_header("accept-language", "de")
            .json(&json!({ "name": "Ibn Sina", "email": "ibn@sina.test", "language": "ar" }))
            .await;
        assert_eq!(answer.header("content-language").to_str().unwrap(), "ar");
        let sent = recorder.sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1].subject, "يرجى تأكيد اشتراكك");
        assert!(path_of(&sent[1].text).ends_with("?lang=ar"));

        // A language the pages lack, and no header: English.
        let answer = request
            .post("/forms/lang-signup")
            .add_header("origin", ORIGIN)
            .add_header("x-forwarded-for", "192.0.2.12")
            .json(
                &json!({ "name": "Orhan Pamuk", "email": "orhan@istanbul.test", "language": "tr" }),
            )
            .await;
        assert_eq!(answer.header("content-language").to_str().unwrap(), "en");
        let sent = recorder.sent();
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[2].subject, "Please confirm your subscription");
        assert!(
            sent[2].text.contains("receive: The newsletter."),
            "{}",
            sent[2].text
        );
        assert!(path_of(&sent[2].text).ends_with("?lang=en"));

        // No language is kept: no column of the contact or of the submission holds one.
        let columns = sqlx::query(
            "SELECT count(*) AS n FROM information_schema.columns \
                 WHERE table_name IN ('contacts', 'form_submissions', 'link_tokens') \
                 AND column_name ILIKE '%lang%'",
        )
        .fetch_optional(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap()
        .unwrap()
        .try_get::<i64, _>("n")
        .unwrap();
        assert_eq!(columns, 0);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_form_s_refusals_are_in_the_language_of_the_request() {
    // CRM-T182: the 422, 403, 429 and 503 answers follow the language the 202 does (CRM-T180):
    // the form's `language`, else Accept-Language, else English. Their `error` code does not
    // change with the language.
    use contact_relationship_management::rules::public_text::{english, text_for};
    behind_a_proxy();
    let _boot = forms_before_boot(&["lang-refusals"]);
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = arrange(vec![form("lang-refusals", "marketing", None)]);
        // The answer's Content-Language is `lang`; its body.
        macro_rules! in_lang {
            ($answer:expr, $lang:expr) => {{
                assert_eq!(
                    $answer.header("content-language").to_str().unwrap(),
                    $lang,
                    "{}",
                    $answer.text()
                );
                $answer.json::<Value>()
            }};
        }

        // 422 by Accept-Language: Spanish texts for each field, the title too.
        let answer = request
            .post("/forms/lang-refusals")
            .add_header("origin", ORIGIN)
            .add_header("x-forwarded-for", "192.0.2.40")
            .add_header("accept-language", "es-MX, en;q=0.3")
            .json(&json!({ "name": " ", "email": "not-an-address" }))
            .await;
        assert_eq!(answer.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        let es = text_for("es").unwrap();
        let body = in_lang!(answer, "es");
        assert_eq!(body["error"], "validation", "{body}");
        assert_eq!(body["title"], es.form_invalid_title, "{body}");
        assert_eq!(
            body["errors"],
            json!([{ "pointer": "/name", "detail": es.form_name_invalid },
                   { "pointer": "/email", "detail": es.form_email_invalid }]),
            "{body}"
        );
        assert_eq!(
            answer
                .header("access-control-allow-origin")
                .to_str()
                .unwrap(),
            ORIGIN
        );

        // 403 by the form's `language`, over the browser's.
        let answer = request
            .post("/forms/lang-refusals")
            .add_header("origin", "https://evil.example")
            .add_header("x-forwarded-for", "192.0.2.41")
            .add_header("accept-language", "de")
            .json(&json!({ "name": "Ada", "email": "ada@example.test", "language": "fr" }))
            .await;
        assert_eq!(answer.status_code(), StatusCode::FORBIDDEN);
        let fr = text_for("fr").unwrap();
        let body = in_lang!(answer, "fr");
        assert_eq!(body["error"], "forbidden", "{body}");
        assert_eq!(body["title"], fr.form_refused_title, "{body}");
        assert_eq!(body["detail"], fr.form_refused, "{body}");

        // 429 in Hindi, with its Retry-After.
        settings::update(|s| s.web_form_client_limit = 1);
        for expected in [StatusCode::ACCEPTED, StatusCode::TOO_MANY_REQUESTS] {
            let answer = request
                .post("/forms/lang-refusals")
                .add_header("origin", ORIGIN)
                .add_header("x-forwarded-for", "192.0.2.42")
                .json(&json!({ "name": "Ada", "email": "ada@example.test", "language": "hi-IN" }))
                .await;
            assert_eq!(answer.status_code(), expected);
            if expected == StatusCode::TOO_MANY_REQUESTS {
                let hi = text_for("hi").unwrap();
                assert!(answer.maybe_header("retry-after").is_some());
                let body = in_lang!(answer, "hi");
                assert_eq!(body["error"], "too_many_requests", "{body}");
                assert_eq!(body["title"], hi.form_busy_title, "{body}");
                assert_eq!(body["detail"], hi.form_busy, "{body}");
            }
        }
        settings::update(|s| s.web_form_client_limit = 50);

        // 503 in Chinese when the person service cannot be reached; nothing is created or sent.
        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Http
        });
        let sent_before = recorder.sent().len();
        let contacts_before = count(
            contact_relationship_management::db::pool(&ctx),
            "SELECT count(*) AS n FROM contacts",
        )
        .await;
        let answer = request
            .post("/forms/lang-refusals")
            .add_header("origin", ORIGIN)
            .add_header("x-forwarded-for", "192.0.2.43")
            .add_header("accept-language", "zh-CN")
            .json(&json!({ "name": "Lin", "email": "lin@example.test" }))
            .await;
        assert_eq!(answer.status_code(), StatusCode::SERVICE_UNAVAILABLE);
        let zh = text_for("zh").unwrap();
        let body = in_lang!(answer, "zh");
        assert_eq!(body["error"], "unavailable", "{body}");
        assert_eq!(body["title"], zh.form_unavailable_title, "{body}");
        assert_eq!(body["detail"], zh.form_unavailable, "{body}");
        assert_eq!(recorder.sent().len(), sent_before);
        assert_eq!(
            count(
                contact_relationship_management::db::pool(&ctx),
                "SELECT count(*) AS n FROM contacts"
            )
            .await,
            contacts_before
        );

        // No language asked for: English, and the same codes.
        settings::update(|s| {
            s.upstream_mode = contact_relationship_management::clients::Mode::Stub
        });
        let answer = request
            .post("/forms/lang-refusals")
            .add_header("origin", ORIGIN)
            .add_header("x-forwarded-for", "192.0.2.44")
            .json(&json!({ "name": "Ada", "email": "nope" }))
            .await;
        assert_eq!(answer.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        let body = in_lang!(answer, "en");
        assert_eq!(body["error"], "validation", "{body}");
        assert_eq!(body["title"], english().form_invalid_title, "{body}");
        assert_eq!(
            body["errors"][0]["detail"],
            english().form_email_invalid,
            "{body}"
        );
    })
    .await;
}

/// A workflow on `lead_created` runs inside the form's `sqlx` transaction,
/// with its savepoint written as SQL (CRM-T209): a failing action undoes the run's own writes and
/// spares the lead, and the run log says so.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_workflow_the_form_s_lead_fires_rolls_back_alone() {
    behind_a_proxy();
    let _boot = forms_before_boot(&["rollback"]);
    request::<App, _, _>(|request, ctx| async move {
        let made = request
            .post("/api/workflows")
            .json(&json!({ "name": "Web leads", "trigger": "lead_created",
                           "actions": [
                               { "type": "create_task", "summary": "Call the web lead" },
                               { "type": "notify", "recipient_ref": a_user() },
                           ] }))
            .await;
        made.assert_status_ok();
        let workflow = made.json::<Value>()["pid"].as_str().unwrap().to_string();
        let (_recorder, _restore) = arrange(vec![form("rollback", "newsletter", None)]);
        let leads = count(
            contact_relationship_management::db::pool(&ctx),
            "SELECT count(*) AS n FROM leads",
        )
        .await;
        // Break the second action by taking its table away for the length of one request.
        sqlx::raw_sql("ALTER TABLE notifications RENAME TO notifications_away")
            .execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        let answer = submit!(
            request,
            "rollback",
            "203.0.113.77",
            json!({ "name": "Rolle Back", "email": "rolle@back.test" })
        );
        sqlx::raw_sql("ALTER TABLE notifications_away RENAME TO notifications")
            .execute(contact_relationship_management::db::pool(&ctx))
            .await
            .unwrap();
        assert_eq!(answer.status_code(), StatusCode::ACCEPTED);
        assert_eq!(
            count(
                contact_relationship_management::db::pool(&ctx),
                "SELECT count(*) AS n FROM leads"
            )
            .await,
            leads + 1
        );
        assert_eq!(
            count(
                contact_relationship_management::db::pool(&ctx),
                "SELECT count(*) AS n FROM activities WHERE kind = 'task' \
                 AND summary = 'Call the web lead'"
            )
            .await,
            0
        );
        let log: Vec<Value> = request
            .get(&format!("/api/workflows/{workflow}/runs"))
            .await
            .json();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0]["outcome"], "failed");
        assert_eq!(log[0]["steps"][0]["result"], "rolled_back");
        assert_eq!(log[0]["steps"][1]["result"], "failed");
    })
    .await;
}

/// Without a signed-link secret there is no confirmation link to send: the lead is still made, nothing
/// is mailed, and the "sent" mark that limits mail to a stranger is cleared so a later try can send.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_form_with_no_signing_secret_makes_the_lead_and_mails_nothing() {
    behind_a_proxy();
    let _boot = forms_before_boot(&["no-secret-form"]);
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = arrange(vec![form("no-secret-form", "newsletter", None)]);
        unsubscribe::install(None);
        let answer = submit!(
            request,
            "no-secret-form",
            "203.0.113.41",
            json!({ "name": "No Secret", "email": format!("no-secret-{}@example.test", uuid::Uuid::new_v4()) })
        );
        assert_eq!(answer.status_code(), StatusCode::ACCEPTED);
        assert!(recorder.sent().is_empty(), "no link, so no mail");
        let db = contact_relationship_management::db::pool(&ctx);
        assert_eq!(
            count(
                db,
                "SELECT count(*) AS n FROM form_submissions \
                 WHERE form = 'no-secret-form' AND confirmation_sent_at IS NULL"
            )
            .await,
            1,
            "the mark is cleared when nothing went out"
        );
    })
    .await;
}

/// A mail server that refuses the connection is a failed send: the visitor is still told it was
/// accepted, the lead exists, and the "sent" mark is cleared so the next submission can try again.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_mail_server_that_refuses_leaves_the_lead_and_clears_the_send_mark() {
    behind_a_proxy();
    let _boot = forms_before_boot(&["refused-form"]);
    request::<App, _, _>(|request, ctx| async move {
        let (_recorder, _restore) = arrange(vec![form("refused-form", "newsletter", None)]);
        // Port 1 on this machine: nothing listens, so the connection is refused at once.
        mail::set(Sender::Smtp(Box::new(
            mail::SmtpSender::new(
                "127.0.0.1",
                1,
                mail::Security::None,
                None,
                "crm@example.org",
                false,
            )
            .unwrap(),
        )));
        let answer = submit!(
            request,
            "refused-form",
            "203.0.113.42",
            json!({ "name": "Refused", "email": format!("refused-{}@example.test", uuid::Uuid::new_v4()) })
        );
        assert_eq!(answer.status_code(), StatusCode::ACCEPTED);
        let db = contact_relationship_management::db::pool(&ctx);
        assert_eq!(
            count(
                db,
                "SELECT count(*) AS n FROM form_submissions \
                 WHERE form = 'refused-form' AND confirmation_sent_at IS NULL"
            )
            .await,
            1,
            "a send that failed does not count against the hourly limit"
        );
    })
    .await;
}

/// A visitor who sends a form again while their contact is being erased waits for the erasure, and
/// the new submission goes to a new contact, as for anyone not on file: nothing is written to the
/// erased one (CRM-T409).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_form_sent_during_an_erasure_writes_nothing_to_the_erased_contact() {
    behind_a_proxy();
    let _boot = forms_before_boot(&["erase-race"]);
    request::<App, _, _>(|request, ctx| async move {
        let (_recorder, _restore) = arrange(vec![form("erase-race", "newsletter", None)]);
        let visitor = json!({ "name": "Ada Lovelace", "email": "ada@analytical.test" });
        assert_eq!(
            submit!(request, "erase-race", "203.0.113.21", visitor).status_code(),
            StatusCode::ACCEPTED
        );
        let db = contact_relationship_management::db::pool(&ctx);
        let first: (uuid::Uuid, String) =
            sqlx::query_as("SELECT pid, person_ref FROM contacts WHERE deleted_at IS NULL")
                .fetch_one(db)
                .await
                .unwrap();
        // The erasure runs on a second connection (the app's test pool has one), as the service's
        // does: lock the contact, replace its person reference, mark it deleted.
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        let mut erasure = other.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM contacts WHERE pid = $1 FOR UPDATE")
            .bind(first.0)
            .execute(&mut *erasure)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE contacts SET deleted_at = now(), person_ref = 'person:' || gen_random_uuid() \
             WHERE pid = $1",
        )
        .bind(first.0)
        .execute(&mut *erasure)
        .await
        .unwrap();
        let again = async { submit!(request, "erase-race", "203.0.113.22", visitor).status_code() };
        let commit = super::commit_once_blocked(&other, erasure);
        let (status, ()) = tokio::join!(again, commit);
        assert_eq!(status, StatusCode::ACCEPTED);
        let on_erased: i64 =
            sqlx::query_scalar("SELECT count(*) FROM form_submissions WHERE contact_pid = $1")
                .bind(first.0)
                .fetch_one(&other)
                .await
                .unwrap();
        assert_eq!(
            on_erased, 1,
            "only the first submission names the erased contact"
        );
        let fresh: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM contacts WHERE deleted_at IS NULL AND person_ref = $1",
        )
        .bind(&first.1)
        .fetch_one(&other)
        .await
        .unwrap();
        assert_eq!(fresh, 1, "the visitor is a new contact");
    })
    .await;
}

/// CRM-T426: a form sent with the address of someone who unsubscribed does not undo the withdrawal. The
/// confirmation is mailed, the withdrawal stays in force, and only the person's own confirmation
/// ends it.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_form_leaves_a_withdrawal_in_force_until_the_person_confirms() {
    behind_a_proxy();
    let _boot = forms_before_boot(&["returning"]);
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = arrange(vec![form("returning", "newsletter", None)]);
        let db = contact_relationship_management::db::pool(&ctx);
        let visitor = json!({ "name": "Ada Lovelace", "email": "ada@analytical.test" });
        let _ = submit!(request, "returning", "203.0.113.31", visitor);
        let pid: uuid::Uuid = sqlx::query_scalar("SELECT pid FROM contacts WHERE deleted_at IS NULL")
            .fetch_one(db)
            .await
            .unwrap();
        request
            .post(&path_of(&recorder.sent()[0].text))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/contacts/{pid}/consent"))
            .json(&json!({ "action": "withdrawn", "source": "phone", "purpose": "newsletter" }))
            .await
            .assert_status_ok();
        // The hour between two confirmations to one address has passed.
        sqlx::query("UPDATE form_submissions SET confirmation_sent_at = now() - interval '2 hours'")
            .execute(db)
            .await
            .unwrap();
        recorder.clear();

        let state = || async {
            sqlx::query_scalar::<_, String>(
                "SELECT state FROM contact_consents WHERE contact_pid = $1 AND purpose = 'newsletter'",
            )
            .bind(pid)
            .fetch_one(db)
            .await
            .unwrap()
        };
        let answer = submit!(request, "returning", "203.0.113.32", visitor);
        assert_eq!(answer.status_code(), StatusCode::ACCEPTED);
        assert_eq!(state().await, "withdrawn");
        let sent = recorder.sent();
        assert_eq!(sent.len(), 1, "the confirmation is mailed");
        request
            .post(&path_of(&sent[0].text))
            .await
            .assert_status_ok();
        assert_eq!(state().await, "granted");
    })
    .await;
}

/// `GET /forms/{slug}` returns the form's sensitive-concerns notice (custom or default) and
/// optional `https://` channel URL, enforces allowed origins when `Origin` is sent, and answers
/// `404` for an unknown slug (CRM-T321, CRM-R31).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_web_form_publishes_where_sensitive_concerns_go() {
    let _boot = forms_before_boot(&["general", "custom-notice"]);
    request::<App, _, _>(|request, _ctx| async move {
        let (_recorder, _restore) = arrange(vec![
            form("general", "marketing", None),
            WebForm {
                sensitive_concerns_notice: Some(
                    "Do not share clinical or confidential concerns here; use our dedicated desk."
                        .into(),
                ),
                sensitive_concerns_url: Some("https://care.example.org/confidential".into()),
                ..form("custom-notice", "newsletter", None)
            },
        ]);

        // Default notice when none is configured.
        let default_resp = request
            .get("/forms/general")
            .add_header("origin", ORIGIN)
            .await;
        assert_eq!(default_resp.status_code(), StatusCode::OK);
        assert_eq!(
            default_resp
                .header("access-control-allow-origin")
                .to_str()
                .unwrap(),
            ORIGIN
        );
        let default_json: Value = default_resp.json();
        assert_eq!(default_json["slug"], "general");
        assert_eq!(default_json["purpose"], "marketing");
        assert!(
            default_json["sensitive_concerns_notice"]
                .as_str()
                .unwrap()
                .contains("sensitive, clinical, or confidential")
        );
        assert!(default_json["sensitive_concerns_url"].is_null());

        // Custom deployer notice and HTTPS channel URL.
        let custom_resp = request.get("/forms/custom-notice").await;
        assert_eq!(custom_resp.status_code(), StatusCode::OK);
        let custom_json: Value = custom_resp.json();
        assert_eq!(
            custom_json["sensitive_concerns_notice"],
            "Do not share clinical or confidential concerns here; use our dedicated desk."
        );
        assert_eq!(
            custom_json["sensitive_concerns_url"],
            "https://care.example.org/confidential"
        );

        // Disallowed origin gets 403; unknown slug gets 404.
        assert_eq!(
            request
                .get("/forms/general")
                .add_header("origin", "https://evil.example")
                .await
                .status_code(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request.get("/forms/unknown").await.status_code(),
            StatusCode::NOT_FOUND
        );
    })
    .await;
}

/// CRM-T505: requests that would each make a contact for one person take turns, so there is one.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn simultaneous_requests_for_one_person_make_one_contact() {
    behind_a_proxy();
    let _boot = forms_before_boot(&["twice"]);
    request::<App, _, _>(|request, ctx| async move {
        let (_recorder, _restore) = arrange(vec![form("twice", "newsletter", None)]);
        let db = contact_relationship_management::db::pool(&ctx);
        let server = super::concurrent_server(&ctx).await;
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        drop(request);
        let person_of = async |email: &str| {
            contact_relationship_management::clients::resolve_person("Ada Lovelace", email)
                .await
                .unwrap()
        };
        let contacts_of = async |person: &str| -> i64 {
            sqlx::query_scalar(
                "SELECT count(*) FROM contacts WHERE deleted_at IS NULL AND person_ref = $1",
            )
            .bind(person)
            .fetch_one(db)
            .await
            .unwrap()
        };
        // The gate holds each request at the insert, so both have looked before either saves.
        for (round, client) in [
            ("form", "203.0.113.31"),
            ("api", "203.0.113.33"),
            ("import", "203.0.113.35"),
        ] {
            let email = format!("{round}@analytical.test");
            let person = person_of(&email).await;
            let visitor = json!({ "name": "Ada Lovelace", "email": email });
            let held = super::gate(&other, "contacts", "INSERT").await;
            let first = async {
                match round {
                    "api" => server
                        .post("/api/contacts")
                        .json(&json!({ "person_ref": person, "display_name": "Ada Lovelace" }))
                        .await
                        .status_code(),
                    "import" => server
                        .post("/api/contact-imports")
                        .json(&json!({
                            "csv": format!("Name,E-mail\nAda Lovelace,{email}\n"),
                            "mapping": { "display_name": "Name", "email": "E-mail" },
                            "source_note": "Show", "obtained_on": "2026-10-01",
                        }))
                        .await
                        .status_code(),
                    _ => submit!(server, "twice", client, visitor).status_code(),
                }
            };
            let second = async {
                waiting(&other, 1).await;
                submit!(server, "twice", "203.0.113.32", visitor).status_code()
            };
            let release = super::commit_once_n_blocked(&other, held, 2);
            let (first, second, ()) = tokio::join!(first, second, release);
            assert!(first.is_success(), "{round}: {first}");
            assert_eq!(second, StatusCode::ACCEPTED, "{round}");
            super::ungate(&other, "contacts").await;
            assert_eq!(contacts_of(&person).await, 1, "{round}");
        }
    })
    .await;
}

/// Until `n` sessions wait on a lock.
async fn waiting(pool: &sqlx::PgPool, n: i64) {
    crate::wait::until("a request waiting on a lock", || async {
        sqlx::query_scalar::<_, bool>(
            "SELECT count(*) >= $1 FROM pg_stat_activity \
             WHERE wait_event_type = 'Lock' AND datname = current_database()",
        )
        .bind(n)
        .fetch_one(pool)
        .await
        .unwrap()
    })
    .await;
}
