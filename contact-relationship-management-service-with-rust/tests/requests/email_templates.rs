//! Email templates with merge tokens (CRM-R36): the closed token set, the unsubscribe link every
//! body must carry, the synthetic preview, and campaigns and nurture steps that use a template.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use contact_relationship_management::mail::{self, Recorder, Sender};
use contact_relationship_management::unsubscribe::{self, Unsubscriber};
use serde_json::{Value, json};
use serial_test::serial;
use sqlx::Row as _;

use super::seed_contact;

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

fn template(name: &str) -> Value {
    json!({
        "name": name,
        "subject": "News for {{given_name}}",
        "body": "Hi {{given_name}} at {{account_name}},\n\nFrom {{rep_name}}.\n\nStop: {{unsubscribe_url}}",
        "fallbacks": { "account_name": "your team" },
    })
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_template_is_saved_checked_previewed_and_deleted() {
    request::<App, _, _>(|request, _ctx| async move {
        let created: Value = request
            .post("/api/email-templates")
            .json(&template("Autumn"))
            .await
            .json();
        let pid = created["pid"].as_str().unwrap().to_string();

        // A body without the unsubscribe link, an unknown token and an unclosed one are refused.
        for (field, body) in [
            ("body", "Buy now"),
            ("body", "Hi {{nickname}} {{unsubscribe_url}}"),
            ("body", "Hi {{given_name {{unsubscribe_url}}"),
        ] {
            let mut bad = template("Other");
            bad["body"] = json!(body);
            let response = request.post("/api/email-templates").json(&bad).await;
            response.assert_status_unprocessable_entity();
            assert!(response.text().contains(field), "{}", response.text());
        }
        // The subject cannot carry the link, and a fallback must be for a real token.
        let mut bad = template("Other");
        bad["subject"] = json!("{{unsubscribe_url}}");
        bad["fallbacks"] = json!({ "unsubscribe_url": "x", "colour": "red" });
        let response = request.post("/api/email-templates").json(&bad).await;
        response.assert_status_unprocessable_entity();
        let text = response.text();
        assert!(text.contains("fallbacks"), "{text}");

        // The name is unique whatever its case.
        request
            .post("/api/email-templates")
            .json(&template("AUTUMN"))
            .await
            .assert_status_unprocessable_entity();

        let listed: Vec<Value> = request.get("/api/email-templates").await.json();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["in_use"], 0);
        let one: Value = request
            .get(&format!("/api/email-templates/{pid}"))
            .await
            .json();
        assert_eq!(one["fallbacks"]["account_name"], "your team");

        let tokens: Vec<Value> = request.get("/api/email-templates/tokens").await.json();
        let names: Vec<&str> = tokens.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"given_name") && names.contains(&"unsubscribe_url"));
        let link = tokens
            .iter()
            .find(|t| t["name"] == "unsubscribe_url")
            .unwrap();
        assert_eq!(link["required"], true);
        assert!(link["fallback"].is_null());

        // A preview uses a made-up contact, escapes, and shows the fallbacks when asked.
        request
            .put("/api/settings/organization")
            .json(&json!({
                "time_zone":"UTC","fiscal_year_start_month":1,"sender_name":"<Team> & {{name}}"
            }))
            .await
            .assert_status_ok();
        let draft = json!({
            "subject": "Hi {{given_name}}",
            "body": "<b>{{account_name}}</b> by {{rep_name}}\n{{unsubscribe_url}}",
            "fallbacks": { "account_name": "<your team>" },
            "blank": ["account_name"],
        });
        let preview: Value = request
            .post("/api/email-templates/preview")
            .json(&draft)
            .await
            .json();
        assert_eq!(preview["subject"], "Hi Alex");
        assert!(
            preview["text"]
                .as_str()
                .unwrap()
                .ends_with("\n\n--\n<Team> & {{name}}")
        );
        assert!(
            preview["html"]
                .as_str()
                .unwrap()
                .ends_with("&lt;Team&gt; &amp; {{name}}")
        );
        assert!(
            preview["text"]
                .as_str()
                .unwrap()
                .starts_with("<b><your team></b> by Sam Rep")
        );
        let html = preview["html"].as_str().unwrap();
        assert!(
            html.starts_with("&lt;b&gt;&lt;your team&gt;&lt;/b&gt; by Sam Rep<br>"),
            "{html}"
        );
        assert_eq!(preview["fell_back"], json!(["account_name"]));
        assert_eq!(preview["problems"], json!([]));
        // A draft still missing its link previews, and says what would stop it being saved.
        let mut open = draft.clone();
        open["body"] = json!("No link yet");
        let preview: Value = request
            .post("/api/email-templates/preview")
            .json(&open)
            .await
            .json();
        assert!(
            preview["problems"][0]
                .as_str()
                .unwrap()
                .contains("unsubscribe_url")
        );
        // One that cannot be parsed has nothing to show.
        open["body"] = json!("{{nickname}}");
        request
            .post("/api/email-templates/preview")
            .json(&open)
            .await
            .assert_status_unprocessable_entity();

        // Replace, then delete (nothing uses it yet).
        let mut next = template("Autumn");
        next["subject"] = json!("Autumn, {{name}}");
        request
            .put(&format!("/api/email-templates/{pid}"))
            .json(&next)
            .await
            .assert_status_ok();
        request
            .delete(&format!("/api/email-templates/{pid}"))
            .await
            .assert_status_ok();
        request
            .get(&format!("/api/email-templates/{pid}"))
            .await
            .assert_status_not_found();
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_campaign_and_a_nurture_step_are_made_from_a_template() {
    request::<App, _, _>(|request, _ctx| async move {
        let (recorder, _restore) = recording();
        request.put("/api/settings/organization").json(&json!({
            "time_zone":"UTC", "fiscal_year_start_month":1, "sender_name":"Group {{name}}",
            "postal_address":"一丁目\n東京", "contact_link":"https://example.org/help"
        })).await.assert_status_ok();
        let footer = "\n\n--\nGroup {{name}}\n一丁目\n東京\nhttps://example.org/help";
        let ada = seed_contact!(&request, "Ada Lovelace").await;
        let detail: Value = request.get(&format!("/api/contacts/{ada}")).await.json();
        let person_ref = detail["contact"]["person_ref"].as_str().unwrap().to_string();
        contact_relationship_management::clients::prime_email(&person_ref, "ada@example.test");

        let made: Value = request
            .post("/api/email-templates")
            .json(&template("Autumn"))
            .await
            .json();
        let tpl = made["pid"].as_str().unwrap().to_string();

        // A template and its own subject or body together are refused, as is a missing template.
        let segment: Value = request
            .post("/api/segments")
            .json(&json!({ "name": "Everyone", "filter": {} }))
            .await
            .json();
        for extra in [json!({ "body": "x" }), json!({ "subject": "x" })] {
            let mut both = json!({ "name": "C", "currency": "JPY", "segment_pid": segment["pid"], "template_pid": tpl });
            both.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            request
                .post("/api/campaigns")
                .json(&both)
                .await
                .assert_status_unprocessable_entity();
        }
        request
            .post("/api/campaigns")
            .json(&json!({ "name": "C", "currency": "JPY", "template_pid": uuid::Uuid::new_v4() }))
            .await
            .assert_status_unprocessable_entity();

        let campaign: Value = request
            .post("/api/campaigns")
            .json(&json!({ "name": "Autumn news", "currency": "JPY", "segment_pid": segment["pid"], "template_pid": tpl }))
            .await
            .json();
        let campaign = campaign["pid"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/campaigns/{campaign}/status"))
            .json(&json!({ "to": "scheduled" }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .assert_status_ok();

        let sent = recorder.sent();
        assert_eq!(sent.len(), 1);
        let message = &sent[0];
        // No given name on file, so `given_name` falls back too: it is never the first word of
        // the display name (CRM-T169).
        assert_eq!(message.subject, "News for there");
        // No account or owner on this contact, so those fall back (the template's own, then the default).
        assert!(message.text.starts_with("Hi there at your team,\n\nFrom the team."), "{}", message.text);
        let link = message.unsubscribe_url.as_deref().expect("a link");
        assert_eq!(message.text.matches(link).count(), 1, "the template's link appears once");
        assert!(message.text.ends_with(footer));
        assert!(!message.text.contains("To stop receiving"));

        // A template in use cannot be deleted.
        let sequence: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Welcome", "steps": [{ "delay_hours": 0, "template_pid": tpl }] }))
            .await
            .json();
        let sequence = sequence["pid"].as_str().unwrap().to_string();
        let listed: Vec<Value> = request.get("/api/email-templates").await.json();
        assert_eq!(listed[0]["in_use"], 2);
        request
            .delete(&format!("/api/email-templates/{tpl}"))
            .await
            .assert_status(axum::http::StatusCode::CONFLICT);

        // The step is mailed from the template too, and a later edit reaches it.
        request
            .post(&format!("/api/nurture-sequences/{sequence}/enrollments"))
            .json(&json!({ "contact_pid": ada }))
            .await
            .assert_status_ok();
        let mut edited = template("Autumn");
        edited["subject"] = json!("Step for {{name}}");
        request
            .put(&format!("/api/email-templates/{tpl}"))
            .json(&edited)
            .await
            .assert_status_ok();
        recorder.clear();
        let swept: Value = request.post("/api/nurture/advance").await.json();
        assert_eq!(swept["sent"], 1, "{swept}");
        assert_eq!(recorder.sent()[0].subject, "Step for Ada Lovelace");
        assert!(recorder.sent()[0].text.ends_with(footer));
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_family_name_fills_its_token_is_never_guessed_and_is_erased() {
    request::<App, _, _>(|request, ctx| async move {
        let (recorder, _restore) = recording();
        let mut pids = Vec::new();
        // Wang Fang writes the family name first and has no parts on file (CRM-T169).
        for (name, family) in [("Ada Lovelace", Some("Lovelace")), ("Wang Fang", None)] {
            let mut body = json!({ "person_ref": super::a_person(), "display_name": name });
            if family.is_some() {
                body["given_name"] = json!("Addie");
            }
            if let Some(family) = family {
                body["family_name"] = json!(family);
            }
            let created: Value = request.post("/api/contacts").json(&body).await.json();
            let pid = created["pid"].as_str().unwrap().to_string();
            request
                .post(&format!("/api/contacts/{pid}/consent"))
                .json(&json!({ "action": "granted", "source": "web form" }))
                .await
                .assert_status_ok();
            let detail: Value = request.get(&format!("/api/contacts/{pid}")).await.json();
            assert_eq!(detail["contact"]["family_name"], json!(family));
            let person_ref = detail["contact"]["person_ref"].as_str().unwrap();
            contact_relationship_management::clients::prime_email(
                person_ref,
                &format!(
                    "{}@example.test",
                    name.split(' ').next().unwrap().to_lowercase()
                ),
            );
            pids.push(pid);
        }
        let made: Value = request
            .post("/api/email-templates")
            .json(
                &json!({ "name": "Formal", "subject": "Dear {{given_name}} {{family_name}}",
                           "body": "Dear {{family_name}}\n{{unsubscribe_url}}" }),
            )
            .await
            .json();
        let segment: Value = request
            .post("/api/segments")
            .json(&json!({ "name": "Everyone", "filter": {} }))
            .await
            .json();
        let campaign: Value = request
            .post("/api/campaigns")
            .json(
                &json!({ "name": "Formal", "currency": "JPY", "segment_pid": segment["pid"],
                           "template_pid": made["pid"] }),
            )
            .await
            .json();
        let campaign = campaign["pid"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/campaigns/{campaign}/status"))
            .json(&json!({ "to": "scheduled" }))
            .await
            .assert_status_ok();
        request
            .post(&format!("/api/campaigns/{campaign}/run"))
            .await
            .assert_status_ok();
        let mut subjects: Vec<String> = recorder.sent().iter().map(|m| m.subject.clone()).collect();
        subjects.sort();
        // Ada's given name on file is used. Wang Fang has none recorded: the given name is the
        // fallback, not "Wang", the first word of a family-name-first display name, and the
        // family name is not guessed either (CRM-T169).
        assert_eq!(subjects, ["Dear Addie Lovelace", "Dear there customer"]);

        // Erasure clears it.
        request
            .post(&format!("/api/contacts/{}/erase", pids[0]))
            .await
            .assert_status_ok();
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT given_name, family_name FROM contacts WHERE pid = '{}'",
            pids[0]
        )))
        .fetch_optional(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            row.try_get::<Option<String>, _>("given_name").unwrap(),
            None
        );
        assert_eq!(
            row.try_get::<Option<String>, _>("family_name").unwrap(),
            None
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn fallbacks_are_in_the_template_s_language() {
    request::<App, _, _>(|request, _ctx| async move {
        // The built-in fallbacks in the language asked for; none for a language without them.
        let tokens: Vec<Value> = request
            .get("/api/email-templates/tokens?language=de-AT")
            .await
            .json();
        let given = tokens.iter().find(|t| t["name"] == "given_name").unwrap();
        assert_eq!(given["fallback"], "zusammen");
        let tokens: Vec<Value> = request
            .get("/api/email-templates/tokens?language=tr")
            .await
            .json();
        assert!(tokens.iter().all(|t| t["fallback"].is_null()), "{tokens:?}");
        assert_eq!(
            request
                .get("/api/email-templates/tokens?language=english")
                .await
                .status_code(),
            422
        );

        // A preview in Chinese fills a blank token with the Chinese fallback.
        let shown: Value = request
            .post("/api/email-templates/preview")
            .json(&json!({ "subject": "{{given_name}}，{{account_name}}", "language": "zh-Hans",
                           "body": "{{unsubscribe_url}}", "blank": ["given_name", "account_name"] }))
            .await
            .json();
        assert_eq!(shown["subject"], "您好，贵机构", "{shown}");

        // Turkish has no built-in fallbacks: a template must give its own for each token used.
        let mut template = json!({ "name": "Turkish", "language": "tr",
            "subject": "{{given_name}} Bey", "body": "{{name}} Bey\n{{unsubscribe_url}}" });
        let refused = request.post("/api/email-templates").json(&template).await;
        assert_eq!(refused.status_code(), 422);
        let text = refused.text();
        assert!(text.contains("fallbacks/given_name") && text.contains("fallbacks/name"), "{text}");
        template["fallbacks"] = json!({ "given_name": "Müşteri", "name": "Müşteri" });
        let made: Value = request.post("/api/email-templates").json(&template).await.json();
        let one: Value = request
            .get(&format!("/api/email-templates/{}", made["pid"].as_str().unwrap()))
            .await
            .json();
        assert_eq!(one["language"], "tr");

        // A bad tag is refused; a template naming no language keeps English and says so.
        let bad = json!({ "name": "Bad", "language": "pt_BR", "subject": "s",
                          "body": "{{unsubscribe_url}}" });
        assert_eq!(
            request.post("/api/email-templates").json(&bad).await.status_code(),
            422
        );
        let plain: Value = request
            .post("/api/email-templates")
            .json(&json!({ "name": "Plain", "subject": "s", "body": "{{unsubscribe_url}}" }))
            .await
            .json();
        let plain: Value = request
            .get(&format!("/api/email-templates/{}", plain["pid"].as_str().unwrap()))
            .await
            .json();
        assert!(plain["language"].is_null());
    })
    .await;
}

/// A campaign that names a template while the template is being removed waits for the removal and is refused, rather
/// than naming a template that is gone (`template_pid` has no foreign key).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_campaign_cannot_name_a_template_being_removed() {
    request::<App, _, _>(|request, ctx| async move {
        let made = request
            .post("/api/email-templates")
            .json(&template("Going"))
            .await;
        made.assert_status_ok();
        let pid = made.json::<Value>()["pid"].as_str().unwrap().to_string();
        // The removal runs on a second connection (the app's test pool has one), as the service's
        // removal does: lock the row, find nothing using it, delete it; it commits a little later.
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        let mut removal = other.begin().await.unwrap();
        sqlx::query("DELETE FROM email_templates WHERE pid = $1::uuid")
            .bind(&pid)
            .execute(&mut *removal)
            .await
            .unwrap();
        let named = async {
            request
                .post("/api/campaigns")
                .json(&json!({ "name": "Late", "currency": "JPY", "template_pid": pid }))
                .await
                .status_code()
        };
        let commit = super::commit_once_blocked(&other, removal);
        let (status, ()) = tokio::join!(named, commit);
        assert_eq!(
            status, 422,
            "a record was made naming what was being removed"
        );
        let left: i64 =
            sqlx::query_scalar("SELECT count(*) FROM campaigns WHERE template_pid = $1::uuid")
                .bind(&pid)
                .fetch_one(&other)
                .await
                .unwrap();
        assert_eq!(left, 0, "nothing names what is gone");
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn audit_450_assigning_a_template_blocks_removal() {
    request::<App, _, _>(|request, ctx| async move {
        let other = sqlx::PgPool::connect(
            &std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone()),
        )
        .await
        .unwrap();
        for (name,statement) in [
            ("campaign", "INSERT INTO campaigns(pid,kind,name,status,currency,template_pid)
                           VALUES(gen_random_uuid(),'email','News','draft','GBP',$1::uuid)"),
            ("step", "INSERT INTO nurture_steps(pid,sequence_pid,position,delay_hours,template_ref,template_pid)
                      VALUES(gen_random_uuid(),gen_random_uuid(),1,0,'News',$1::uuid)")
        ] {
            let made:Value=request.post("/api/email-templates").json(&template(name)).await.json();
            let pid=made["pid"].as_str().unwrap();
            let mut txn=other.begin().await.unwrap();
            sqlx::query("SELECT pid FROM email_templates WHERE pid=$1::uuid FOR KEY SHARE")
                .bind(pid).fetch_one(&mut *txn).await.unwrap();
            sqlx::query(sqlx::AssertSqlSafe(statement)).bind(pid).execute(&mut *txn).await.unwrap();
            let path=format!("/api/email-templates/{pid}");
            let (removed,())=tokio::join!(request.delete(&path),super::commit_once_blocked(&other,txn));
            assert_eq!(removed.status_code(),409);
            request.get(&path).await.assert_status_ok();
        }
    })
    .await;
}
