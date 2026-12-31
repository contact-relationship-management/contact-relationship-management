//! The audit trail, sent to the customer's SIEM (CRM-R104, CRM-T281).
//!
//! `cargo run -- task stream_audit` posts the audit rows not yet accepted, oldest first, as JSON
//! lines over HTTPS. The place reached is kept in `audit_stream` and moves only after the receiver
//! answers `2xx`, in the transaction that holds the row, so:
//!
//! - nothing is skipped while the receiver is down: the next run starts from the same row;
//! - a batch whose answer was lost is sent again (at least once, so the receiver keeps one per `id`);
//! - two runs at once take turns.
//!
//! Audit ids are given out under the chain lock and committed in order, so a row below the place
//! reached cannot appear later.
//!
//! A row's `snapshot` is not sent: it can hold what a person typed, such as a reason. The line says
//! whether there is one.

use std::time::Duration;

use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::arith::Tally;
use crate::webhooks::{Outcome, Sender};

/// The setting that names the receiver; unset, nothing is sent.
pub const URL_SETTING: &str = "CONTACT_RELATIONSHIP_MANAGEMENT_AUDIT_STREAM_URL";
/// The setting with the receiver's bearer token, if it wants one.
pub const TOKEN_SETTING: &str = "CONTACT_RELATIONSHIP_MANAGEMENT_AUDIT_STREAM_TOKEN";
/// The schema every line names. A change that could break a reader takes a new name.
pub const SCHEMA: &str = "crm.audit.v1";
/// How many rows one request carries.
pub const BATCH: i64 = 500;
/// How long one request may take.
const TIMEOUT: Duration = Duration::from_secs(30);

/// One audit row as sent.
#[derive(Debug, Serialize)]
struct Line<'a> {
    schema: &'static str,
    /// The deployment's name (CRM-R105), when the database has one.
    deployment: Option<&'a str>,
    /// Rises with each row; the receiver drops an id it already has.
    id: i64,
    at: crate::models::DateTimeWithTimeZone,
    entity: &'a str,
    entity_pid: Uuid,
    action: &'a str,
    actor: Option<&'a str>,
    /// Whether the CRM holds more about this row than is sent.
    has_details: bool,
    prev_hash: Option<&'a str>,
    hash: Option<&'a str>,
}

/// Where the trail goes.
pub struct Target {
    url: String,
    token: Option<String>,
}

impl Target {
    /// A receiver at `url`: `https`, with no name or password in the address, on a declared host
    /// (CRM-R106). It may be on a private network, which a webhook may not: the operator sets it.
    ///
    /// # Errors
    ///
    /// What is wrong with the address, without repeating it.
    pub fn new(url: &str, token: Option<String>) -> Result<Self, String> {
        Self::validated(url, token, URL_SETTING, TOKEN_SETTING)
    }

    fn validated(
        url: &str,
        token: Option<String>,
        url_name: &str,
        token_name: &str,
    ) -> Result<Self, String> {
        let parsed =
            url::Url::parse(url).map_err(|_| format!("{url_name} is not a web address"))?;
        if parsed.scheme() != "https" {
            return Err(format!("{url_name} must start with https://"));
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(format!(
                "{url_name} must not hold a name or password; use {token_name}"
            ));
        }
        let Some(host) = parsed.host_str() else {
            return Err(format!("{url_name} has no host"));
        };
        if !crate::residency::permits(host) {
            return Err(format!(
                "{url_name} names a host that is not in \
                 CONTACT_RELATIONSHIP_MANAGEMENT_OUTBOUND_HOSTS (CRM-R106)"
            ));
        }
        Ok(Self {
            url: url.to_string(),
            token,
        })
    }

    /// The receiver the settings name.
    ///
    /// # Errors
    ///
    /// No address is set, or it is refused ([`Target::new`]).
    pub fn from_env() -> Result<Self, String> {
        Self::from_settings(URL_SETTING, TOKEN_SETTING)
    }

    pub(crate) fn from_settings(url_name: &str, token_name: &str) -> Result<Self, String> {
        let setting = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|value: String| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let url = setting(url_name).ok_or_else(|| format!("{url_name} is not set"))?;
        Self::validated(&url, setting(token_name), url_name, token_name)
    }

    pub(crate) async fn post_lines(&self, sender: &dyn Sender, body: String) -> Outcome {
        let mut headers = vec![("content-type", "application/x-ndjson".to_string())];
        if let Some(token) = &self.token {
            headers.push(("authorization", format!("Bearer {token}")));
        }
        sender.post(&self.url, &headers, body).await
    }
}

/// Sends over HTTPS without following redirects.
#[derive(Debug, Default)]
pub struct HttpsSender;

#[async_trait::async_trait]
impl Sender for HttpsSender {
    async fn post(&self, url: &str, headers: &[(&'static str, String)], body: String) -> Outcome {
        let Ok(client) = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(true)
            .build()
        else {
            return Outcome::Failed("the client could not be built".into());
        };
        let mut request = client.post(url).body(body);
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        match request.send().await {
            Ok(answer) => Outcome::Status(answer.status().as_u16()),
            Err(error) => Outcome::Failed(error.without_url().to_string()),
        }
    }
}

/// Measure unsent audit rows behind `audit_stream.last_id` for Prometheus alerting (CRM-T281).
/// With no cursor row yet, the whole trail waits when a receiver is configured here; otherwise
/// there is nothing to fall behind and this returns `Ok(None)`.
///
/// # Errors
///
/// Returns the database error if the read fails.
pub async fn backlog(
    pool: &PgPool,
) -> Result<Option<crate::metrics::AuditStreamBacklog>, sqlx::Error> {
    let last_id: Option<i64> = sqlx::query_scalar("SELECT last_id FROM audit_stream WHERE id = 1")
        .fetch_optional(pool)
        .await?;
    let configured = std::env::var(URL_SETTING).is_ok_and(|url| !url.trim().is_empty());
    let Some(last_id) = last_id.or_else(|| configured.then_some(0)) else {
        return Ok(None);
    };
    let (pending_rows, oldest_pending_seconds): (i64, f64) = sqlx::query_as(
        "SELECT COUNT(*)::bigint, \
                COALESCE(GREATEST(EXTRACT(EPOCH FROM (now() - MIN(created_at)))::double precision, 0.0), 0.0) \
         FROM audit_logs WHERE id > $1",
    )
    .bind(last_id)
    .fetch_one(pool)
    .await?;
    Ok(Some(crate::metrics::AuditStreamBacklog {
        pending_rows,
        oldest_pending_seconds,
    }))
}

/// Send every audit row not yet accepted. Returns how many the receiver accepted in this run.
///
/// # Errors
///
/// A statement failed, or the receiver did not accept a batch. The batches accepted before it stay
/// accepted, and the next run starts at the one refused.
pub async fn run(pool: &PgPool, sender: &dyn Sender, target: &Target) -> Result<u64, String> {
    let deployment = sqlx::query_scalar!("SELECT name FROM deployment")
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    let mut accepted = 0_u64;
    loop {
        let sent = send_batch(pool, sender, target, deployment.as_deref()).await?;
        if sent == 0 {
            return Ok(accepted);
        }
        accepted = accepted.tally(sent);
    }
}

/// Send the next batch and move the place reached. Returns how many rows it held, 0 when none wait.
async fn send_batch(
    pool: &PgPool,
    sender: &dyn Sender,
    target: &Target,
    deployment: Option<&str>,
) -> Result<u64, String> {
    let failed = |e: sqlx::Error| e.to_string();
    // Committed before anything is sent: a first batch the receiver refuses still leaves the
    // cursor, so the backlog behind it is reported.
    sqlx::query!("INSERT INTO audit_stream (id) VALUES (1) ON CONFLICT (id) DO NOTHING")
        .execute(pool)
        .await
        .map_err(failed)?;
    let mut txn = pool.begin().await.map_err(failed)?;
    // Held until the receiver has answered, so a second run waits and then starts after this one.
    let after = sqlx::query_scalar!("SELECT last_id FROM audit_stream WHERE id = 1 FOR UPDATE")
        .fetch_one(&mut *txn)
        .await
        .map_err(failed)?;
    let rows = sqlx::query!(
        "SELECT id, created_at AS \"at: crate::models::DateTimeWithTimeZone\", entity, entity_pid, \
           action, actor, snapshot IS NOT NULL AS \"has_details!\", prev_hash, hash \
         FROM audit_logs WHERE id > $1 ORDER BY id LIMIT $2",
        after,
        BATCH,
    )
    .fetch_all(&mut *txn)
    .await
    .map_err(failed)?;
    let Some(last) = rows.last().map(|row| row.id) else {
        txn.commit().await.map_err(failed)?;
        return Ok(0);
    };
    let mut body = String::new();
    let mut count = 0_u64;
    for row in &rows {
        let line = serde_json::to_string(&Line {
            schema: SCHEMA,
            deployment,
            id: row.id,
            at: row.at,
            entity: &row.entity,
            entity_pid: row.entity_pid,
            action: &row.action,
            actor: row.actor.as_deref(),
            has_details: row.has_details,
            prev_hash: row.prev_hash.as_deref(),
            hash: row.hash.as_deref(),
        })
        .map_err(|e| e.to_string())?;
        body.push_str(&line);
        body.push('\n');
        count = count.tally(1);
    }
    match target.post_lines(sender, body).await {
        Outcome::Status(200..=299) => {}
        Outcome::Status(status) => {
            return Err(format!(
                "the receiver answered {status}; audit rows after {after} wait for the next run"
            ));
        }
        Outcome::Failed(why) => {
            return Err(format!(
                "the receiver was not reached ({why}); audit rows after {after} wait for the next run"
            ));
        }
    }
    sqlx::query!(
        "UPDATE audit_stream SET last_id = $1, accepted_at = now() WHERE id = 1",
        last,
    )
    .execute(&mut *txn)
    .await
    .map_err(failed)?;
    txn.commit().await.map_err(failed)?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_receiver_is_https_and_its_address_holds_no_password() {
        assert!(Target::new("https://siem.internal.example:8443/in", None).is_ok());
        for (url, why) in [
            ("http://siem.example/in", "must start with https"),
            (
                "https://name:secret@siem.example/in",
                "must not hold a name or password",
            ),
            ("siem.example", "is not a web address"),
        ] {
            let refused = Target::new(url, None).err().unwrap();
            assert!(refused.contains(why), "{url}: {refused}");
            assert!(!refused.contains("secret"), "{refused}");
        }
    }
}
