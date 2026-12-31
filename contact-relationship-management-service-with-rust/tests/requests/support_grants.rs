//! Supervised, customer-approved, time-limited supplier support grants (CRM-T280, CRM-R103):
//! request, customer approval (no self-approval), live ABAC `env.support_grant=true` activation,
//! per-record second approval, list and full audit export, and early revocation by either side.

#![cfg(feature = "paseto")]

use axa_test::prelude::*;
use contact_relationship_management::app::App;
use serde_json::{Value, json};
use serial_test::serial;

use super::enforcement::{keys_and_kid, sign_as};
use super::openapi_schemas::schema_check;
use crate::scoped_auth::scoped;

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn support_grant_lifecycle_enforces_approval_env_attr_record_approval_export_and_early_revoke()
 {
    let (keys, kid) = keys_and_kid();
    let _scope = scoped(|s| {
        s.require_auth = true;
        s.paseto_keys = Some(keys.to_string());
        s.abac_policy = Some(include_str!("../../config/abac-policy.reference.json").to_string());
    });

    let admin = sign_as(&kid, "customer-admin-1", &[("access", &["admin"])]);
    let supplier_as_admin_self = sign_as(
        &kid,
        "supplier-engineer-1",
        &[("supplier_support", &["true"]), ("access", &["admin"])],
    );
    let supplier = sign_as(
        &kid,
        "supplier-engineer-1",
        &[("supplier_support", &["true"])],
    );
    let bearer = |token: &str| format!("Bearer {token}");

    request::<App, _, _>(|request, ctx| async move {
        let mut doc: Value = request.get("/api-docs/openapi.json").await.json();
        schema_check::to_json_schema(&mut doc);

        // Seed two tickets so we can verify per-record second approval unmasks ONLY the approved
        // ticket while leaving another ticket masked and writes refused.
        let ticket: Value = request
            .post("/api/tickets")
            .add_header("authorization", bearer(&admin))
            .json(&json!({ "title": "Customer webhook failure" }))
            .await
            .json();
        let ticket_pid = ticket["pid"].as_str().unwrap().to_string();
        let other_ticket: Value = request
            .post("/api/tickets")
            .add_header("authorization", bearer(&admin))
            .json(&json!({ "title": "Unapproved sibling ticket" }))
            .await
            .json();
        let other_ticket_pid = other_ticket["pid"].as_str().unwrap().to_string();

        // 1. Before any grant, supplier has zero read access to CRM routes.
        assert_eq!(
            request
                .get("/api/dashboards/sla")
                .add_header("authorization", bearer(&supplier))
                .await
                .status_code(),
            403
        );

        // 2. Request a support grant (via a policy allowing POST /api/support-grants or via
        //    authenticated request). Here supplier_as_admin_self requests as supplier-engineer-1
        //    so we can also verify self-approval refusal cleanly.
        let req_bad = request
            .post("/api/support-grants")
            .add_header("authorization", bearer(&supplier_as_admin_self))
            .json(&json!({
                "ticket_ref": "SUP-100",
                "reason": "too short"
            }))
            .await;
        assert_eq!(req_bad.status_code(), 422);

        let created_resp = request
            .post("/api/support-grants")
            .add_header("authorization", bearer(&supplier_as_admin_self))
            .json(&json!({
                "ticket_ref": "SUP-100",
                "reason": "Investigating webhook signature mismatch on customer tenant",
                "minutes": 120,
                "vetting_claim": "UK-based vetted support engineer"
            }))
            .await;
        assert_eq!(created_resp.status_code(), 200);
        let created: Value = created_resp.json();
        schema_check::check(&doc, "SupportGrantRecord", &created, "POST /support-grants");
        let grant_pid = created["pid"].as_str().unwrap().to_string();
        assert_eq!(created["status"], "pending");
        assert_eq!(created["requester"], "supplier-engineer-1");
        assert_eq!(created["vetting_claim"], "UK-based vetted support engineer");

        // Still pending: supplier still has ZERO access before approval.
        assert_eq!(
            request
                .get("/api/dashboards/sla")
                .add_header("authorization", bearer(&supplier))
                .await
                .status_code(),
            403
        );

        // 3. Self-approval is refused with 403.
        assert_eq!(
            request
                .post(&format!("/api/support-grants/{grant_pid}/approve"))
                .add_header("authorization", bearer(&supplier_as_admin_self))
                .await
                .status_code(),
            403
        );

        // 4. Customer admin approves the grant: status becomes active and env.support_grant=true.
        let approved_resp = request
            .post(&format!("/api/support-grants/{grant_pid}/approve"))
            .add_header("authorization", bearer(&admin))
            .await;
        assert_eq!(approved_resp.status_code(), 200);
        let approved: Value = approved_resp.json();
        schema_check::check(&doc, "SupportGrantRecord", &approved, "approve");
        assert_eq!(approved["status"], "active");
        assert_eq!(approved["approved_by"], "customer-admin-1");
        assert!(approved["expires_at"].is_string());

        // Supplier can now read dashboards/tickets masked (no write access).
        let sla_resp = request
            .get("/api/dashboards/sla")
            .add_header("authorization", bearer(&supplier))
            .await;
        assert_eq!(sla_resp.status_code(), 200, "active grant allows read");
        let ticket_read = request
            .get(&format!("/api/tickets/{ticket_pid}"))
            .add_header("authorization", bearer(&supplier))
            .await;
        assert_eq!(ticket_read.status_code(), 200);
        let ticket_body: Value = ticket_read.json();
        assert_eq!(
            ticket_body["ticket"]["title"],
            contact_relationship_management::auth::MASKED,
            "support persona reads masked by default"
        );
        assert_eq!(
            request
                .post("/api/tickets")
                .add_header("authorization", bearer(&supplier))
                .json(&json!({ "title": "Should fail" }))
                .await
                .status_code(),
            403,
            "grant is read-only"
        );

        // 5. Per-record second approval by customer admin (self-approval refused 403).
        assert_eq!(
            request
                .post(&format!("/api/support-grants/{grant_pid}/record-approvals"))
                .add_header("authorization", bearer(&supplier_as_admin_self))
                .json(&json!({
                    "entity": "ticket",
                    "entity_pid": ticket_pid,
                    "reason": "Inspecting specific failing ticket with customer"
                }))
                .await
                .status_code(),
            403
        );
        let rec_resp = request
            .post(&format!("/api/support-grants/{grant_pid}/record-approvals"))
            .add_header("authorization", bearer(&admin))
            .json(&json!({
                "entity": "ticket",
                "entity_pid": ticket_pid,
                "reason": "Customer administrator approved viewing this specific ticket"
            }))
            .await;
        assert_eq!(rec_resp.status_code(), 200);
        let rec_json: Value = rec_resp.json();
        schema_check::check(
            &doc,
            "SupportGrantRecordApproval",
            &rec_json,
            "record approval",
        );
        assert!(
            contact_relationship_management::support_grants::registry().record_approved(
                "supplier-engineer-1",
                "ticket",
                uuid::Uuid::parse_str(&ticket_pid).unwrap(),
                contact_relationship_management::clock::now(),
            )
        );

        // With the per-record second approval active, the approved ticket reads UNMASKED,
        // while the unapproved sibling ticket stays MASKED and writes remain refused (403).
        let approved_read: Value = request
            .get(&format!("/api/tickets/{ticket_pid}"))
            .add_header("authorization", bearer(&supplier))
            .await
            .json();
        assert_eq!(
            approved_read["ticket"]["title"], "Customer webhook failure",
            "per-record approval lifts mask on the named record: {approved_read}"
        );
        let sibling_read: Value = request
            .get(&format!("/api/tickets/{other_ticket_pid}"))
            .add_header("authorization", bearer(&supplier))
            .await
            .json();
        assert_eq!(
            sibling_read["ticket"]["title"],
            contact_relationship_management::auth::MASKED,
            "unapproved sibling record stays masked: {sibling_read}"
        );
        assert_eq!(
            request
                .put(&format!("/api/tickets/{ticket_pid}"))
                .add_header("authorization", bearer(&supplier))
                .json(&json!({ "title": "Attempted write" }))
                .await
                .status_code(),
            403,
            "per-record approval remains read-only"
        );

        // 6. Customer admin lists grants and exports the grant + audit entries acted under it.
        let list_resp = request
            .get("/api/support-grants")
            .add_header("authorization", bearer(&admin))
            .await;
        assert_eq!(list_resp.status_code(), 200);
        let list_json: Value = list_resp.json();
        schema_check::check(&doc, "SupportGrantsList", &list_json, "list support grants");
        assert!(list_json["active"].as_i64().unwrap() >= 1, "{list_json}");

        let export_resp = request
            .get(&format!("/api/support-grants/{grant_pid}/export"))
            .add_header("authorization", bearer(&admin))
            .await;
        assert_eq!(export_resp.status_code(), 200);
        let export_json: Value = export_resp.json();
        schema_check::check(
            &doc,
            "SupportGrantExport",
            &export_json,
            "export support grant",
        );
        assert_eq!(
            export_json["grant"]["record_approvals"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let actions: Vec<&str> = export_json["audit_entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["action"].as_str())
            .collect();
        assert!(
            actions.contains(&"ticket_read"),
            "export includes reads performed under the grant: {actions:?}"
        );

        // Even if the service host clock was ahead of PostgreSQL's `audit_logs.created_at`
        // when `approved_at` was stored, anchoring the export to `support_grant_approved`
        // in `audit_logs` still captures every read performed under the grant.
        let pool = contact_relationship_management::db::pool(&ctx);
        sqlx::query(
            "UPDATE support_grants \
             SET approved_at = approved_at + interval '2 hours', \
                 expires_at = expires_at + interval '2 hours' \
             WHERE pid = $1",
        )
        .bind(uuid::Uuid::parse_str(&grant_pid).unwrap())
        .execute(pool)
        .await
        .unwrap();
        let skewed_export: Value = request
            .get(&format!("/api/support-grants/{grant_pid}/export"))
            .add_header("authorization", bearer(&admin))
            .await
            .json();
        let skewed_actions: Vec<&str> = skewed_export["audit_entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["action"].as_str())
            .collect();
        assert!(
            skewed_actions.contains(&"ticket_read"),
            "export resists app-vs-database clock skew: {skewed_actions:?}"
        );

        // 7. Requester revokes the grant early: immediately loses access.
        let revoke_resp = request
            .post(&format!("/api/support-grants/{grant_pid}/revoke"))
            .add_header("authorization", bearer(&supplier))
            .json(&json!({ "reason": "Issue resolved early" }))
            .await;
        assert_eq!(revoke_resp.status_code(), 200);
        let revoked: Value = revoke_resp.json();
        schema_check::check(&doc, "SupportGrantRecord", &revoked, "revoke");
        assert_eq!(revoked["status"], "revoked");
        assert_eq!(revoked["revoked_by"], "supplier-engineer-1");

        // Post-revocation export still includes reads made before revocation and excludes
        // the revocation event itself.
        let post_revoke_export: Value = request
            .get(&format!("/api/support-grants/{grant_pid}/export"))
            .add_header("authorization", bearer(&admin))
            .await
            .json();
        let post_revoke_actions: Vec<&str> = post_revoke_export["audit_entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["action"].as_str())
            .collect();
        assert!(
            post_revoke_actions.contains(&"ticket_read"),
            "post-revocation export keeps reads from before revoke: {post_revoke_actions:?}"
        );
        assert!(
            !post_revoke_actions.contains(&"support_grant_revoked"),
            "post-revocation export stops before the revoke entry: {post_revoke_actions:?}"
        );

        assert_eq!(
            request
                .get("/api/dashboards/sla")
                .add_header("authorization", bearer(&supplier))
                .await
                .status_code(),
            403,
            "revoked grant immediately removes access"
        );

        // Clean up test rows so subsequent tests see an empty support-grants table.
        sqlx::raw_sql("DELETE FROM support_grants")
            .execute(pool)
            .await
            .unwrap();
        contact_relationship_management::support_grants::registry().replace(
            std::collections::HashMap::new(),
            std::collections::HashMap::new(),
        );
    })
    .await;
}

/// The reference policy with its break-glass rule moved to the front: a deployment's own copy, in
/// which that rule is reached before any rule about the support persona.
fn policy_with_elevation_first() -> String {
    let mut policy: Value =
        serde_json::from_str(include_str!("../../config/abac-policy.reference.json")).unwrap();
    let rules = policy["rules"].as_array_mut().unwrap();
    let at = rules
        .iter()
        .position(|rule| rule["when"]["env.break_glass"].is_array())
        .expect("an elevation rule");
    let rule = rules.remove(at);
    rules.insert(0, rule);
    policy.to_string()
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_support_persona_never_gains_a_read_elevation() {
    let (keys, kid) = keys_and_kid();
    let shipped = include_str!("../../config/abac-policy.reference.json").to_string();
    for (name, policy) in [
        ("shipped", shipped),
        ("elevation first", policy_with_elevation_first()),
    ] {
        let _scope = scoped(|s| {
            s.require_auth = true;
            s.paseto_keys = Some(keys.to_string());
            s.abac_policy = Some(policy);
        });
        let bearer =
            |sub: &str, attrs: &[(&str, &[&str])]| format!("Bearer {}", sign_as(&kid, sub, attrs));
        let admin = bearer("customer-admin-16", &[("access", &["admin"])]);
        let supplier = bearer("supplier-engineer-16", &[("supplier_support", &["true"])]);

        request::<App, _, _>(|request, ctx| async move {
            let pool = contact_relationship_management::db::pool(&ctx);
            let ticket: Value = request
                .post("/api/tickets")
                .add_header("authorization", admin.clone())
                .json(&json!({ "title": "Customer private title" }))
                .await
                .json();
            let url = format!("/api/tickets/{}", ticket["pid"].as_str().unwrap());
            let grant: Value = request
                .post("/api/support-grants")
                .add_header("authorization", supplier.clone())
                .json(&json!({
                    "ticket_ref": "SUP-16",
                    "reason": "Investigating a webhook mismatch on the tenant",
                }))
                .await
                .json();
            let grant_pid = grant["pid"].as_str().expect("a pending grant").to_string();
            let approved = request
                .post(&format!("/api/support-grants/{grant_pid}/approve"))
                .add_header("authorization", admin.clone())
                .await;
            assert_eq!(approved.status_code(), 200, "{name}");

            let refused = request
                .post("/api/break-glass")
                .add_header("authorization", supplier.clone())
                .json(&json!({ "reason": "Looking at everything on this tenant" }))
                .await;
            assert_eq!(refused.status_code(), 403, "{name}: {}", refused.text());

            let masked = |body: &Value| {
                body["ticket"]["title"] == contact_relationship_management::auth::MASKED
            };
            let read: Value = request
                .get(&url)
                .add_header("authorization", supplier.clone())
                .await
                .json();
            assert!(masked(&read), "{name}: {read}");

            // An elevation recorded before this rule held, still within its time.
            let later = contact_relationship_management::support_grants::expiry(
                contact_relationship_management::clock::now(),
                30,
            )
            .unwrap();
            sqlx::query(
                "INSERT INTO break_glass_grants (pid, subject, reason, granted_at, expires_at) \
                 VALUES ($1, 'supplier-engineer-16', 'recorded before the rule held', now(), $2)",
            )
            .bind(uuid::Uuid::new_v4())
            .bind(later)
            .execute(pool)
            .await
            .unwrap();
            contact_relationship_management::break_glass::registry()
                .grant("supplier-engineer-16", later);
            let read: Value = request
                .get(&url)
                .add_header("authorization", supplier.clone())
                .await
                .json();
            assert!(masked(&read), "{name}: {read}");

            let revoked = request
                .post(&format!("/api/support-grants/{grant_pid}/revoke"))
                .add_header("authorization", admin.clone())
                .json(&json!({ "reason": "Revoked by the customer" }))
                .await;
            assert_eq!(revoked.status_code(), 200, "{name}");
            let after = request
                .get(&url)
                .add_header("authorization", supplier.clone())
                .await;
            assert_eq!(after.status_code(), 403, "{name}: {}", after.text());
            let live: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM break_glass_grants \
                 WHERE subject = 'supplier-engineer-16' AND expires_at > now()",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(live, 0, "{name}: revoking ends the requester's elevation");

            sqlx::raw_sql("DELETE FROM support_grants; DELETE FROM break_glass_grants;")
                .execute(pool)
                .await
                .unwrap();
            contact_relationship_management::support_grants::registry().replace(
                std::collections::HashMap::new(),
                std::collections::HashMap::new(),
            );
            contact_relationship_management::break_glass::registry()
                .replace(std::collections::HashMap::new());
        })
        .await;
    }
}
