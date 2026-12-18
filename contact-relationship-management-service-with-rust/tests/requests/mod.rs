//! Request-level test suites: the sales journey in [`sales`], the
//! consent-gated marketing journey in [`marketing`], and the support
//! journey + contract pins in [`support`].

mod api_standards;
mod attachments;
mod attribution;
mod audit_chain;
mod audit_stream;
mod board;
mod bridges;
mod business_calendars;
mod clock;
mod consent_profiles;
mod consent_purposes;
mod currencies;
mod custom_fields;
mod deployment;
mod duplicates;
mod email_delivery;
mod email_templates;
mod employment_check;
mod enforcement;
mod engagement;
mod external_links;
mod field_encryption;
mod fx_rates;
mod idempotency;
mod insight_rollups;
mod insights;
mod inventory;
mod kb;
// The PASETO key set and its refresh exist only with the `paseto` feature (off in the Keycloak-only build).
#[cfg(feature = "paseto")]
mod key_refresh;
mod lead_assignment;
mod lead_imports;
mod log_retention;
mod marketing;
mod mcp;
mod merge;
mod notifications;
mod openapi_schemas;
mod organization_settings;
mod pagination;
mod persona_matrix;
mod policy_file;
mod privacy;
mod quotas;
mod read_audit_census;
mod record_imports;
mod relationships;
mod reports;
mod residency;
mod sales;
mod schema;
mod search;
mod sqlx_move;
mod streaming;
mod support;
mod tags;
mod ticket_pauses;
mod unmerge;
mod upstream;
mod views;
mod web_forms;
mod webhooks;
mod workflows;
mod wpm_events;
mod write_audit;

/// A fresh synthetic `person:` URN.
/// Switches small-cell suppression (CRM-R78) off for a test that checks a report's arithmetic on
/// a few records, and puts it back when the test ends, even by panic.
pub struct NoSuppression;

/// Puts the default small-cell size back when a test that set its own ends.
pub fn no_suppression_restore() -> NoSuppression {
    NoSuppression
}

pub fn no_suppression() -> NoSuppression {
    contact_relationship_management::settings::update(|s| s.min_cell_size = 0);
    NoSuppression
}

impl Drop for NoSuppression {
    fn drop(&mut self) {
        contact_relationship_management::settings::update(|s| {
            s.min_cell_size =
                contact_relationship_management::settings::Settings::default().min_cell_size;
        });
    }
}

pub fn a_person() -> String {
    format!("person:{}", uuid::Uuid::new_v4())
}

/// A fresh synthetic CRM user: a `person:` URN, as a sign-in subject is named (CRM-D18).
pub fn a_user() -> String {
    format!("person:{}", uuid::Uuid::new_v4())
}

/// Create the demo pipeline (3 open stages + Won + Lost). Expands to
/// `(pipeline_pid, stage_pids)`, await it like a function call.
///
/// A macro, not a function: it was written when the `request` handed to
/// each test came from another framework's helper, whose pinned
/// `axum_test::TestServer` this crate could not name. It now comes from
/// `axa_test`'s `request()`, on the same `axum-test` as this crate's
/// own, so a function would work too; the macro is kept as it is.
macro_rules! seed_pipeline {
    ($request:expr) => {
        async {
            let request = $request;
            let created: serde_json::Value = request
                .post("/api/pipelines")
                .json(&serde_json::json!({
                    "name": "Test Pipeline",
                    "stages": [
                        { "name": "Qualification", "probability_percent": 10 },
                        { "name": "Proposal", "probability_percent": 50 },
                        { "name": "Won", "probability_percent": 100, "is_won": true },
                        { "name": "Lost", "probability_percent": 0, "is_lost": true },
                    ],
                }))
                .await
                .json();
            let stages: Vec<String> = created["stage_pids"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p.as_str().unwrap().to_string())
                .collect();
            (created["pid"].as_str().unwrap().to_string(), stages)
        }
    };
}
pub(crate) use seed_pipeline;

/// Create a consented contact. Expands to the pid. Same macro
/// rationale as [`seed_pipeline`].
macro_rules! seed_contact {
    ($request:expr, $name:expr) => {
        async {
            let request = $request;
            let name = $name;
            let created: serde_json::Value = request
                .post("/api/contacts")
                .json(&serde_json::json!({ "person_ref": $crate::requests::a_person(), "display_name": name }))
                .await
                .json();
            let pid = created["pid"].as_str().unwrap().to_string();
            request
                .post(&format!("/api/contacts/{pid}/consent"))
                .json(&serde_json::json!({ "action": "granted", "source": "web form" }))
                .await
                .assert_status_ok();
            pid
        }
    };
}
pub(crate) use seed_contact;

/// Commits `txn` once another session waits on one of its locks: the request under test has
/// reached the lock and blocked on it. A wait on that state, never a fixed pause (CRM-T347).
/// Panics after ten seconds when nothing waits, as happens when the request takes no lock.
pub async fn commit_once_blocked(
    pool: &sqlx::PgPool,
    txn: sqlx::Transaction<'static, sqlx::Postgres>,
) {
    crate::wait::until(
        "a request blocked on the open transaction's lock",
        || async {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity \
             WHERE wait_event_type = 'Lock' AND datname = current_database())",
            )
            .fetch_one(pool)
            .await
            .unwrap()
        },
    )
    .await;
    txn.commit().await.unwrap();
}
