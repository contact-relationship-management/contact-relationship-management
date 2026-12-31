//! Per-recipient delivery state for campaign email (CRM-T39).
//!
//! A row per `(campaign, contact)` is the idempotency key of a send: a run
//! claims each row with one atomic statement at its turn, so two runs at once, or a retry
//! after a crash, never mail the same contact twice (a crash between the
//! provider accepting a message and the row being marked `sent` can still
//! produce one duplicate, which is the usual at-least-once trade-off).
//!
//! States: `pending` (to do), `sending` (claimed), `sent` (the provider
//! accepted it), `failed` (retried while the error is transient and attempts
//! remain), `no_address` and `suppressed` (the contact could not be mailed this
//! time; both are tried again on the next run and do not block completion).
//!
//! On `sqlx` since CRM-T211 (CRM-D24): every statement is checked, and the two limits are bound,
//! not written into the SQL.

use std::collections::BTreeMap;

use axa::prelude::*;
use sqlx::{PgConnection, PgExecutor};
use uuid::Uuid;

use crate::models::_entities::contacts;

/// A transient failure is retried at most this many times.
pub const MAX_ATTEMPTS: i32 = 5;

/// A `sending` row not touched for this long is taken to be abandoned.
pub const ABANDONED_MINUTES: i32 = 10;

/// Diagnostic for a new claim. The hand-off flag determines recovery.
pub const NOT_YET_HANDED_OFF: &str = "claimed; not yet handed to the provider";

/// Diagnostic for a claim handed to the provider and awaiting settlement.
pub const HANDED_OFF: &str = "handed to the provider; outcome not yet recorded";

/// Why a campaign's delivery with an unknown outcome was not sent again (CRM-T380).
pub const UNKNOWN_NOT_RESENT: &str = "permanent: outcome unknown; the run stopped during the hand-off, and the campaign does not resend";

/// A claimed delivery.
#[derive(Debug, Clone, Copy)]
pub struct Claimed {
    /// The `email_deliveries.id`.
    pub id: i32,
    /// The contact to mail.
    pub contact_pid: Uuid,
    /// Which attempt on the row this claim is. A later claim of the same row has a higher one, so
    /// this claim can then neither hand the message off nor settle the row (CRM-T395).
    pub attempt: i32,
}

/// Make sure a pending row exists for each contact. Existing rows are kept.
///
/// # Errors
///
/// When a statement fails.
pub async fn ensure_rows(
    conn: &mut PgConnection,
    campaign_pid: Uuid,
    contacts: &[Uuid],
) -> Result<()> {
    // One statement for the whole audience, whatever its size (CRM-T399).
    sqlx::query!(
        "INSERT INTO email_deliveries (pid, campaign_pid, contact_pid) \
         SELECT gen_random_uuid(), $1, contact_pid FROM UNNEST($2::uuid[]) AS audience (contact_pid) \
         ON CONFLICT (campaign_pid, contact_pid) WHERE superseded_by_merge_pid IS NULL \
         DO NOTHING",
        campaign_pid,
        contacts,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Fix who a campaign is for, at its first run (CRM-T399; the owner's decision, 2026-12-24): record a
/// pending row for each contact unless the first selection (even an empty one) has committed.
/// Someone who comes to match the segment later is not added. The campaign lock lets only
/// one of two concurrent runs fix the list.
///
/// # Errors
///
/// When a statement fails.
pub async fn fix_audience(
    pool: &sqlx::PgPool,
    campaign_pid: Uuid,
    contacts: &[Uuid],
) -> Result<()> {
    let mut txn = pool.begin().await?;
    // A concurrent UPDATE rechecks the predicate after waiting on this row.
    let first = sqlx::query!(
        "UPDATE campaigns SET audience_fixed = true WHERE pid = $1 AND deleted_at IS NULL AND NOT audience_fixed",
        campaign_pid,
    ).execute(&mut *txn).await?;
    if first.rows_affected() == 1 {
        ensure_rows(&mut txn, campaign_pid, contacts).await?;
    }
    txn.commit().await?;
    Ok(())
}

/// Give back a claim that was not handed to the provider, because the campaign stopped running
/// (CRM-T394). Only this run's own live claim changes: a row settled, or taken up by a later run,
/// is left alone (CRM-T395).
///
/// # Errors
///
/// When the statement fails.
pub async fn release<'e>(db: impl PgExecutor<'e>, claim: &Claimed) -> Result<()> {
    sqlx::query!(
        "UPDATE email_deliveries SET state = 'pending', \
           error = 'released: the campaign was not running at the hand-off', updated_at = now() \
         WHERE id = $1 AND attempts = $2 AND state = 'sending'",
        claim.id,
        claim.attempt,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// How many rows have not been tried in this run: `pending` ones. A run goes on while there are
/// any; rows that failed, had no address or were suppressed wait for a later run (CRM-T396).
///
/// # Errors
///
/// When the query fails.
pub async fn pending<'e>(db: impl PgExecutor<'e>, campaign_pid: Uuid) -> Result<i64> {
    Ok(sqlx::query_scalar!(
        "SELECT COUNT(*) AS \"n!\" FROM email_deliveries \
         WHERE campaign_pid = $1 AND superseded_by_merge_pid IS NULL AND state = 'pending'",
        campaign_pid,
    )
    .fetch_one(db)
    .await?)
}

/// A delivery that still needs a send, not yet claimed.
#[derive(Debug, Clone, Copy)]
pub struct Due {
    /// Contact to recheck against the segment in this batch.
    pub contact_pid: Uuid,
    /// The `email_deliveries.id`.
    pub id: i32,
    /// The attempts on the row when it was listed.
    pub attempts: i32,
}

/// List up to `limit` rows that still need a send: pending ones first, then those a send failed for,
/// then those with no address or a reason not to send, each kind by the longest since it was last
/// tried, so that none waits for ever behind a full batch of others (CRM-T426). Nothing is claimed: each is
/// claimed at its own turn with [`claim`], so a run that is lost or slow holds one row, not a batch
/// (CRM-T395).
///
/// A claim abandoned before its hand-off is listed again. One abandoned at or after it has an
/// unknown outcome, and is listed only when the campaign's `unknown_outcome` is `resend`
/// (CRM-T380); otherwise [`give_up_unknown`] settles it.
///
/// # Errors
///
/// When the query fails.
pub async fn due<'e>(db: impl PgExecutor<'e>, campaign_pid: Uuid, limit: i64) -> Result<Vec<Due>> {
    Ok(sqlx::query_as!(
        Due,
        "SELECT id, contact_pid, attempts FROM email_deliveries d \
         WHERE campaign_pid = $1 AND crm_delivery_due(d, $3, $4) \
         ORDER BY CASE state WHEN 'pending' THEN 0 WHEN 'failed' THEN 1 WHEN 'sending' THEN 1 \
           ELSE 2 END, CASE WHEN state <> 'pending' THEN updated_at END, id LIMIT $2",
        campaign_pid,
        limit,
        MAX_ATTEMPTS,
        ABANDONED_MINUTES,
    )
    .fetch_all(db)
    .await?)
}

/// Claim one listed row, if nobody has claimed it since it was listed and it still needs a send.
/// `None` when another run took it or it was settled: of two runs at once, one gets the row.
///
/// The conditions are those of [`due`], read again on the live row.
///
/// # Errors
///
/// When the statement fails.
pub async fn claim<'e>(
    db: impl PgExecutor<'e>,
    campaign_pid: Uuid,
    due: Due,
) -> Result<Option<Claimed>> {
    Ok(sqlx::query_as!(
        Claimed,
        "UPDATE email_deliveries d SET state = 'sending', attempts = attempts + 1, \
           handed_off = false, failure_kind = NULL, error = $6, updated_at = now() \
         WHERE id = $2 AND attempts = $3 AND campaign_pid = $1 AND crm_delivery_due(d, $4, $5) \
         RETURNING id, contact_pid, attempts AS attempt",
        campaign_pid,
        due.id,
        due.attempts,
        MAX_ATTEMPTS,
        ABANDONED_MINUTES,
        NOT_YET_HANDED_OFF,
    )
    .fetch_optional(db)
    .await?)
}

/// Settle as failed every delivery of a `do_not_resend` campaign whose claim was abandoned at or
/// after its hand-off, or whose provider's answer was lost while the rule was still `resend`
/// (CRM-T426): the message may have gone, so it is not sent again (CRM-T380). Returns how many. A
/// `resend` campaign's are left for [`claim`] to take up.
///
/// # Errors
///
/// When the statement fails.
pub async fn give_up_unknown<'e>(db: impl PgExecutor<'e>, campaign_pid: Uuid) -> Result<u64> {
    let given_up = sqlx::query!(
        "UPDATE email_deliveries d SET state = 'failed', failure_kind = 'unknown_final', error = $3, updated_at = now() \
         FROM campaigns c \
         WHERE c.pid = $1 AND c.deleted_at IS NULL AND c.unknown_outcome = 'do_not_resend' \
           AND d.campaign_pid = $1 AND d.superseded_by_merge_pid IS NULL \
           AND ((d.state = 'sending' AND d.updated_at < now() - make_interval(mins => $2) \
                 AND d.handed_off) \
                OR (d.state = 'failed' AND d.failure_kind = 'unknown'))",
        campaign_pid,
        ABANDONED_MINUTES,
        UNKNOWN_NOT_RESENT,
    )
    .execute(db)
    .await?;
    Ok(given_up.rows_affected())
}

/// Say that this claim is about to hand the message `message_id` to the provider: the row records
/// the hand-off ([`HANDED_OFF`]) and the id, keeping the id of a copy handed over before, so that an
/// event for any of them finds the delivery whatever becomes of this run (CRM-T426), and so that if the run is lost from here its outcome is known to be unknown
/// (CRM-T380), and its abandonment clock starts again from now, so the time the address lookup took does not
/// count against the send. `false` when the claim is no longer the live one (a later run took the row up,
/// it was settled or released, or a merge gave the send slot to another row): the message must then not be sent by this run (CRM-T395).
///
/// # Errors
///
/// When the statement fails.
pub async fn hold<'e>(db: impl PgExecutor<'e>, claim: &Claimed, message_id: &str) -> Result<bool> {
    let held = sqlx::query!(
        "UPDATE email_deliveries SET handed_off = true, error = $3, updated_at = now(), message_id = $4, \
           past_message_ids = CASE WHEN message_id <> $4::varchar \
             THEN array_append(past_message_ids, message_id) ELSE past_message_ids END \
         WHERE id = $1 AND attempts = $2 AND state = 'sending' AND superseded_by_merge_pid IS NULL",
        claim.id,
        claim.attempt,
        HANDED_OFF,
        message_id,
    )
    .execute(db)
    .await?;
    Ok(held.rows_affected() == 1)
}

/// A settlement determines retry eligibility independently of the diagnostic text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settlement {
    /// Held before hand-off.
    Pending,
    /// Accepted by the provider.
    Sent,
    /// Excluded by policy.
    Suppressed,
    /// No recipient address available.
    NoAddress,
    /// Safe to retry within the attempt budget.
    Transient,
    /// Definitive refusal.
    Permanent,
    /// Possibly accepted, subject to campaign policy.
    Unknown,
    /// Possibly accepted and closed to retries.
    UnknownFinal,
}

impl Settlement {
    fn columns(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Pending => ("pending", None),
            Self::Sent => ("sent", None),
            Self::Suppressed => ("suppressed", None),
            Self::NoAddress => ("no_address", None),
            Self::Transient => ("failed", Some("transient")),
            Self::Permanent => ("failed", Some("permanent")),
            Self::Unknown => ("failed", Some("unknown")),
            Self::UnknownFinal => ("failed", Some("unknown_final")),
        }
    }
}

/// Record the outcome of a campaign's claimed row, if this claim is still the live one. With no
/// `message_id` the row keeps the one of its last hand-off. `false`
/// when it is not: a later run holds the row, and nothing was written (CRM-T395).
///
/// # Errors
///
/// When the statement fails.
pub async fn settle_claim<'e>(
    db: impl PgExecutor<'e>,
    claim: &Claimed,
    settlement: Settlement,
    message_id: Option<&str>,
    error: Option<&str>,
) -> Result<bool> {
    let (state, failure) = settlement.columns();
    let settled = sqlx::query!(
        "UPDATE email_deliveries SET failure_kind = $7, state = $3, message_id = COALESCE($4, message_id), error = $5, \
           sent_at = CASE WHEN $6 THEN now() ELSE sent_at END, updated_at = now() \
         WHERE id = $1 AND attempts = $2 AND state = 'sending'",
        claim.id,
        claim.attempt,
        state,
        message_id,
        error,
        state == "sent",
        failure,
    )
    .execute(db)
    .await?;
    Ok(settled.rows_affected() == 1)
}

/// Record the outcome of one row by its id alone, as a nurture step does (it carries its own
/// attempt check). With no `message_id` the row keeps the one of its last hand-off. A campaign run
/// uses [`settle_claim`].
///
/// # Errors
///
/// When the statement fails.
pub async fn settle<'e>(
    db: impl PgExecutor<'e>,
    id: i32,
    settlement: Settlement,
    message_id: Option<&str>,
    error: Option<&str>,
) -> Result<()> {
    let (state, failure) = settlement.columns();
    sqlx::query!(
        "UPDATE email_deliveries SET failure_kind = $6, state = $2, message_id = COALESCE($3, message_id), error = $4, \
           sent_at = CASE WHEN $5 THEN now() ELSE sent_at END, updated_at = now() \
         WHERE id = $1",
        id,
        state,
        message_id,
        error,
        state == "sent",
        failure,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Record the consent decision made for this delivery. The value is a snapshot of the resolved
/// profile and basis, so later profile edits do not rewrite why this attempt sent or stopped.
///
/// # Errors
///
/// When the statement fails.
pub async fn note_basis<'e>(
    db: impl PgExecutor<'e>,
    id: i32,
    basis: &serde_json::Value,
) -> Result<()> {
    sqlx::query!(
        "UPDATE email_deliveries SET basis = $2, updated_at = now() WHERE id = $1",
        id,
        basis,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Record the consent decision for a campaign's claimed row, if this claim is still the live one.
/// `false` when a later run holds the row: nothing is written, so a stale run cannot replace the
/// basis the live run sends on (CRM-T395).
///
/// # Errors
///
/// When the statement fails.
pub async fn note_claim_basis<'e>(
    db: impl PgExecutor<'e>,
    claim: &Claimed,
    basis: &serde_json::Value,
) -> Result<bool> {
    let noted = sqlx::query!(
        "UPDATE email_deliveries SET basis = $3, updated_at = now() \
         WHERE id = $1 AND attempts = $2 AND state = 'sending'",
        claim.id,
        claim.attempt,
        basis,
    )
    .execute(db)
    .await?;
    Ok(noted.rows_affected() == 1)
}

/// Rows per state for a campaign.
///
/// # Errors
///
/// When the query fails.
pub async fn summary<'e>(
    db: impl PgExecutor<'e>,
    campaign_pid: Uuid,
) -> Result<BTreeMap<String, i64>> {
    Ok(sqlx::query!(
        "SELECT state, COUNT(*) AS \"n!\" FROM email_deliveries \
         WHERE campaign_pid = $1 AND (superseded_by_merge_pid IS NULL OR state = 'sent') \
         GROUP BY state",
        campaign_pid,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|row| (row.state, row.n))
    .collect())
}

/// How many rows a further run could still send: pending, claimed, or failed
/// with a transient error and attempts left. A claim abandoned after its hand-off counts only when
/// the campaign resends an unknown outcome (CRM-T380).
///
/// # Errors
///
/// When the query fails.
pub async fn retriable<'e>(db: impl PgExecutor<'e>, campaign_pid: Uuid) -> Result<i64> {
    Ok(sqlx::query_scalar!(
        "SELECT COUNT(*) AS \"n!\" FROM email_deliveries d \
         WHERE campaign_pid = $1 AND superseded_by_merge_pid IS NULL \
           AND state NOT IN ('no_address', 'suppressed') \
           AND (crm_delivery_due(d, $2, $3) OR \
                (state = 'sending' AND updated_at >= now() - make_interval(mins => $3)))",
        campaign_pid,
        MAX_ATTEMPTS,
        ABANDONED_MINUTES,
    )
    .fetch_one(db)
    .await?)
}

/// Both forms of suppression for a preview, in one query. Keep the two arrays
/// aligned, including when the deployment retains no fingerprints.
pub(crate) async fn suppressed_among(
    pool: &sqlx::PgPool,
    contacts: &[contacts::Model],
) -> Result<std::collections::HashSet<Uuid>> {
    let settings = crate::settings::current();
    let key = settings.do_not_contact_key.as_deref();
    let (pids, prints): (Vec<Uuid>, Vec<Option<String>>) = contacts
        .iter()
        .map(|c| {
            (
                c.pid,
                key.and_then(|k| crate::do_not_contact::fingerprint(k, &c.person_ref)),
            )
        })
        .unzip();
    Ok(sqlx::query_scalar!(
        "SELECT p.pid AS \"pid!\" FROM unnest($1::uuid[], $2::varchar[]) AS p(pid, fingerprint) \
         WHERE EXISTS (SELECT 1 FROM email_suppressions e WHERE e.contact_pid = p.pid) \
            OR EXISTS (SELECT 1 FROM do_not_contact_fingerprints d WHERE d.fingerprint = p.fingerprint)",
        &pids,
        &prints as _,
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect())
}

/// Whether the contact is sent no marketing whatever their consent: see [`suppression`].
///
/// # Errors
///
/// When a query fails.
pub async fn is_suppressed(conn: &mut PgConnection, contact: &contacts::Model) -> Result<bool> {
    Ok(suppression(conn, contact).await?.is_some())
}

/// Why the contact is sent no marketing whatever their consent, and since when: a hard bounce or a
/// complaint was reported for the mailbox, or the person was erased after asking not to be contacted
/// ([`crate::do_not_contact`]).
///
/// # Errors
///
/// When a query fails.
pub async fn suppression(
    conn: &mut PgConnection,
    contact: &contacts::Model,
) -> Result<Option<(String, crate::time::Timestamp)>> {
    let mailbox = sqlx::query!(
        "SELECT reason, created_at FROM email_suppressions WHERE contact_pid = $1",
        contact.pid,
    )
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(row) = mailbox {
        return Ok(Some((row.reason, row.created_at)));
    }
    let person = std::slice::from_ref(&contact.person_ref);
    Ok(crate::do_not_contact::since(conn, person)
        .await?
        .map(|since| (crate::do_not_contact::REASON.to_string(), since)))
}

/// Lift everything [`suppression`] stops the contact for. Returns whether there was anything.
///
/// # Errors
///
/// When a statement fails.
pub async fn unsuppress(conn: &mut PgConnection, contact: &contacts::Model) -> Result<bool> {
    let done = sqlx::query!(
        "DELETE FROM email_suppressions WHERE contact_pid = $1",
        contact.pid,
    )
    .execute(&mut *conn)
    .await?;
    let lifted = crate::do_not_contact::lift(conn, &contact.person_ref).await?;
    Ok(lifted || done.rows_affected() > 0)
}

/// What a provider event did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventEffect {
    /// No delivery carries that message id.
    UnknownMessage,
    /// The same event for the same message was already recorded.
    Duplicate,
    /// Recorded; carries the contact when it must now be suppressed.
    Recorded {
        /// The contact the message was sent to.
        contact_pid: Uuid,
        /// The campaign it was sent for.
        campaign_pid: Uuid,
    },
}

/// Record one provider event once, for any copy handed over (CRM-T426). Returns what it matched;
/// the caller applies the consequences in the same transaction.
///
/// # Errors
///
/// When a statement fails.
pub async fn record_event(
    conn: &mut PgConnection,
    message_id: &str,
    event: &str,
) -> Result<EventEffect> {
    let Some(found) = sqlx::query!(
        "SELECT contact_pid, campaign_pid, \
           CASE WHEN provider_id = $1 THEN COALESCE(message_id, $1) ELSE $1 END AS \"message_id!\" \
         FROM email_deliveries \
         WHERE message_id = $1 OR provider_id = $1 OR past_message_ids @> ARRAY[$1::varchar] LIMIT 1",
        message_id,
    )
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(EventEffect::UnknownMessage);
    };
    // An event may name the message by the provider's id; record it under ours.
    let inserted = sqlx::query!(
        "INSERT INTO email_events (message_id, event) VALUES ($1, $2) \
         ON CONFLICT (message_id, event) DO NOTHING",
        found.message_id,
        event,
    )
    .execute(&mut *conn)
    .await?;
    if inserted.rows_affected() == 0 {
        return Ok(EventEffect::Duplicate);
    }
    Ok(EventEffect::Recorded {
        contact_pid: found.contact_pid,
        campaign_pid: found.campaign_pid,
    })
}

/// Remember the provider's own id for a sent row, so an event that names the
/// message by that id can find it.
///
/// # Errors
///
/// When the statement fails.
pub async fn note_provider_id<'e>(
    db: impl PgExecutor<'e>,
    id: i32,
    provider_id: &str,
) -> Result<()> {
    sqlx::query!(
        "UPDATE email_deliveries SET provider_id = $2 WHERE id = $1",
        id,
        provider_id,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Put a contact on the suppression list (idempotent).
///
/// # Errors
///
/// When the statement fails.
pub async fn suppress<'e>(db: impl PgExecutor<'e>, contact_pid: Uuid, reason: &str) -> Result<()> {
    sqlx::query!(
        "INSERT INTO email_suppressions (contact_pid, reason) VALUES ($1, $2) \
         ON CONFLICT (contact_pid) DO NOTHING",
        contact_pid,
        reason,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The contact and the campaign (or nurture step) a message was sent for, by our message id (of any
/// copy handed over) or the provider's.
///
/// # Errors
///
/// When the statement fails.
pub async fn find_message<'e>(
    db: impl PgExecutor<'e>,
    message_id: &str,
) -> Result<Option<(Uuid, Uuid)>> {
    Ok(sqlx::query!(
        "SELECT contact_pid, campaign_pid FROM email_deliveries \
         WHERE message_id = $1 OR provider_id = $1 OR past_message_ids @> ARRAY[$1::varchar] LIMIT 1",
        message_id,
    )
    .fetch_optional(db)
    .await?
    .map(|row| (row.contact_pid, row.campaign_pid)))
}

/// Count one first open or click on the campaign (a nurture step has no counter, so nothing
/// changes for one). A deleted campaign still counts what its mail did, as it always has.
///
/// # Errors
///
/// When the statement fails.
pub async fn count_engagement<'e>(
    db: impl PgExecutor<'e>,
    campaign_pid: Uuid,
    event: &str,
) -> Result<()> {
    // One checked statement per counter, in place of a column name written into the SQL.
    if event == "opened" {
        sqlx::query!(
            "UPDATE campaigns SET opened = opened + 1 WHERE pid = $1 \
             /* whatever deleted_at holds: the mail went out */",
            campaign_pid,
        )
        .execute(db)
        .await?;
    } else {
        sqlx::query!(
            "UPDATE campaigns SET clicked = clicked + 1 WHERE pid = $1 \
             /* whatever deleted_at holds: the mail went out */",
            campaign_pid,
        )
        .execute(db)
        .await?;
    }
    Ok(())
}

/// Count one confirmed delivery on the campaign, deleted or not, as [`count_engagement`] does.
///
/// # Errors
///
/// When the statement fails.
pub async fn count_delivered<'e>(db: impl PgExecutor<'e>, campaign_pid: Uuid) -> Result<()> {
    sqlx::query!(
        "UPDATE campaigns SET delivered = delivered + 1 WHERE pid = $1 \
         /* whatever deleted_at holds: the mail went out */",
        campaign_pid,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The row for one `(campaign or nurture step, contact)` pair, created if
/// missing: `(id, state, message_id)`.
///
/// # Errors
///
/// When a statement fails.
pub async fn row_for(
    conn: &mut PgConnection,
    owner_pid: Uuid,
    contact_pid: Uuid,
) -> Result<(i32, String, Option<String>)> {
    ensure_rows(conn, owner_pid, &[contact_pid]).await?;
    existing_row(conn, owner_pid, contact_pid)
        .await?
        .ok_or_else(|| Error::string("delivery row vanished"))
}

/// Read an existing delivery without creating a pending send.
pub(crate) async fn existing_row(
    conn: &mut PgConnection,
    owner_pid: Uuid,
    contact_pid: Uuid,
) -> Result<Option<(i32, String, Option<String>)>> {
    Ok(sqlx::query!(
        "SELECT id, state, message_id FROM email_deliveries \
         WHERE campaign_pid = $1 AND contact_pid = $2 AND superseded_by_merge_pid IS NULL",
        owner_pid,
        contact_pid,
    )
    .fetch_optional(&mut *conn)
    .await?
    .map(|row| (row.id, row.state, row.message_id)))
}
