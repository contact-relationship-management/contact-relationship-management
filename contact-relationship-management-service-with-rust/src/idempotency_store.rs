//! The Postgres side of idempotency keys (CRM-T52): claim a key, look up what
//! an earlier attempt left, record its result, or forget it. The rules are in
//! [`crate::idempotency`]; the middleware that uses these is in `app.rs`.
//!
//! The row is guarded by the `(scope, key)` primary key, so the guarantee
//! holds across replicas.
//!
//! A stored answer repeats what its caller was shown, a sealed column's text included, so it is
//! sealed with the field keyring as those columns are (CRM-T427).

use crate::models::encrypted::EncryptedText;
use crate::rules::absent::OrEmpty;
use crate::time::Timestamp;
use sqlx::{PgConnection, PgPool};

/// One request's hold on a key. `at` is when it was taken: a later takeover of the same key has a
/// different time, so this hold can no longer mark, record or forget it.
#[derive(Debug, Clone)]
pub struct Claim {
    scope: String,
    key: String,
    at: Timestamp,
}

tokio::task_local! {
    static CLAIM: Claim;
}

/// Run a request holding `claim`, so that a change it commits is marked on the key
/// ([`mark_committed`]).
pub async fn holding<F: std::future::Future>(claim: Claim, request: F) -> F::Output {
    CLAIM.scope(claim, request).await
}

/// Called inside the transaction of a change (by the audit write every change makes): mark the key
/// of the request making it, so the mark commits or rolls back with the change. Does nothing for a
/// request without a key.
///
/// # Errors
///
/// When the statement fails, or another request has taken the key over: the change must then not
/// commit, because the newer request is making it.
pub async fn mark_committed(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    let Ok(claim) = CLAIM.try_with(Clone::clone) else {
        return Ok(());
    };
    let marked = sqlx::query!(
        "UPDATE idempotency_keys SET state = 'committed'
         WHERE scope = $1 AND key = $2 AND created_at = $3 AND state <> 'done'",
        claim.scope,
        claim.key,
        claim.at,
    )
    .execute(conn)
    .await?;
    if marked.rows_affected() == 0 {
        return Err(sqlx::Error::Protocol(
            "the idempotency key was taken over by a later request".to_string(),
        ));
    }
    Ok(())
}

/// The state [`lookup`] gives a finished request whose stored response cannot be opened.
pub const UNREADABLE: &str = "unreadable";

/// What an earlier attempt with the same key left behind.
#[derive(Debug)]
pub struct Stored {
    /// Fingerprint of the request that claimed the key.
    pub fingerprint: String,
    /// `in_progress`, `committed` (a change was made, no response stored), `done`, or
    /// [`UNREADABLE`]: done, and sealed under a key this service no longer has.
    pub state: String,
    /// The key was claimed more than 2 minutes ago.
    pub stale: bool,
    /// The stored response status (when `done`).
    pub status: i32,
    /// The stored response `Content-Type`, if there was one.
    pub content_type: Option<String>,
    /// The stored response body.
    pub body: String,
}

/// Claim the key for this request. An expired row, or one whose first attempt
/// crashed before changing anything (still `in_progress` after 2 minutes), is taken
/// over; anything else, including a `committed` row, leaves the existing row alone. `Some` when this
/// request now owns the key.
///
/// # Errors
///
/// When the store cannot be reached.
pub async fn claim(
    db: &PgPool,
    scope: &str,
    key: &str,
    fingerprint: &str,
) -> Result<Option<Claim>, sqlx::Error> {
    let claimed = sqlx::query!(
        r#"INSERT INTO idempotency_keys (scope, key, fingerprint, state)
           VALUES ($1, $2, $3, 'in_progress')
           ON CONFLICT (scope, key) DO UPDATE SET fingerprint = EXCLUDED.fingerprint,
             state = 'in_progress', status = NULL, content_type = NULL, body = NULL,
             created_at = now()
           WHERE idempotency_keys.created_at < now() - interval '24 hours'
              OR (idempotency_keys.state = 'in_progress'
                  AND idempotency_keys.created_at < now() - interval '2 minutes')
           RETURNING created_at AS "at: Timestamp""#,
        scope,
        key,
        fingerprint,
    )
    .fetch_optional(db)
    .await?;
    Ok(claimed.map(|row| Claim {
        scope: scope.to_string(),
        key: key.to_string(),
        at: row.at,
    }))
}

/// The row an earlier attempt left, or `None` if it was forgotten in between.
/// A first attempt still running has no response yet, so it reads as status 200 and an empty body.
/// A response kept before responses were sealed is plain text and reads as it is; one that cannot be
/// opened reads as [`UNREADABLE`] with an empty body, never as its sealed text.
///
/// # Errors
///
/// When the store cannot be reached.
pub async fn lookup(db: &PgPool, scope: &str, key: &str) -> Result<Option<Stored>, sqlx::Error> {
    let row = sqlx::query!(
        r#"SELECT fingerprint, state, status, content_type, body,
                  created_at < now() - interval '2 minutes' AS "stale!"
         FROM idempotency_keys WHERE scope = $1 AND key = $2"#,
        scope,
        key,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| {
        let (state, body) = match crate::crypto::open(&row.body.or_empty()) {
            Ok(body) => (row.state, body),
            Err(error) => {
                tracing::error!(%error, "a stored idempotent response cannot be opened");
                (UNREADABLE.to_string(), String::new())
            }
        };
        Stored {
            fingerprint: row.fingerprint,
            state,
            stale: row.stale,
            status: row.status.unwrap_or(200_i32),
            content_type: row.content_type,
            body,
        }
    }))
}

/// Store the response, sealed, so a retry replays it.
///
/// # Errors
///
/// When the store cannot be reached, or the response cannot be sealed.
pub async fn record(
    db: &PgPool,
    claim: &Claim,
    status: u16,
    content_type: Option<String>,
    body: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE idempotency_keys SET state = 'done', status = $4, content_type = $5,
         body = $6 WHERE scope = $1 AND key = $2 AND created_at = $3",
        claim.scope,
        claim.key,
        claim.at,
        i32::from(status),
        content_type,
        EncryptedText(body.to_string()) as _,
    )
    .execute(db)
    .await
    .map(|_| ())
}

/// Forget the key, so a retry runs again. With `keep_committed`, a key whose request committed a
/// change stays: its retry must not make the change again.
///
/// # Errors
///
/// When the store cannot be reached.
pub async fn forget(db: &PgPool, claim: &Claim, keep_committed: bool) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "DELETE FROM idempotency_keys WHERE scope = $1 AND key = $2 AND created_at = $3
         AND NOT ($4 AND state = 'committed')",
        claim.scope,
        claim.key,
        claim.at,
        keep_committed,
    )
    .execute(db)
    .await
    .map(|_| ())
}
