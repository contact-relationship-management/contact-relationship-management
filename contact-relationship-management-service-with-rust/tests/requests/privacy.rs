//! Subject rights & retention round-trip (CRM-R20): the subject-access
//! export gathers the contact's footprint and names exclusions; erasure
//! is refused while a live engagement exists (an open deal, an open
//! ticket, or an active nurture enrolment) and anonymises once none
//! does; the retention report is horizon-floored and the sweep is
//! audited even when it deletes nothing.

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use serde_json::{Value, json};
use serial_test::serial;

use super::seed_contact;

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn subject_rights_round_trip() {
    request::<App, _, _>(|request, ctx| async move {
        // ── Subject access: gathers the footprint, names exclusions, audited.
        let contact_pid = seed_contact!(&request, "Dana Rivers").await;
        request
            .post("/api/activities")
            .json(
                &json!({ "subject_kind": "contact", "subject_pid": contact_pid,
                            "kind": "note", "summary": "Prefers afternoon calls" }),
            )
            .await
            .assert_status_ok();
        let export: Value = request
            .get(&format!("/api/contacts/{contact_pid}/subject-access"))
            .await
            .json();
        assert_eq!(export["contact"]["pid"], contact_pid);
        assert_eq!(export["consent_history"].as_array().unwrap().len(), 1);
        assert_eq!(export["activities"].as_array().unwrap().len(), 1);
        assert_ne!(export["exclusions"].as_array().unwrap().len(), 0);
        let audits: Value = request
            .get(&format!("/api/audits/{contact_pid}"))
            .await
            .json();
        assert!(
            audits
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["action"] == "subject_access_exported"),
            "the export itself is audited"
        );

        // ── Erasure refused while an open deal names it primary contact.
        let (pipeline_pid, stages) = super::seed_pipeline!(&request).await;
        let deal: Value = request
            .post("/api/deals")
            .json(&json!({ "name": "Renewal", "pipeline_pid": pipeline_pid,
                            "amount_minor": 250_000_i64, "currency": "GBP",
                            "primary_contact_pid": contact_pid }))
            .await
            .json();
        let deal_pid = deal["pid"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/contacts/{contact_pid}/erase"))
                .await
                .status_code(),
            422,
            "an open deal is a live engagement"
        );

        // ── Close the deal (Won, terminal); erasure still refused for an
        // open ticket.
        request
            .post(&format!("/api/deals/{deal_pid}/stage"))
            .json(&json!({ "stage_pid": stages[2] }))
            .await
            .assert_status_ok();
        let ticket: Value = request
            .post("/api/tickets")
            .json(&json!({ "contact_pid": contact_pid, "title": "Login issue",
                            "priority": "normal", "channel": "email" }))
            .await
            .json();
        let ticket_pid = ticket["pid"].as_str().unwrap().to_string();
        // A handover whose reason names the person: erasure scrubs it (CRM-T317).
        request
            .post(&format!("/api/tickets/{ticket_pid}/assign"))
            .json(&json!({ "assignee_ref": super::a_user(), "reason": "Dana Rivers asked for someone else" }))
            .await
            .assert_status_ok();
        // The event for the new ticket names it by pid; the title is free text and stays out of the envelope.
        let events: Vec<Value> = request.get("/api/events/recent").await.json();
        let opened = events
            .iter()
            .find(|e| e["kind"] == "ticket_opened" && e["pid"] == ticket_pid)
            .expect("the ticket_opened event");
        assert_eq!(opened["name"], "", "the ticket title is not in the event");
        // An activity on the ticket is keyed to the ticket's pid, and is still about this contact.
        request
            .post("/api/activities")
            .json(
                &json!({ "subject_kind": "ticket", "subject_pid": ticket_pid,
                            "kind": "note", "summary": "Dana Rivers cannot sign in" }),
            )
            .await
            .assert_status_ok();
        let export: Value = request
            .get(&format!("/api/contacts/{contact_pid}/subject-access"))
            .await
            .json();
        assert_eq!(
            export["activities"].as_array().unwrap().len(),
            2,
            "subject access includes the activity on the contact's ticket"
        );
        assert_eq!(
            request
                .post(&format!("/api/contacts/{contact_pid}/erase"))
                .await
                .status_code(),
            422,
            "an open ticket is a live engagement"
        );

        // ── Resolve + close the ticket; erasure still refused for an
        // active nurture enrolment.
        request
            .post(&format!("/api/tickets/{ticket_pid}/status"))
            .json(&json!({ "to": "resolved" }))
            .await
            .assert_status_ok();
        // Reopened once, so the export has a reopening to show.
        for to in ["open", "resolved"] {
            request
                .post(&format!("/api/tickets/{ticket_pid}/status"))
                .json(&json!({ "to": to }))
                .await
                .assert_status_ok();
        }
        request
            .post(&format!("/api/tickets/{ticket_pid}/status"))
            .json(&json!({ "to": "closed" }))
            .await
            .assert_status_ok();
        // The ticket's handover and its history are the subject's too (CRM-T317).
        let export: Value = request
            .get(&format!("/api/contacts/{contact_pid}/subject-access"))
            .await
            .json();
        let movements = export["ticket_movements"].as_array().expect("ticket_movements");
        assert_eq!(movements.len(), 1, "{export}");
        assert_eq!(movements[0]["ticket_pid"], ticket_pid);
        assert_eq!(movements[0]["reason"], "Dana Rivers asked for someone else");
        assert_eq!(movements[0]["via"], "person");
        let reopenings = export["ticket_reopenings"].as_array().expect("ticket_reopenings");
        assert_eq!(reopenings.len(), 1, "{export}");
        assert_eq!(reopenings[0]["ticket_pid"], ticket_pid);
        let sequence: Value = request
            .post("/api/nurture-sequences")
            .json(&json!({ "name": "Welcome",
                            "steps": [{ "delay_hours": 0, "template_ref": "welcome-1" }] }))
            .await
            .json();
        let sequence_pid = sequence["pid"].as_str().unwrap().to_string();
        request
            .post(&format!(
                "/api/nurture-sequences/{sequence_pid}/enrollments"
            ))
            .json(&json!({ "contact_pid": contact_pid }))
            .await
            .assert_status_ok();
        assert_eq!(
            request
                .post(&format!("/api/contacts/{contact_pid}/erase"))
                .await
                .status_code(),
            422,
            "an active nurture enrolment is a live engagement"
        );

        // A stored event about the contact carries its name as the label (the transport in tests is
        // memory, so the outbox row is written here as the outbox transport writes it).
        let pool = contact_relationship_management::db::pool(&ctx);
        sqlx::query(
            "INSERT INTO event_outbox (event_id, entity, entity_pid, kind, occurred_at, actor, \
             schema_version, payload) VALUES (gen_random_uuid(), 'contact', $1::uuid, 'created', now(), \
             NULL, 1, jsonb_build_object('entity', 'contact', 'kind', 'created', 'pid', $1, 'name', \
             'Dana Rivers'))",
        )
        .bind(&contact_pid)
        .execute(pool)
        .await
        .unwrap();
        // ── Withdraw consent (exits nurture per CRM-D6); now erasure
        // succeeds, and it anonymises the record and scrubs the linked
        // free text.
        request
            .post(&format!("/api/contacts/{contact_pid}/consent"))
            .json(&json!({ "action": "withdrawn", "source": "support call" }))
            .await
            .assert_status_ok();
        let erased: Value = request
            .post(&format!("/api/contacts/{contact_pid}/erase"))
            .await
            .json();
        assert_eq!(erased["erased"], contact_pid);
        assert!(erased["files_not_removed"].is_u64());
        assert_eq!(
            request
                .get(&format!("/api/contacts/{contact_pid}"))
                .await
                .status_code(),
            404,
            "the contact is soft-deleted"
        );
        let audits_after: Value = request
            .get(&format!("/api/audits/{contact_pid}"))
            .await
            .json();
        let erased_entry = audits_after
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["action"] == "erased")
            .expect("erased audit row")
            .clone();
        assert_eq!(
            erased_entry["snapshot"]["activity_summaries_scrubbed"], 2,
            "the contact's own note and the note on its ticket"
        );
        let ticket_after: Value = request
            .get(&format!("/api/tickets/{ticket_pid}"))
            .await
            .json();
        assert_eq!(
            ticket_after["ticket"]["title"], "[erased]",
            "the closed ticket's free-text title is scrubbed: {ticket_after}"
        );
        assert_eq!(erased_entry["snapshot"]["ticket_titles_scrubbed"], 1);
        assert_eq!(erased_entry["snapshot"]["ticket_movement_reasons_scrubbed"], 1);
        assert_eq!(erased_entry["snapshot"]["event_labels_scrubbed"], 1, "{erased_entry}");
        let label: String = sqlx::query_scalar(
            "SELECT payload->>'name' FROM event_outbox WHERE entity_pid = $1::uuid",
        )
        .bind(&contact_pid)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(label, "[erased]", "the stored event no longer names the person");
        assert_eq!(ticket_after["movements"][0]["reason"], "[erased]", "{ticket_after}");
        assert!(
            !ticket_after.to_string().contains("cannot sign in"),
            "the ticket activity's free text is gone: {ticket_after}"
        );
        // Every count is named for the statement that produced it; none is
        // another statement's number under the wrong label.
        for key in [
            "leads_scrubbed",
            "working_group_memberships_deleted",
            "notifications_deleted",
            "form_submissions_deleted",
            "external_links_deleted",
            "webhook_deliveries_cancelled",
            "merged_duplicates_scrubbed",
            "purposes_withdrawn",
            "link_tokens_deleted",
            "custom_field_values_deleted",
        ] {
            assert!(
                erased_entry["snapshot"][key].is_u64(),
                "the erase audit names {key}"
            );
        }
        assert_eq!(
            erased_entry["snapshot"]["merged_duplicates_scrubbed"], 0,
            "nothing was merged into this contact"
        );

        // ── Retention: the report discloses the (default, unfloored-by-env)
        // horizon and today's just-erased contact; a sweep against a
        // same-day estate deletes nothing and is still audited (never
        // silently a no-op).
        let report: Value = request.get("/api/retention").await.json();
        assert_eq!(
            report["horizon_days"], 365,
            "CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS unset in tests ⇒ default"
        );
        // Each horizon says whose its default is: none is any jurisdiction's (CRM-T165).
        let basis = report["horizon_basis"].as_array().expect("horizon_basis");
        let settings: Vec<&str> = basis.iter().filter_map(|b| b["setting"].as_str()).collect();
        assert_eq!(
            settings,
            [
                "CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS",
                "CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS",
                "CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS"
            ]
        );
        assert_eq!(basis[0]["days"], 365);
        assert_eq!(basis[0]["default_days"], 365);
        assert_eq!(basis[0]["floor_days"], 30);
        for entry in basis {
            assert_eq!(entry["set"], false, "{entry}");
            assert_eq!(entry["default_from"]["regime"], Value::Null, "{entry}");
            assert_eq!(entry["default_from"]["status"], "starting_point", "{entry}");
            assert_eq!(entry["days"], entry["default_days"], "{entry}");
        }
        let sweep: Value = request.post("/api/retention/sweep").await.json();
        assert_eq!(
            sweep["rows_deleted"], 0,
            "nothing is past a 365-day horizon yet"
        );
    })
    .await;
}

/// CRM-T362: A merged into B, then B into C. Erasing C reaches all three, however far back.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn erasure_reaches_contacts_merged_through_another_merge() {
    use sqlx::Row as _;

    request::<App, _, _>(|request, ctx| async move {
        let first = seed_contact!(&request, "Ada Quill").await;
        let second = seed_contact!(&request, "A. Quill").await;
        let third = seed_contact!(&request, "Ada Q.").await;
        let other = seed_contact!(&request, "Unrelated Person").await;
        request
            .post("/api/custom-fields")
            .json(
                &json!({ "entity": "contact", "key": "hobby", "label": "Hobby",
                           "kind": "text", "sensitivity": "personal" }),
            )
            .await
            .assert_status_ok();
        for pid in [&first, &other] {
            request
                .put(&format!("/api/contacts/{pid}/custom-fields"))
                .json(&json!({ "values": { "hobby": "sailing" } }))
                .await
                .assert_status_ok();
        }
        for (from, into) in [(&first, &second), (&second, &third)] {
            request
                .post(&format!("/api/contacts/{from}/merge"))
                .json(&json!({ "into_pid": into, "reason": "same person", "dry_run": false }))
                .await
                .assert_status_ok();
        }

        request
            .post(&format!("/api/contacts/{third}/erase"))
            .await
            .assert_status_ok();

        let pool = contact_relationship_management::db::pool(&ctx);
        let uuid = |pid: &str| pid.parse::<uuid::Uuid>().unwrap();
        for pid in [&first, &second, &third] {
            let row = sqlx::query("SELECT display_name, person_ref FROM contacts WHERE pid = $1")
                .bind(uuid(pid))
                .fetch_one(pool)
                .await
                .unwrap();
            assert_eq!(row.get::<String, _>("display_name"), "[erased]", "{pid}");
            assert_eq!(
                row.get::<String, _>("person_ref"),
                "person:00000000-0000-0000-0000-000000000000",
                "{pid}"
            );
        }
        let ledger = sqlx::query("SELECT merged_person_ref FROM contact_merges")
            .fetch_all(pool)
            .await
            .unwrap();
        assert_eq!(ledger.len(), 2);
        for row in ledger {
            assert_eq!(
                row.get::<String, _>("merged_person_ref"),
                "person:00000000-0000-0000-0000-000000000000"
            );
        }
        let values = sqlx::query("SELECT subject_pid FROM custom_field_values")
            .fetch_all(pool)
            .await
            .unwrap();
        let held: Vec<uuid::Uuid> = values.iter().map(|r| r.get("subject_pid")).collect();
        assert_eq!(
            held,
            [uuid(&other)],
            "only the unrelated contact keeps its value"
        );
        let kept: Value = request.get(&format!("/api/contacts/{other}")).await.json();
        assert_eq!(
            kept["contact"]["display_name"], "Unrelated Person",
            "{kept}"
        );

        // The first merge can no longer be undone.
        let unmerge = request
            .post(&format!("/api/contacts/{first}/unmerge"))
            .json(&json!({ "reason": "try", "dry_run": false }))
            .await;
        assert!(
            unmerge.status_code().is_client_error(),
            "{}",
            unmerge.text()
        );
    })
    .await;
}

/// CRM-T367: the audit row counts everything the erasure touched, deleted rows, lead activities and
/// merged duplicates' rows included.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_erasure_audit_counts_every_row_it_scrubbed() {
    request::<App, _, _>(|request, ctx| async move {
        let kept = seed_contact!(&request, "Ada Quill").await;
        let duplicate = seed_contact!(&request, "A. Quill").await;
        request
            .post(&format!("/api/contacts/{duplicate}/merge"))
            .json(&json!({ "into_pid": kept, "reason": "same person", "dry_run": false }))
            .await
            .assert_status_ok();
        let pool = contact_relationship_management::db::pool(&ctx);
        let uuid = |pid: &str| pid.parse::<uuid::Uuid>().unwrap();
        let lead = uuid::Uuid::new_v4();
        let gone_lead = uuid::Uuid::new_v4();
        // Rows as they could stand: written directly, since some cannot be made through the API.
        for (pid, deleted) in [(lead, false), (gone_lead, true)] {
            sqlx::query(
                "INSERT INTO leads (pid, source, contact_pid, display_name, status, deleted_at) \
                 VALUES ($1, 'web', $2, 'Ada Quill', 'new', CASE WHEN $3 THEN now() END)",
            )
            .bind(pid)
            .bind(uuid(&kept))
            .bind(deleted)
            .execute(pool)
            .await
            .unwrap();
        }
        for (kind, subject, deleted) in [
            ("contact", uuid(&kept), false),
            ("contact", uuid(&kept), true),
            ("lead", lead, false),
            ("lead", gone_lead, false),
        ] {
            sqlx::query(
                "INSERT INTO activities (pid, subject_kind, subject_pid, kind, occurred_at, \
                 summary, deleted_at) VALUES ($1, $2, $3, 'note', now(), 'Ada Quill rang', \
                 CASE WHEN $4 THEN now() END)",
            )
            .bind(uuid::Uuid::new_v4())
            .bind(kind)
            .bind(subject)
            .bind(deleted)
            .execute(pool)
            .await
            .unwrap();
        }
        let group = uuid::Uuid::new_v4();
        sqlx::query("INSERT INTO working_groups (pid, name) VALUES ($1, 'Pilot')")
            .bind(group)
            .execute(pool)
            .await
            .unwrap();
        for contact in [&kept, &duplicate] {
            sqlx::query(
                "INSERT INTO working_group_members (group_pid, contact_pid) VALUES ($1, $2)",
            )
            .bind(group)
            .bind(uuid(contact))
            .execute(pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO external_links (pid, subject_kind, subject_pid, system, url) \
                 VALUES ($1, 'contact', $2, 'other', 'https://example.org/ada')",
            )
            .bind(uuid::Uuid::new_v4())
            .bind(uuid(contact))
            .execute(pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO email_suppressions (contact_pid, reason) VALUES ($1, 'bounce_hard')",
        )
        .bind(uuid(&kept))
        .execute(pool)
        .await
        .unwrap();

        request
            .post(&format!("/api/contacts/{kept}/erase"))
            .await
            .assert_status_ok();

        let audits: Value = request.get(&format!("/api/audits/{kept}")).await.json();
        let counted = &audits
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["action"] == "erased")
            .expect("the erasure is audited")["snapshot"];
        for (key, expected) in [
            ("activity_summaries_scrubbed", 4),
            ("leads_scrubbed", 2),
            ("working_group_memberships_deleted", 2),
            ("external_links_deleted", 2),
            ("email_suppressions_deleted", 1),
            ("workflow_runs_deleted", 0),
        ] {
            assert_eq!(counted[key], expected, "{key}: {counted}");
        }
        let left: i64 = sqlx::query_scalar(
            "SELECT (SELECT COUNT(*) FROM activities WHERE summary <> '[erased]') \
             + (SELECT COUNT(*) FROM leads WHERE display_name <> '[erased]') \
             + (SELECT COUNT(*) FROM working_group_members) \
             + (SELECT COUNT(*) FROM external_links) \
             + (SELECT COUNT(*) FROM email_suppressions)",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(left, 0);
    })
    .await;
}

/// CRM-T376: the export of C covers what stayed on A after A was merged into B and B into C.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_export_follows_merges_of_merges() {
    request::<App, _, _>(|request, ctx| async move {
        let first = seed_contact!(&request, "Ada Quill").await;
        let second = seed_contact!(&request, "A. Quill").await;
        let third = seed_contact!(&request, "Ada Q.").await;
        let other = seed_contact!(&request, "Unrelated Person").await;
        request
            .post("/api/custom-fields")
            .json(
                &json!({ "entity": "contact", "key": "hobby", "label": "Hobby",
                           "kind": "text", "sensitivity": "personal" }),
            )
            .await
            .assert_status_ok();
        let pool = contact_relationship_management::db::pool(&ctx);
        for (pid, hobby, tag) in [(&first, "sailing", "kept"), (&other, "chess", "not-theirs")] {
            request
                .put(&format!("/api/contacts/{pid}/custom-fields"))
                .json(&json!({ "values": { "hobby": hobby } }))
                .await
                .assert_status_ok();
            request
                .put(&format!("/api/contacts/{pid}/tags"))
                .json(&json!({ "tags": [tag] }))
                .await
                .assert_status_ok();
            // The row alone: the export reads no file.
            sqlx::query(
                "INSERT INTO attachments (pid, subject_kind, subject_pid, name, content_type, \
                 size_bytes, sha256) VALUES ($1, 'contact', $2, $3, 'text/plain', 1, 'x')",
            )
            .bind(uuid::Uuid::new_v4())
            .bind(pid.parse::<uuid::Uuid>().unwrap())
            .bind(format!("{tag}.txt"))
            .execute(pool)
            .await
            .unwrap();
        }
        for (from, into) in [(&first, &second), (&second, &third)] {
            request
                .post(&format!("/api/contacts/{from}/merge"))
                .json(&json!({ "into_pid": into, "reason": "same person", "dry_run": false }))
                .await
                .assert_status_ok();
        }

        let export: Value = request
            .get(&format!("/api/contacts/{third}/subject-access"))
            .await
            .json();
        let fields = export["custom_fields"].as_array().unwrap();
        assert_eq!(fields.len(), 1, "{export}");
        assert_eq!(fields[0]["value"], "sailing", "{export}");
        assert_eq!(export["tags"], json!(["kept"]), "{export}");
        let files = export["attachments"].as_array().unwrap();
        assert_eq!(files.len(), 1, "{export}");
        assert_eq!(files[0]["name"], "kept.txt", "{export}");
    })
    .await;
}

/// CRM-T382: what erasure deletes or scrubs, the export shows, wherever in the merge chain it sits.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_export_has_what_the_erasure_deletes() {
    request::<App, _, _>(|request, ctx| async move {
        let merged = seed_contact!(&request, "Ada Quill").await;
        let kept = seed_contact!(&request, "Ada Q.").await;
        let other = seed_contact!(&request, "Unrelated Person").await;
        request
            .post("/api/custom-fields")
            .json(
                &json!({ "entity": "lead", "key": "nickname", "label": "Nickname",
                           "kind": "text", "sensitivity": "personal" }),
            )
            .await
            .assert_status_ok();
        let pool = contact_relationship_management::db::pool(&ctx);
        let uuid = |pid: &str| pid.parse::<uuid::Uuid>().unwrap();
        let mut leads = Vec::new();
        // Rows written directly: several are made only by other services or background work.
        for (contact, mark) in [(&merged, "theirs"), (&other, "someone-else")] {
            let lead = uuid::Uuid::new_v4();
            leads.push(lead);
            for sql in [
                "INSERT INTO leads (pid, source, contact_pid, display_name, status) \
                 VALUES ($2, 'web', $1, $3, 'new')",
                "INSERT INTO activities (pid, subject_kind, subject_pid, kind, occurred_at, \
                 summary) VALUES (gen_random_uuid(), 'lead', $2, 'note', now(), $3)",
                "INSERT INTO form_submissions (pid, form, contact_pid, lead_pid, purpose) \
                 VALUES (gen_random_uuid(), $3, $1, $2, 'marketing')",
                "INSERT INTO contact_employments (contact_pid, person_ref, organization_ref, \
                 since, source_event_id) SELECT pid, person_ref, 'organization:' || $3, \
                 current_date, $2::text FROM contacts WHERE pid = $1",
                "INSERT INTO employment_last_events (person_ref, organization_ref, kind, \
                 occurred_at, effective_on, event_id) SELECT person_ref, 'organization:' || $3, \
                 'hired', now(), current_date, $2::text FROM contacts WHERE pid = $1",
                "INSERT INTO notifications (pid, recipient_ref, kind, subject_kind, subject_pid, \
                 source_pid, source_key) VALUES (gen_random_uuid(), 'person:rep', $3, 'contact', \
                 $1, $2, $3)",
                "INSERT INTO workflow_runs (pid, workflow_pid, workflow_name, trigger, \
                 subject_kind, subject_pid, depth, outcome, reason) VALUES (gen_random_uuid(), \
                 $2, $3, 'contact.updated', 'contact', $1, 0, 'ran', '')",
                "INSERT INTO email_suppressions (contact_pid, reason) \
                 SELECT $1, 'bounce_hard' WHERE $2::uuid IS NOT NULL AND $3::text IS NOT NULL",
            ] {
                sqlx::query(sql)
                    .bind(uuid(contact))
                    .bind(lead)
                    .bind(mark)
                    .execute(pool)
                    .await
                    .unwrap_or_else(|e| panic!("{sql}: {e}"));
            }
            request
                .put(&format!("/api/leads/{lead}/custom-fields"))
                .json(&json!({ "values": { "nickname": mark } }))
                .await
                .assert_status_ok();
        }
        request
            .post(&format!("/api/contacts/{merged}/merge"))
            .json(&json!({ "into_pid": kept, "reason": "same person", "dry_run": false }))
            .await
            .assert_status_ok();

        let export: Value = request
            .get(&format!("/api/contacts/{kept}/subject-access"))
            .await
            .json();
        let listed = |key: &str| export[key].as_array().cloned().unwrap_or_default();
        for key in [
            "merged_contacts",
            "form_submissions",
            "employments",
            "employment_last_events",
            "notifications",
            "workflow_runs",
            "email_suppressions",
        ] {
            assert!(!listed(key).is_empty(), "{key}: {export}");
        }
        assert_eq!(listed("merged_contacts")[0]["pid"], merged.as_str());
        assert_eq!(listed("activities").len(), 1, "{export}");
        assert_eq!(listed("custom_fields")[0]["value"], "theirs", "{export}");
        assert!(!export.to_string().contains("someone-else"), "{export}");
    })
    .await;
}

/// CRM-T377: what an earlier erasure left on a duplicate of a duplicate is found, listed without
/// a change, and scrubbed only when asked.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_missed_erasure_is_listed_and_then_repaired() {
    use contact_relationship_management::controllers::privacy::repair_missed_erasures;

    // A repair cannot know what the person had chosen, so it keeps no fingerprint (CRM-T379).
    let _scope = crate::scoped_auth::scoped(|s| s.do_not_contact_key = Some("k".repeat(32)));

    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let mut pids = Vec::new();
        for name in ["Ada Missed", "Ada Middle", "Ada Erased", "Bystander"] {
            let pid = seed_contact!(&request, name).await;
            pids.push(pid.parse::<uuid::Uuid>().unwrap());
        }
        let [missed, middle, erased, bystander] = pids[..] else {
            panic!("four contacts")
        };
        // As an earlier erasure left them: the erased contact and its direct duplicate scrubbed,
        // the duplicate of the duplicate not.
        for sql in [
            "UPDATE contacts SET merged_into_pid = $2, deleted_at = now() WHERE pid = $1",
            "UPDATE contacts SET merged_into_pid = $3, deleted_at = now(), display_name = '[erased]', \
             person_ref = 'person:00000000-0000-0000-0000-000000000000' \
             WHERE pid = $2 AND $1::uuid IS NOT NULL",
            "UPDATE contacts SET deleted_at = now(), display_name = '[erased]', \
             marketing_consent = 'withdrawn', \
             person_ref = 'person:00000000-0000-0000-0000-000000000000' \
             WHERE pid = $3 AND $1::uuid IS NOT NULL AND $2::uuid IS NOT NULL",
        ] {
            sqlx::query(sql)
                .bind(missed)
                .bind(middle)
                .bind(erased)
                .execute(pool)
                .await
                .unwrap();
        }
        let name = |pid: uuid::Uuid| async move {
            sqlx::query_scalar::<_, String>("SELECT display_name FROM contacts WHERE pid = $1")
                .bind(pid)
                .fetch_one(pool)
                .await
                .unwrap()
        };

        let listed = repair_missed_erasures(pool, false, None).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!((listed[0].erased, listed[0].contacts), (erased, 1));
        assert_eq!(name(missed).await, "Ada Missed", "a listing changes nothing");

        let repaired = repair_missed_erasures(pool, true, None).await.unwrap();
        assert_eq!(repaired.len(), 1);
        assert_eq!(name(missed).await, "[erased]");
        assert_eq!(name(bystander).await, "Bystander");
        let audited: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM audit_logs WHERE entity_pid = $1 AND action = 'erasure_repaired'",
        )
        .bind(erased)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(audited, 1);
        let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM do_not_contact_fingerprints")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(kept, 0);
        assert!(repair_missed_erasures(pool, true, None).await.unwrap().is_empty());
    })
    .await;
}

/// An activity logged on a contact while the contact is being erased waits for the erasure and is
/// refused, so nothing the erasure has already scrubbed is written back afterwards.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_activity_logged_during_an_erasure_is_not_kept() {
    request::<App, _, _>(|request, ctx| async move {
        let contact = seed_contact!(&request, "Erased Meanwhile").await;
        // The erasure runs on a second connection (the app's test pool has one), as the service's
        // does: lock the contact, scrub it, mark it deleted; it commits a little later.
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        let mut erasure = other.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM contacts WHERE pid = $1::uuid FOR UPDATE")
            .bind(&contact)
            .execute(&mut *erasure)
            .await
            .unwrap();
        sqlx::query("UPDATE contacts SET deleted_at = now() WHERE pid = $1::uuid")
            .bind(&contact)
            .execute(&mut *erasure)
            .await
            .unwrap();
        let logged = async {
            request
                .post("/api/activities")
                .json(&json!({ "subject_kind": "contact", "subject_pid": contact,
                               "kind": "note", "summary": "Said something private" }))
                .await
                .status_code()
        };
        let commit = super::commit_once_blocked(&other, erasure);
        let (status, ()) = tokio::join!(logged, commit);
        assert_eq!(status, 404, "the activity was written after the erasure");
        let kept: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM activities WHERE subject_kind = 'contact' AND subject_pid = $1::uuid",
        )
        .bind(&contact)
        .fetch_one(&other)
        .await
        .unwrap();
        assert_eq!(kept, 0, "an activity was kept on the erased contact");
    })
    .await;
}

/// Begin an erasure of `contact` on a second connection (the app's test pool has one), as the
/// service's does: lock the contact and mark it deleted. The caller commits it.
async fn begin_erasure(
    uri: &str,
    contact: &str,
) -> (sqlx::PgPool, sqlx::Transaction<'static, sqlx::Postgres>) {
    let other = sqlx::PgPool::connect(uri).await.unwrap();
    let mut erasure = other.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM contacts WHERE pid = $1::uuid FOR UPDATE")
        .bind(contact)
        .execute(&mut *erasure)
        .await
        .unwrap();
    sqlx::query("UPDATE contacts SET deleted_at = now() WHERE pid = $1::uuid")
        .bind(contact)
        .execute(&mut *erasure)
        .await
        .unwrap();
    (other, erasure)
}

/// Tags and custom field values set on a contact while it is being erased wait for the erasure
/// and are refused, so neither is kept on the erased contact (CRM-T409).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn tags_and_custom_fields_set_during_an_erasure_are_not_kept() {
    request::<App, _, _>(|request, ctx| async move {
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        request
            .post("/api/custom-fields")
            .json(
                &json!({ "entity": "contact", "key": "diagnosis", "label": "Diagnosis",
                           "kind": "text", "sensitivity": "personal", "choices": [] }),
            )
            .await
            .assert_status_ok();
        for (what, path, body, kept_sql) in [
            (
                "tags",
                "tags",
                json!({ "tags": ["Private label"] }),
                "SELECT count(*) FROM taggings WHERE subject_pid = $1::uuid",
            ),
            (
                "custom field values",
                "custom-fields",
                json!({ "values": { "diagnosis": "Something private" } }),
                "SELECT count(*) FROM custom_field_values WHERE subject_pid = $1::uuid",
            ),
        ] {
            let contact = seed_contact!(&request, "Erased Meanwhile").await;
            let (other, erasure) = begin_erasure(&uri, &contact).await;
            let write = async {
                request
                    .put(&format!("/api/contacts/{contact}/{path}"))
                    .json(&body)
                    .await
                    .status_code()
            };
            let commit = super::commit_once_blocked(&other, erasure);
            let (status, ()) = tokio::join!(write, commit);
            assert_eq!(status, 404, "{what} were written after the erasure");
            let kept: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(kept_sql))
                .bind(&contact)
                .fetch_one(&other)
                .await
                .unwrap();
            assert_eq!(kept, 0, "{what} were kept on the erased contact");
        }
    })
    .await;
}

/// A deal or a ticket opened on a contact while the contact is being erased waits for the erasure
/// and is refused: the erasure, which is refused while one is open, could not have seen it
/// (CRM-T409). A deal naming no contact that exists is refused too.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_deal_or_ticket_opened_during_an_erasure_is_refused() {
    request::<App, _, _>(|request, ctx| async move {
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let (pipeline_pid, _stages) = super::seed_pipeline!(&request).await;
        let nobody = request
            .post("/api/deals")
            .json(
                &json!({ "name": "Nobody", "pipeline_pid": pipeline_pid, "amount_minor": 1,
                           "currency": "GBP", "primary_contact_pid": uuid::Uuid::new_v4() }),
            )
            .await;
        assert_eq!(nobody.status_code(), 404, "a deal naming no contact");
        for (what, path, kept_sql) in [
            (
                "deal",
                "/api/deals",
                "SELECT count(*) FROM deals WHERE primary_contact_pid = $1::uuid",
            ),
            (
                "ticket",
                "/api/tickets",
                "SELECT count(*) FROM tickets WHERE contact_pid = $1::uuid",
            ),
        ] {
            let contact = seed_contact!(&request, "Erased Meanwhile").await;
            let body = if what == "deal" {
                json!({ "name": "Renewal", "pipeline_pid": pipeline_pid, "amount_minor": 1,
                        "currency": "GBP", "primary_contact_pid": contact })
            } else {
                json!({ "contact_pid": contact, "title": "Help", "priority": "normal",
                        "channel": "email" })
            };
            let (other, erasure) = begin_erasure(&uri, &contact).await;
            let write = async { request.post(path).json(&body).await.status_code() };
            let commit = super::commit_once_blocked(&other, erasure);
            let (status, ()) = tokio::join!(write, commit);
            assert_eq!(status, 404, "the {what} was opened after the erasure");
            let kept: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(kept_sql))
                .bind(&contact)
                .fetch_one(&other)
                .await
                .unwrap();
            assert_eq!(kept, 0, "a {what} was kept on the erased contact");
        }
    })
    .await;
}

/// An external link or a working-group membership added for a contact while the contact is being
/// erased waits for the erasure and is refused, so neither outlives it (CRM-T409).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_link_or_membership_added_during_an_erasure_is_not_kept() {
    request::<App, _, _>(|request, ctx| async move {
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let group: Value = request
            .post("/api/groups")
            .json(&json!({ "name": "Advisory board" }))
            .await
            .json();
        let group = group["pid"].as_str().unwrap().to_string();
        for what in ["link", "membership"] {
            let contact = seed_contact!(&request, "Erased Meanwhile").await;
            let (path, body, kept_sql) = if what == "link" {
                (
                    format!("/api/contacts/{contact}/external-links"),
                    json!({ "system": "hubspot",
                            "url": "https://app.hubspot.com/contacts/1/record/0-1/2" }),
                    "SELECT count(*) FROM external_links WHERE subject_pid = $1::uuid",
                )
            } else {
                (
                    format!("/api/groups/{group}/members"),
                    json!({ "contact_pid": contact }),
                    "SELECT count(*) FROM working_group_members WHERE contact_pid = $1::uuid",
                )
            };
            let (other, erasure) = begin_erasure(&uri, &contact).await;
            let write = async { request.post(&path).json(&body).await.status_code() };
            let commit = super::commit_once_blocked(&other, erasure);
            let (status, ()) = tokio::join!(write, commit);
            assert_eq!(status, 404, "the {what} was added after the erasure");
            let kept: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(kept_sql))
                .bind(&contact)
                .fetch_one(&other)
                .await
                .unwrap();
            assert_eq!(kept, 0, "a {what} was kept on the erased contact");
        }
    })
    .await;
}

/// A lead made from a contact while the contact is being erased waits for the erasure and is
/// refused, so the erasure, which scrubs the contact's leads, does not miss it (CRM-T409).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_lead_made_from_a_contact_during_an_erasure_is_refused() {
    request::<App, _, _>(|request, ctx| async move {
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let contact = seed_contact!(&request, "Erased Meanwhile").await;
        let (other, erasure) = begin_erasure(&uri, &contact).await;
        let write = async {
            request
                .post("/api/leads")
                .json(
                    &json!({ "display_name": "Erased Meanwhile", "source": "web",
                               "contact_pid": contact }),
                )
                .await
                .status_code()
        };
        let commit = super::commit_once_blocked(&other, erasure);
        let (status, ()) = tokio::join!(write, commit);
        assert_eq!(status, 404, "the lead was made after the erasure");
        let kept: i64 =
            sqlx::query_scalar("SELECT count(*) FROM leads WHERE contact_pid = $1::uuid")
                .bind(&contact)
                .fetch_one(&other)
                .await
                .unwrap();
        assert_eq!(kept, 0, "a lead was kept on the erased contact");
    })
    .await;
}

/// What is kept on a contact that a merge does not move to the survivor, one row in each place, and
/// the last hire told of `person`. The tag's name is returned.
async fn hold_records(pool: &sqlx::PgPool, contact: &str, person: &str) -> String {
    let tag = format!("tag {contact}");
    for sql in [
        "INSERT INTO attachments (pid, subject_kind, subject_pid, name, content_type, size_bytes, \
         sha256) VALUES (gen_random_uuid(), 'contact', $1::uuid, 'cv.pdf', 'application/pdf', 1, 'x')",
        "INSERT INTO custom_field_defs (pid, entity, key, label, kind, sensitivity) \
         SELECT gen_random_uuid(), 'contact', 'swept_note', 'Note', 'text', 'personal' \
         WHERE $1 <> '' ON CONFLICT DO NOTHING",
        "INSERT INTO custom_field_values (field_pid, subject_pid, value) \
         SELECT pid, $1::uuid, 'left-handed' FROM custom_field_defs WHERE key = 'swept_note'",
        "INSERT INTO tags (pid, name) VALUES (gen_random_uuid(), 'tag ' || $1)",
        "INSERT INTO taggings (tag_pid, subject_kind, subject_pid) \
         SELECT pid, 'contact', $1::uuid FROM tags WHERE name = 'tag ' || $1",
        "INSERT INTO form_submissions (pid, form, contact_pid, lead_pid, purpose) \
         VALUES (gen_random_uuid(), 'newsletter', $1::uuid, gen_random_uuid(), 'marketing')",
        "INSERT INTO contact_employments (contact_pid, person_ref, organization_ref, since, \
         source_event_id) VALUES ($1::uuid, 'person:kept', 'organization:o', '2026-01-01', 'e-' || $1)",
    ] {
        sqlx::query(sql).bind(contact).execute(pool).await.unwrap();
    }
    sqlx::query(
        "INSERT INTO employment_last_events (person_ref, organization_ref, kind, occurred_at, \
         effective_on, event_id) VALUES ($1, 'organization:o', 'hired', now(), '2026-01-01', 'e')",
    )
    .bind(person)
    .execute(pool)
    .await
    .unwrap();
    tag
}

/// How many rows [`hold_records`] made for `contact` and `person` are left.
async fn records_left(pool: &sqlx::PgPool, contact: &str, person: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM attachments WHERE subject_pid = $1::uuid) \
         + (SELECT count(*) FROM custom_field_values WHERE subject_pid = $1::uuid) \
         + (SELECT count(*) FROM taggings WHERE subject_pid = $1::uuid) \
         + (SELECT count(*) FROM form_submissions WHERE contact_pid = $1::uuid) \
         + (SELECT count(*) FROM contact_employments WHERE contact_pid = $1::uuid) \
         + (SELECT count(*) FROM employment_last_events WHERE person_ref = $2)",
    )
    .bind(contact)
    .bind(person)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Assert that the export of a survivor lists what [`hold_records`] kept on a duplicate of it.
fn assert_exported(export: &Value, tag: &str) {
    assert_eq!(export["attachments"][0]["name"], "cv.pdf", "{export}");
    assert_eq!(
        export["custom_fields"][0]["value"], "left-handed",
        "{export}"
    );
    assert_eq!(export["tags"], json!([tag]), "{export}");
    assert_eq!(
        export["form_submissions"][0]["form"], "newsletter",
        "{export}"
    );
    assert_eq!(
        export["employments"].as_array().unwrap().len(),
        1,
        "{export}"
    );
    assert_eq!(
        export["employment_last_events"].as_array().unwrap().len(),
        1,
        "{export}"
    );
}

/// The person reference of the contact `pid`.
async fn person_of(pool: &sqlx::PgPool, pid: &str) -> String {
    sqlx::query_scalar("SELECT person_ref FROM contacts WHERE pid = $1::uuid")
        .bind(pid)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// CRM-T427: the sweep takes a merged duplicate's identity but keeps the row that says whose it was,
/// so the survivor's export still lists what the duplicate held and its erasure still deletes it.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_swept_duplicate_is_still_exported_and_erased_with_its_survivor() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let first = seed_contact!(&request, "Ada Quill").await;
        let second = seed_contact!(&request, "A. Quill").await;
        let kept = seed_contact!(&request, "Ada Q.").await;
        let person = person_of(pool, &first).await;
        let tag = hold_records(pool, &first, &person).await;
        for (merged, into) in [(&first, &second), (&second, &kept)] {
            request
                .post(&format!("/api/contacts/{merged}/merge"))
                .json(&json!({ "into_pid": into, "reason": "same person", "dry_run": false }))
                .await
                .assert_status_ok();
        }
        sqlx::query("UPDATE contacts SET deleted_at = now() - interval '400 days' WHERE deleted_at IS NOT NULL")
            .execute(pool)
            .await
            .unwrap();

        let report: Value = request.get("/api/retention").await.json();
        assert_eq!(report["merged_contacts_past_horizon"], 2, "{report}");
        assert_eq!(report["soft_deleted_past_horizon"], json!({}), "{report}");
        let sweep: Value = request.post("/api/retention/sweep").await.json();
        assert_eq!(sweep["merged_contacts_scrubbed"], 2, "{sweep}");
        assert_eq!(sweep["rows_deleted"], 0, "{sweep}");
        let named: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM contacts WHERE display_name LIKE '%Quill' OR person_ref = $1",
        )
        .bind(&person)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(named, 0, "the sweep left a merged contact's identity");
        // Once swept they are not counted again, and the merge cannot be undone.
        let again: Value = request.post("/api/retention/sweep").await.json();
        assert_eq!(again["merged_contacts_scrubbed"], 0, "{again}");
        request
            .post(&format!("/api/contacts/{second}/unmerge"))
            .json(&json!({ "reason": "try", "dry_run": false }))
            .await
            .assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);

        let export: Value = request
            .get(&format!("/api/contacts/{kept}/subject-access"))
            .await
            .json();
        assert_exported(&export, &tag);
        request
            .post(&format!("/api/contacts/{kept}/erase"))
            .await
            .assert_status_ok();
        assert_eq!(records_left(pool, &first, &person).await, 0);

        // When the survivor's own row goes, the rows that pointed at it go with it.
        sqlx::query("UPDATE contacts SET deleted_at = now() - interval '400 days'")
            .execute(pool)
            .await
            .unwrap();
        let last: Value = request.post("/api/retention/sweep").await.json();
        assert_eq!(last["deleted"]["contacts"], 3, "{last}");
    })
    .await;
}

/// CRM-T427: a sweep made before this deleted the merged duplicate's row. The merge ledger still says
/// whose it was, so the export and the erasure go by that too.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_duplicate_an_earlier_sweep_deleted_is_exported_and_erased() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let merged = seed_contact!(&request, "A. Quill").await;
        let kept = seed_contact!(&request, "Ada Quill").await;
        let person = person_of(pool, &merged).await;
        let tag = hold_records(pool, &merged, &person).await;
        request
            .post(&format!("/api/contacts/{merged}/merge"))
            .json(&json!({ "into_pid": kept, "reason": "same person", "dry_run": false }))
            .await
            .assert_status_ok();
        sqlx::query("DELETE FROM contacts WHERE pid = $1::uuid")
            .bind(&merged)
            .execute(pool)
            .await
            .unwrap();
        let export: Value = request
            .get(&format!("/api/contacts/{kept}/subject-access"))
            .await
            .json();
        assert_exported(&export, &tag);
        request
            .post(&format!("/api/contacts/{kept}/erase"))
            .await
            .assert_status_ok();
        assert_eq!(records_left(pool, &merged, &person).await, 0);
    })
    .await;
}

/// CRM-T427: an erasure made after such a sweep missed what the duplicate held. The repair task finds
/// it, also when the erased survivor's own row has been swept since.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn an_erasure_that_missed_a_swept_duplicate_is_repaired() {
    use contact_relationship_management::controllers::privacy::repair_missed_erasures;

    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let mut held = Vec::new();
        for survivor_swept in [false, true] {
            let merged = seed_contact!(&request, "A. Quill").await;
            let kept = seed_contact!(&request, "Ada Quill").await;
            request
                .post(&format!("/api/contacts/{merged}/merge"))
                .json(&json!({ "into_pid": kept, "reason": "same person", "dry_run": false }))
                .await
                .assert_status_ok();
            request
                .post(&format!("/api/contacts/{kept}/erase"))
                .await
                .assert_status_ok();
            let person = format!("person:of-{merged}");
            hold_records(pool, &merged, &person).await;
            sqlx::query("DELETE FROM contacts WHERE pid = $1::uuid OR ($3 AND pid = $2::uuid)")
                .bind(&merged)
                .bind(&kept)
                .bind(survivor_swept)
                .execute(pool)
                .await
                .unwrap();
            held.push((merged, person));
        }
        assert_eq!(
            repair_missed_erasures(pool, false, None)
                .await
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            records_left(pool, &held[0].0, "").await,
            5,
            "a listing changes nothing"
        );
        assert_eq!(
            repair_missed_erasures(pool, true, None)
                .await
                .unwrap()
                .len(),
            2
        );
        for (merged, _) in &held {
            assert_eq!(records_left(pool, merged, "").await, 0);
        }
        assert!(
            repair_missed_erasures(pool, true, None)
                .await
                .unwrap()
                .is_empty()
        );
    })
    .await;
}

/// CRM-T325: trace four distinct synthetic markers (contact display name, closed ticket title,
/// ticket activity summary, and uploaded attachment bytes) through subject access, search,
/// `event_outbox`, attachment download, and contact erasure, verifying zero markers survive.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn synthetic_markers_traced_through_subject_access_search_events_and_erasure() {
    use axum::body::Bytes;
    use contact_relationship_management::streaming::EventTransport;

    const M_CONTACT: &str = "ZqxSynthContact917";
    const M_TICKET: &str = "ZqxSynthTicketTitle826";
    const M_ACTIVITY: &str = "ZqxSynthTicketAct735";
    const M_ATTACH: &str = "ZqxSynthAttachBody644";
    const ATTACH_NAME: &str = "zqx-attach-644.pdf";

    let dir = std::env::temp_dir().join(format!("crm-t325-markers-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());

    let dir_str = dir.to_string_lossy().to_string();
    let _scope = crate::scoped_auth::scoped(|s| {
        s.attachment_dir = Some(dir_str);
        s.attachment_max_bytes = 100_000;
        s.event_transport = EventTransport::Outbox;
    });

    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);

        // 1. Plant all four distinct synthetic markers.
        let contact_pid = seed_contact!(&request, M_CONTACT).await;

        let ticket: Value = request
            .post("/api/tickets")
            .json(&json!({
                "contact_pid": contact_pid,
                "title": M_TICKET,
                "priority": "normal",
                "channel": "email"
            }))
            .await
            .json();
        let ticket_pid = ticket["pid"].as_str().unwrap().to_string();

        request
            .post("/api/activities")
            .json(&json!({
                "subject_kind": "ticket",
                "subject_pid": ticket_pid,
                "kind": "note",
                "summary": M_ACTIVITY
            }))
            .await
            .assert_status_ok();

        let pdf_bytes = format!("%PDF-1.7\n{M_ATTACH}\n%%EOF\n").into_bytes();
        let uploaded = request
            .post(&format!(
                "/api/contacts/{contact_pid}/attachments?name={ATTACH_NAME}"
            ))
            .content_type("application/octet-stream")
            .bytes(Bytes::from(pdf_bytes.clone()))
            .await;
        uploaded.assert_status_ok();
        let att_pid = uploaded.json::<Value>()["pid"]
            .as_str()
            .unwrap()
            .to_string();

        // Close the ticket so erasure is permitted.
        for to in ["resolved", "closed"] {
            request
                .post(&format!("/api/tickets/{ticket_pid}/status"))
                .json(&json!({ "to": to }))
                .await
                .assert_status_ok();
        }

        // 2. Before erasure: verify visibility in subject access, search, download, and outbox.
        let export_text = request
            .get(&format!("/api/contacts/{contact_pid}/subject-access"))
            .await
            .text();
        assert!(export_text.contains(M_CONTACT), "{export_text}");
        assert!(export_text.contains(M_TICKET), "{export_text}");
        assert!(export_text.contains(M_ACTIVITY), "{export_text}");
        assert!(export_text.contains(ATTACH_NAME), "{export_text}");

        let search_contact = request
            .get(&format!("/api/search?q={M_CONTACT}"))
            .await
            .text();
        assert!(search_contact.contains(M_CONTACT), "{search_contact}");

        let search_ticket = request
            .get(&format!("/api/search?q={M_TICKET}"))
            .await
            .text();
        assert!(search_ticket.contains(M_TICKET), "{search_ticket}");

        let downloaded = request
            .get(&format!("/api/attachments/{att_pid}/content"))
            .await;
        downloaded.assert_status_ok();
        assert_eq!(downloaded.as_bytes().as_ref(), pdf_bytes.as_slice());

        let outbox_before: Vec<String> = sqlx::query_scalar(
            "SELECT payload::text FROM event_outbox WHERE payload::text LIKE $1",
        )
        .bind(format!("%{M_CONTACT}%"))
        .fetch_all(pool)
        .await
        .unwrap();
        assert!(
            !outbox_before.is_empty(),
            "contact_created event should carry display name in outbox before erasure"
        );
        let outbox_ticket_leaks: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM event_outbox WHERE payload::text LIKE $1")
                .bind(format!("%{M_TICKET}%"))
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(
            outbox_ticket_leaks, 0,
            "ticket title must never enter event_outbox"
        );

        // 3. Erase the contact.
        let erased: Value = request
            .post(&format!("/api/contacts/{contact_pid}/erase"))
            .await
            .json();
        assert_eq!(erased["files_not_removed"], 0, "{erased}");

        let audit_snap: Value = sqlx::query_scalar(
            "SELECT snapshot FROM audit_logs \
             WHERE entity = 'contact' AND entity_pid = $1::uuid AND action = 'erased' \
             ORDER BY id DESC LIMIT 1",
        )
        .bind(&contact_pid)
        .fetch_one(pool)
        .await
        .unwrap();
        assert!(
            audit_snap["ticket_titles_scrubbed"].as_u64().unwrap_or(0) >= 1,
            "{audit_snap}"
        );
        assert!(
            audit_snap["activity_summaries_scrubbed"]
                .as_u64()
                .unwrap_or(0)
                >= 1,
            "{audit_snap}"
        );
        assert!(
            audit_snap["event_labels_scrubbed"].as_u64().unwrap_or(0) >= 1,
            "{audit_snap}"
        );

        // 4. After erasure: zero markers survive in search, ticket detail, attachments, disk, or tables.
        let search_contact_after = request
            .get(&format!("/api/search?q={M_CONTACT}"))
            .await
            .text();
        assert!(
            !search_contact_after.contains(M_CONTACT),
            "contact marker survived search: {search_contact_after}"
        );
        let search_ticket_after = request
            .get(&format!("/api/search?q={M_TICKET}"))
            .await
            .text();
        assert!(
            !search_ticket_after.contains(M_TICKET),
            "ticket marker survived search: {search_ticket_after}"
        );

        let ticket_after = request
            .get(&format!("/api/tickets/{ticket_pid}"))
            .await
            .text();
        assert!(
            !ticket_after.contains(M_TICKET),
            "ticket title survived detail: {ticket_after}"
        );
        assert!(
            !ticket_after.contains(M_ACTIVITY),
            "ticket activity survived detail: {ticket_after}"
        );

        request
            .get(&format!("/api/attachments/{att_pid}/content"))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);

        // Attachment file removed from disk and queue cleared.
        let att_path = dir.join(&att_pid[..2]).join(&att_pid);
        assert!(
            !att_path.exists(),
            "attachment file survived erasure on disk"
        );
        let queued: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM attachment_removals")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(queued, 0, "attachment removal queue should be drained");

        // Direct SQL sweep across live tables and audit snapshots confirms no marker text survives.
        for marker in [M_CONTACT, M_TICKET, M_ACTIVITY, M_ATTACH, ATTACH_NAME] {
            let pat = format!("%{marker}%");
            for (table, sql) in [
                (
                    "contacts",
                    "SELECT COUNT(*) FROM contacts WHERE display_name LIKE $1",
                ),
                (
                    "tickets",
                    "SELECT COUNT(*) FROM tickets WHERE title LIKE $1",
                ),
                (
                    "activities",
                    "SELECT COUNT(*) FROM activities WHERE summary LIKE $1",
                ),
                (
                    "attachments",
                    "SELECT COUNT(*) FROM attachments WHERE name LIKE $1",
                ),
                (
                    "event_outbox",
                    "SELECT COUNT(*) FROM event_outbox WHERE payload::text LIKE $1",
                ),
                (
                    "audit_logs",
                    "SELECT COUNT(*) FROM audit_logs WHERE COALESCE(snapshot::text, '') LIKE $1",
                ),
            ] {
                let count: i64 = sqlx::query_scalar(sql)
                    .bind(&pat)
                    .fetch_one(pool)
                    .await
                    .unwrap();
                assert_eq!(count, 0, "marker {marker} survived in {table}");
            }
        }
    })
    .await;
}

/// CRM-T507: a retention override for contacts is the horizon for a merged contact's identity too.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_contacts_override_is_the_horizon_for_merged_contacts_too() {
    for (days, scrubbed) in [(500_i64, 0_i64), (100, 1)] {
        let _scope = crate::scoped_auth::scoped(move |s| {
            s.retention_overrides = std::iter::once(("contacts".to_string(), days)).collect();
        });
        request::<App, _, _>(|request, ctx| async move {
            let pool = contact_relationship_management::db::pool(&ctx);
            let merged = seed_contact!(&request, "Ada Quill").await;
            let kept = seed_contact!(&request, "A. Quill").await;
            request
                .post(&format!("/api/contacts/{merged}/merge"))
                .json(&json!({ "into_pid": kept, "reason": "same person", "dry_run": false }))
                .await
                .assert_status_ok();
            // Older than 100 days and than the 365 of the general horizon when the override is
            // longer; between the two when it is shorter.
            let age = if days > 365 { 400 } else { 200 };
            sqlx::query(
                "UPDATE contacts SET deleted_at = now() - make_interval(days => $2) \
                 WHERE pid = $1::uuid",
            )
            .bind(&merged)
            .bind(age)
            .execute(pool)
            .await
            .unwrap();
            let report: Value = request.get("/api/retention").await.json();
            assert_eq!(
                report["merged_contacts_past_horizon"], scrubbed,
                "{days}: {report}"
            );
            let sweep: Value = request.post("/api/retention/sweep").await.json();
            assert_eq!(
                sweep["merged_contacts_scrubbed"], scrubbed,
                "{days}: {sweep}"
            );
        })
        .await;
    }
}

/// CRM-T508: what the erasure deletes or scrubs, the export holds.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_export_holds_exercises_deferrals_themes_and_every_channel() {
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let contact = seed_contact!(&request, "Ada Quill").await;
        let other = seed_contact!(&request, "A. Quill").await;
        for channel in ["phone", "sms", "post"] {
            request
                .post(&format!("/api/contacts/{contact}/consent"))
                .json(&json!({ "action": "granted", "source": "test", "channel": channel }))
                .await
                .assert_status_ok();
        }
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "INSERT INTO engagement_exercises (pid, title, purpose) \
               VALUES ('00000000-0000-0000-0000-0000000000e1', 'Listening round', 'consultation'); \
             INSERT INTO engagement_exercise_participants (exercise_pid, contact_pid, outcome) \
               VALUES ('00000000-0000-0000-0000-0000000000e1', '{contact}', 'responded'); \
             INSERT INTO duplicate_deferrals (contact_a_pid, contact_b_pid, reason) \
               SELECT LEAST(a, b), GREATEST(a, b), 'two cousins' \
               FROM (VALUES ('{contact}'::uuid, '{other}'::uuid)) v (a, b); \
             INSERT INTO tickets (pid, contact_pid, title, priority, channel, status, opened_at) \
               VALUES ('00000000-0000-0000-0000-0000000000f1', '{contact}', 'Question', 'normal', \
                       'web', 'open', now()); \
             INSERT INTO ticket_themes (key, label) VALUES ('billing', 'Billing'); \
             INSERT INTO ticket_theme_assignments (ticket_pid, theme_key, action) \
               VALUES ('00000000-0000-0000-0000-0000000000f1', 'billing', 'Refund agreed')"
        )))
        .execute(pool)
        .await
        .unwrap();
        let export: Value = request
            .get(&format!("/api/contacts/{contact}/subject-access"))
            .await
            .json();
        let exercises = export["engagement_exercises"].as_array().unwrap();
        assert_eq!(exercises.len(), 1, "{export}");
        assert_eq!(exercises[0]["title"], "Listening round");
        assert_eq!(exercises[0]["outcome"], "responded");
        assert_eq!(
            export["duplicate_deferrals"][0]["reason"], "two cousins",
            "{export}"
        );
        assert_eq!(
            export["ticket_themes"][0]["action"], "Refund agreed",
            "{export}"
        );
        assert_eq!(export["ticket_themes"][0]["theme"], "Billing", "{export}");
        let states = export["consent_states"].as_array().unwrap();
        for channel in ["phone", "sms", "post"] {
            assert!(
                states
                    .iter()
                    .any(|s| s["channel"] == channel && s["state"] == "granted"),
                "{channel}: {export}"
            );
        }
    })
    .await;
}
