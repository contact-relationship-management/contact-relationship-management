//! The webhook relay (CRM-R28): turn new outbox rows into deliveries, then send what is due.
//!
//! The rules (signing, patterns, backoff, which addresses are allowed) are pure and live in
//! [`crate::rules::webhooks`]. This module owns the database and, behind [`Sender`], the network.
//!
//! A run is safe to repeat and to run twice at once:
//! - **fan out** marks each outbox row it handled in the same transaction that creates its
//!   deliveries, and `(subscription, event)` is unique;
//! - **send** first *claims* a delivery by pushing its next attempt five minutes ahead, so a
//!   second run skips it, and a crash mid-send only delays the retry. The time written is the
//!   claim: a run renews it just before sending, and one whose claim another run has since taken
//!   neither sends nor records a failure over that run's result (CRM-T343). A `2xx` is recorded
//!   whoever holds the claim, as the receiver has it.
//!
//! The statements are `sqlx` ones (CRM-D24, CRM-T206).

use crate::arith::Tally;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use crate::time::Timestamp;
use futures_util::stream::{FuturesUnordered, StreamExt};
use serde::Serialize;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::models::audit_logs::Model as Audit;
use crate::rules::webhooks as rules;

/// How many outbox rows one run fans out.
const FAN_OUT_BATCH: i64 = 500;
/// How many deliveries one run sends.
const SEND_BATCH: i64 = 50;
/// Reserve time under the request deadline for the last sends and recording their answers.
const START_WINDOW: i64 = 40;
const PARALLEL_SENDS: usize = 8;
/// How long a claimed delivery is left alone before another run may take it.
const CLAIM_SECONDS: i64 = 300;
/// How long one send may take.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// What came back from one send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The receiver answered with this status.
    Status(u16),
    /// No answer; the reason, which never contains the address.
    Failed(String),
}

/// The network seam. The real one is [`HttpSender`]; tests record instead.
#[async_trait::async_trait]
pub trait Sender: Send + Sync {
    /// POST `body` to `url` with `headers`.
    async fn post(&self, url: &str, headers: &[(&'static str, String)], body: String) -> Outcome;
}

/// Resolve `host` and keep it only if every answer is a public address.
///
/// # Errors
///
/// The name does not resolve, or any answer is private, loopback, link-local or reserved.
pub async fn public_addresses(host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
    let found: Vec<SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|_| "the name did not resolve".to_string())?
        .collect();
    if found.is_empty() {
        return Err("the name did not resolve".to_string());
    }
    if found.iter().any(|a| !rules::is_public_ip(a.ip())) {
        return Err("the address is not public".to_string());
    }
    Ok(found)
}

/// Sends over HTTPS, to an address that was checked at this send and connected to as
/// checked (so a name that changes its answer between the check and the connection cannot
/// redirect the call), without following redirects.
#[derive(Debug, Default)]
pub struct HttpSender;

#[async_trait::async_trait]
impl Sender for HttpSender {
    async fn post(&self, url: &str, headers: &[(&'static str, String)], body: String) -> Outcome {
        let Ok(parsed) = url::Url::parse(url) else {
            return Outcome::Failed("the address is not valid".into());
        };
        if rules::check_target(url).is_err() {
            return Outcome::Failed("the address is not allowed".into());
        }
        let port = parsed.port_or_known_default().unwrap_or(443);
        let mut builder = reqwest::Client::builder()
            .timeout(SEND_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(true);
        match parsed.host() {
            Some(url::Host::Domain(name)) => match public_addresses(name, port).await {
                Ok(addresses) => builder = builder.resolve_to_addrs(name, &addresses),
                Err(why) => return Outcome::Failed(why),
            },
            Some(url::Host::Ipv4(ip)) => {
                if !rules::is_public_ip(IpAddr::V4(ip)) {
                    return Outcome::Failed("the address is not public".into());
                }
            }
            Some(url::Host::Ipv6(ip)) => {
                if !rules::is_public_ip(IpAddr::V6(ip)) {
                    return Outcome::Failed("the address is not public".into());
                }
            }
            None => return Outcome::Failed("the address has no host".into()),
        }
        let Ok(client) = builder.build() else {
            return Outcome::Failed("the client could not be built".into());
        };
        let mut request = client.post(url).body(body);
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        match request.send().await {
            Ok(response) => Outcome::Status(response.status().as_u16()),
            Err(error) if error.is_timeout() => Outcome::Failed("timed out".into()),
            Err(error) if error.is_connect() => Outcome::Failed("could not connect".into()),
            Err(_) => Outcome::Failed("the request failed".into()),
        }
    }
}

/// What one relay run did.
#[derive(Debug, Default, Serialize, schemars::JsonSchema)]
#[schemars(rename = "WebhookRelay")]
pub struct Report {
    /// Outbox rows turned into deliveries (or passed over because nobody wanted them).
    pub events_fanned_out: u64,
    /// Deliveries created.
    pub deliveries_created: u64,
    /// Deliveries attempted.
    pub attempted: u64,
    /// Attempts the receiver accepted (`2xx`).
    pub delivered: u64,
    /// Attempts that failed and will be tried again.
    pub retrying: u64,
    /// Deliveries that ran out of attempts.
    pub dead: u64,
    /// Subscriptions disabled by a `410 Gone`.
    pub subscriptions_disabled: u64,
}

/// Create the deliveries for outbox rows not yet handled, oldest first.
async fn fan_out(pool: &PgPool, now: Timestamp, report: &mut Report) -> Result<(), sqlx::Error> {
    let mut txn = pool.begin().await?;
    let rows = sqlx::query!(
        "SELECT id, event_id, entity, kind, entity_pid, occurred_at FROM event_outbox \
         WHERE webhook_fanned_out_at IS NULL ORDER BY id LIMIT $1 \
         FOR UPDATE SKIP LOCKED",
        FAN_OUT_BATCH
    )
    .fetch_all(&mut *txn)
    .await?;
    if rows.is_empty() {
        return txn.commit().await;
    }
    // Hold through insertion. Removal must either disable before this read or cancel after commit.
    let subscriptions: Vec<(i32, Vec<String>, Timestamp)> =
        sqlx::query!("SELECT id, events, created_at FROM webhook_subscriptions WHERE enabled ORDER BY id FOR SHARE")
            .fetch_all(&mut *txn)
            .await?
            .into_iter()
            .map(|s| {
                serde_json::from_value(s.events)
                    .map(|patterns| (s.id, patterns, s.created_at))
                    .map_err(|_| sqlx::Error::Decode("invalid webhook_subscriptions.events".into()))
            })
            .collect::<Result<_, _>>()?;
    let mut ids: Vec<i32> = Vec::with_capacity(rows.len());
    for row in &rows {
        for (subscription, patterns, since) in &subscriptions {
            // A subscription hears what happens after it exists, not the backlog.
            if row.occurred_at >= *since && rules::wants(patterns, &row.entity, &row.kind) {
                let made = sqlx::query!(
                    "INSERT INTO webhook_deliveries (subscription_id, event_id, entity_pid, next_attempt_at) \
                     VALUES ($1, $2, $3, $4) ON CONFLICT (subscription_id, event_id) DO NOTHING",
                    subscription,
                    row.event_id,
                    row.entity_pid,
                    now,
                )
                .execute(&mut *txn)
                .await?;
                report.deliveries_created = report.deliveries_created.tally(made.rows_affected());
            }
        }
        ids.push(row.id);
        report.events_fanned_out = report.events_fanned_out.tally(1);
    }
    sqlx::query!(
        "UPDATE event_outbox SET webhook_fanned_out_at = CURRENT_TIMESTAMP WHERE id = ANY($1)",
        &ids
    )
    .execute(&mut *txn)
    .await?;
    txn.commit().await
}

/// A delivery this run holds: until another run writes a different time to it.
#[derive(Debug, Clone, Copy)]
struct Claim {
    id: i32,
    subscription_id: i32,
    until: Timestamp,
}

/// Reserve only the next available send, leaving other work due for another run.
async fn claim_due(
    pool: &PgPool,
    now: Timestamp,
    busy: &[i32],
) -> Result<Option<Claim>, sqlx::Error> {
    sqlx::query_as!(
        Claim,
        "UPDATE webhook_deliveries SET next_attempt_at = $2 + make_interval(secs => $3) \
         WHERE id IN (SELECT d.id FROM webhook_deliveries d \
                      JOIN webhook_subscriptions s ON s.id = d.subscription_id \
                      WHERE d.status = 'pending' AND d.next_attempt_at <= $2 AND s.enabled \
                      AND NOT (d.subscription_id = ANY($1)) \
                      ORDER BY d.next_attempt_at, d.id LIMIT 1 \
                      FOR UPDATE OF d SKIP LOCKED) \
         RETURNING id, subscription_id, next_attempt_at AS \"until: Timestamp\"",
        busy,
        now,
        f64::from(i32::try_from(CLAIM_SECONDS).unwrap_or(300_i32)),
    )
    .fetch_optional(pool)
    .await
}

/// Take the claim up again, from `at`, just before sending: a batch of slow receivers outlives
/// the claim made at its start. `None` when another run has taken the delivery or finished it.
async fn renew(pool: &PgPool, claim: Claim, at: Timestamp) -> Result<Option<Claim>, sqlx::Error> {
    sqlx::query_as!(
        Claim,
        "UPDATE webhook_deliveries \
         SET next_attempt_at = $3::timestamptz + make_interval(secs => $4) \
         WHERE id = $1 AND status = 'pending' AND next_attempt_at = $2 \
         RETURNING id, subscription_id, next_attempt_at AS \"until: Timestamp\"",
        claim.id,
        claim.until,
        at,
        f64::from(i32::try_from(CLAIM_SECONDS).unwrap_or(300_i32)),
    )
    .fetch_optional(pool)
    .await
}

/// Run the relay once: fan out, then send what is due.
///
/// # Errors
///
/// A database error. A receiver that fails is not an error: it is counted in the report.
pub async fn run(
    pool: &PgPool,
    sender: &dyn Sender,
    now: Timestamp,
) -> Result<Report, sqlx::Error> {
    let started = std::time::Instant::now();
    let clock = || {
        jiff::SignedDuration::try_from(started.elapsed())
            .ok()
            .and_then(|elapsed| now.checked_add(elapsed))
            .unwrap_or(Timestamp(jiff::Timestamp::MAX))
    };
    run_with_clock(pool, sender, now, &clock).await
}

/// Run one relay batch with a fixed cut-off for due work and a clock for each dispatch and reply.
///
/// # Errors
///
/// Returns a database error if reading or recording a delivery fails.
pub async fn run_with_clock(
    pool: &PgPool,
    sender: &dyn Sender,
    now: Timestamp,
    clock: &(dyn Fn() -> Timestamp + Sync),
) -> Result<Report, sqlx::Error> {
    let mut report = Report::default();
    // Reported after the sends: what is already queued does not wait for new events to be handed
    // out (CRM-T510).
    let fanned = fan_out(pool, now, &mut report).await;
    let stop = now
        .checked_add(jiff::SignedDuration::from_secs(START_WINDOW))
        .unwrap_or(Timestamp(jiff::Timestamp::MAX));
    let mut busy = Vec::with_capacity(PARALLEL_SENDS);
    let mut sends = FuturesUnordered::new();
    let mut claims = FuturesUnordered::new();
    let mut scan = true;
    let mut claimed = 0_i64;
    let mut failure = None;
    loop {
        if scan
            && claims.is_empty()
            && failure.is_none()
            && claimed < SEND_BATCH
            && busy.len() < PARALLEL_SENDS
            && clock() < stop
        {
            // One claim query at a time. A miss waits for a subscription to become free.
            scan = false;
            let excluded = busy.clone();
            claims.push(async move { claim_due(pool, now, &excluded).await });
        }
        // Poll the sends while claiming. Even a one-connection pool must be able to finish
        // writing a reply before the next claim can acquire its connection. Neither branch
        // cancels the other's work, and a database error still drains all started sends.
        tokio::select! {
            Some(next) = claims.next() => match next {
                Ok(Some(claim)) => {
                    busy.push(claim.subscription_id);
                    claimed = claimed.tally(1);
                    sends.push(dispatch(pool, sender, claim, clock));
                    scan = true;
                }
                Ok(None) => {}
                Err(error) => failure = Some(error),
            },
            Some((subscription, result)) = sends.next() => {
                busy.retain(|id| *id != subscription);
                scan = true;
                match result {
                    Ok(one) => {
                        report.attempted = report.attempted.tally(one.attempted);
                        report.delivered = report.delivered.tally(one.delivered);
                        report.retrying = report.retrying.tally(one.retrying);
                        report.dead = report.dead.tally(one.dead);
                        report.subscriptions_disabled = report.subscriptions_disabled.tally(one.subscriptions_disabled);
                    }
                    Err(error) => failure = Some(error),
                }
            }
            else => break,
        }
    }
    fanned?;
    failure.map_or(Ok(report), Err)
}

async fn dispatch(
    pool: &PgPool,
    sender: &dyn Sender,
    claim: Claim,
    clock: &(dyn Fn() -> Timestamp + Sync),
) -> (i32, Result<Report, sqlx::Error>) {
    let result = async {
        let mut report = Report::default();
        if let Some(held) = renew(pool, claim, clock()).await? {
            send_one(pool, sender, held, clock, &mut report).await?;
        }
        Ok(report)
    }
    .await;
    (claim.subscription_id, result)
}

/// A claimed delivery, ready to send.
struct Prepared {
    attempts: i32,
    subscription: i32,
    subscription_pid: Uuid,
    url: String,
    headers: Vec<(&'static str, String)>,
    body: String,
}

/// What loading a claimed delivery came to.
enum Loaded {
    /// Nothing to do: it was cancelled or finished since the claim.
    Skip,
    /// Close it without sending: with this status, for this reason, after this many attempts.
    Close(Closed, &'static str, i32),
    /// Send this.
    Send(Prepared),
}

/// How a delivery that is not sent ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Closed {
    /// Nothing is left to send (the event was pruned): `cancelled`, not a failure.
    Cancelled,
    /// It can never be sent (no secret signs it): `dead`, counted as a failure.
    Dead,
}

impl Closed {
    /// The stored `status`.
    const fn status(self) -> &'static str {
        match self {
            Self::Cancelled => "cancelled",
            Self::Dead => "dead",
        }
    }
}

/// Load a claimed delivery with its subscription and event, and sign it.
async fn prepare(
    pool: &PgPool,
    id: i32,
    clock: &(dyn Fn() -> Timestamp + Sync),
) -> Result<Loaded, sqlx::Error> {
    // The event is a left join: it may have been pruned since the delivery was made.
    let Some(row) = sqlx::query!(
        "SELECT d.attempts, d.event_id, d.subscription_id AS sub, s.pid AS sub_pid, s.url, \
                s.secret, s.previous_secret, s.previous_secret_expires_at, \
                o.entity AS \"entity?\", o.kind AS \"kind?\", o.entity_pid AS \"entity_pid?\", \
                o.occurred_at AS \"occurred_at?\" \
         FROM webhook_deliveries d \
         JOIN webhook_subscriptions s ON s.id = d.subscription_id \
         LEFT JOIN event_outbox o ON o.event_id = d.event_id \
         WHERE d.id = $1 AND d.status = 'pending'",
        id
    )
    .fetch_optional(pool)
    .await?
    else {
        return Ok(Loaded::Skip);
    };
    let attempts = row.attempts;
    let event_id = row.event_id;
    let (Some(entity), Some(kind), Some(entity_pid), Some(occurred_at)) =
        (row.entity, row.kind, row.entity_pid, row.occurred_at)
    else {
        return Ok(Loaded::Close(
            Closed::Cancelled,
            "the event is gone",
            attempts,
        ));
    };

    let mut secrets: Vec<String> = Vec::new();
    if let Ok(secret) = crate::crypto::open(&row.secret) {
        secrets.push(secret);
    }
    let now = clock();
    let previous_valid = row
        .previous_secret_expires_at
        .is_some_and(|until| until > now);
    if previous_valid
        && let Some(sealed) = &row.previous_secret
        && let Ok(secret) = crate::crypto::open(sealed)
    {
        secrets.push(secret);
    }
    let body = rules::body(event_id, &entity, &kind, entity_pid, occurred_at);
    let timestamp = now.as_second();
    let refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let Ok(signature) = rules::signature_header(&refs, &event_id.to_string(), timestamp, &body)
    else {
        return Ok(Loaded::Close(
            Closed::Dead,
            "no usable signing secret",
            attempts.tally(1),
        ));
    };
    Ok(Loaded::Send(Prepared {
        attempts,
        subscription: row.sub,
        subscription_pid: row.sub_pid,
        url: row.url,
        headers: vec![
            ("content-type", "application/json".to_string()),
            ("webhook-id", event_id.to_string()),
            ("webhook-timestamp", timestamp.to_string()),
            ("webhook-signature", signature),
        ],
        body,
    }))
}

/// Send one claimed delivery and record what happened.
async fn send_one(
    pool: &PgPool,
    sender: &dyn Sender,
    claim: Claim,
    clock: &(dyn Fn() -> Timestamp + Sync),
    report: &mut Report,
) -> Result<(), sqlx::Error> {
    let id = claim.id;
    // What a result that is not a receiver's acceptance may be written over: this claim only.
    let held = Some(claim.until);
    let prepared = match prepare(pool, id, clock).await? {
        Loaded::Skip => return Ok(()),
        Loaded::Close(closed, why, attempts) => {
            if closed == Closed::Dead {
                report.dead = report.dead.tally(1);
            }
            return finish(pool, id, closed.status(), attempts, None, Some(why), held).await;
        }
        Loaded::Send(prepared) => prepared,
    };
    // CRM-R106: a subscription made before the list, or a list changed since, is not sent to an
    // undeclared host. The delivery is dead (a retry would meet the same list) and audited.
    if let Some(host) = crate::rules::residency::host_of(&prepared.url)
        && !crate::residency::permits(&host)
    {
        report.dead = report.dead.tally(1);
        let why = format!("{host} is not a declared outside host (CRM-R106)");
        finish(pool, id, "dead", prepared.attempts, None, Some(&why), held).await?;
        let mut txn = pool.begin().await?;
        Audit::record_on(
            &mut txn,
            "webhook_subscription",
            prepared.subscription_pid,
            "webhook_refused_undeclared_host",
            None,
            Some(serde_json::json!({ "host": host })),
        )
        .await?;
        return txn.commit().await;
    }
    report.attempted = report.attempted.tally(1);
    let attempts = prepared.attempts.tally(1_i32);
    let outcome = tokio::time::timeout(
        SEND_TIMEOUT,
        sender.post(&prepared.url, &prepared.headers, prepared.body.clone()),
    )
    .await
    .unwrap_or_else(|_| Outcome::Failed("timed out".into()));
    let now = clock();
    match outcome {
        Outcome::Status(code) if (200..300).contains(&code) => {
            report.delivered = report.delivered.tally(1);
            finish(pool, id, "delivered", attempts, Some(code), None, None).await
        }
        Outcome::Status(410) => {
            report.subscriptions_disabled = report.subscriptions_disabled.tally(1);
            disable_gone(pool, id, attempts, &prepared, now).await
        }
        failure => {
            let (status, why) = match failure {
                Outcome::Status(code) => (Some(code), format!("the receiver answered {code}")),
                Outcome::Failed(why) => (None, why),
            };
            if let Some(delay) = rules::retry_delay_seconds(attempts) {
                report.retrying = report.retrying.tally(1);
                // RETRY-NEXT-1: the delay is at most a day; a retry time out of range is `now`.
                let next = now
                    .checked_add(jiff::SignedDuration::from_secs(delay))
                    .unwrap_or(now);
                let mut conn = pool.acquire().await?;
                record_attempt(
                    &mut conn,
                    id,
                    "pending",
                    attempts,
                    status,
                    Some(&why),
                    Some(next),
                    held,
                )
                .await
            } else {
                report.dead = report.dead.tally(1);
                finish(pool, id, "dead", attempts, status, Some(&why), held).await
            }
        }
    }
}

/// A `410 Gone`: the receiver does not want these any more. Disable the subscription, cancel what
/// is queued for it, and audit.
async fn disable_gone(
    pool: &PgPool,
    id: i32,
    attempts: i32,
    prepared: &Prepared,
    now: Timestamp,
) -> Result<(), sqlx::Error> {
    const WHY: &str = "the receiver answered 410 Gone";
    let mut txn = pool.begin().await?;
    sqlx::query!(
        "UPDATE webhook_subscriptions SET enabled = FALSE, disabled_at = $2, \
         disabled_reason = $3, updated_at = $2 WHERE id = $1 AND enabled",
        prepared.subscription,
        now,
        WHY,
    )
    .execute(&mut *txn)
    .await?;
    cancel_pending(&mut txn, prepared.subscription, WHY).await?;
    record_attempt(
        &mut txn,
        id,
        "cancelled",
        attempts,
        Some(410),
        Some(WHY),
        None,
        None,
    )
    .await?;
    Audit::record_on(
        &mut txn,
        "webhook_subscription",
        prepared.subscription_pid,
        "webhook_subscription_disabled",
        None,
        Some(serde_json::json!({ "reason": "410 Gone" })),
    )
    .await?;
    txn.commit().await
}

/// Mark a delivery finished (delivered, dead or cancelled).
async fn finish(
    pool: &PgPool,
    id: i32,
    status: &str,
    attempts: i32,
    code: Option<u16>,
    why: Option<&str>,
    held: Option<Timestamp>,
) -> Result<(), sqlx::Error> {
    let mut conn = pool.acquire().await?;
    record_attempt(&mut conn, id, status, attempts, code, why, None, held).await
}

/// Write a result, never over a delivery already `delivered`; with `held`, only while that claim
/// still stands.
#[expect(clippy::too_many_arguments, reason = "one column each, and the claim")]
async fn record_attempt(
    conn: &mut PgConnection,
    id: i32,
    status: &str,
    attempts: i32,
    code: Option<u16>,
    why: Option<&str>,
    next: Option<Timestamp>,
    held: Option<Timestamp>,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE webhook_deliveries SET status = $2::text, attempts = $3, last_status = $4, \
         last_error = $5, next_attempt_at = COALESCE($6, next_attempt_at), \
         delivered_at = CASE WHEN $2::text = 'delivered' THEN CURRENT_TIMESTAMP ELSE delivered_at END, \
         updated_at = CURRENT_TIMESTAMP WHERE id = $1 AND status <> 'delivered' \
         AND ($7::timestamptz IS NULL OR (status = 'pending' AND next_attempt_at = $7))",
        id,
        status,
        attempts,
        code.map(i32::from),
        why,
        next,
        held,
    )
    .execute(conn)
    .await
    .map(|_| ())
}

/// Cancel the queued deliveries of one subscription; returns how many.
///
/// # Errors
///
/// A database error.
pub async fn cancel_pending(
    conn: &mut PgConnection,
    subscription_id: i32,
    why: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query!(
        "UPDATE webhook_deliveries SET status = 'cancelled', last_error = $2, \
         updated_at = CURRENT_TIMESTAMP WHERE status = 'pending' AND subscription_id = $1",
        subscription_id,
        why,
    )
    .execute(conn)
    .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::Closed;

    /// A pruned event cancels the delivery; a delivery nothing can sign is dead. The two are told
    /// apart by the variant, never by the reason's wording.
    #[test]
    fn a_closed_delivery_is_stored_as_cancelled_or_dead() {
        assert_eq!(Closed::Cancelled.status(), "cancelled");
        assert_eq!(Closed::Dead.status(), "dead");
    }
}
