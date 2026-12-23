//! Single-use link tokens, kept only as a hash (CRM-R79).
//!
//! The links a person is mailed to **confirm** a subscription or to open their **preference
//! page** carry a random token. The token is made here, shown once (in the link), and never stored:
//! the database keeps its SHA-256, so a leaked copy of the table opens nothing. A token **works
//! once**: it is spent by the request that acts on it, in the same transaction as the act, so a
//! failed act leaves it unspent. Looking at a page does not spend it, because mail scanners follow
//! links. A token expires, and expired and spent rows are deleted after a week.
//!
//! The unsubscribe link is deliberately not one of these: it must work from any old message, so it
//! is a signed, stateless token (see [`crate::unsubscribe`]).
//!
//! On `sqlx` since CRM-T211 (CRM-D24).

use crate::time::Timestamp;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sqlx::PgExecutor;
use uuid::Uuid;

/// A confirmation link (double opt-in); `detail` is the purpose's index.
pub const CONFIRM: &str = "confirm";
/// A preference-page link; `detail` is unused.
pub const PREFERENCES: &str = "preferences";

/// How long after it expires or is spent a token's row is kept, in days.
pub const KEEP_DAYS: i64 = 7;

/// What a token was made for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The contact it names.
    pub contact: Uuid,
    /// The purpose index for a confirmation; `0` otherwise.
    pub detail: u8,
    /// When it stops working.
    pub expires_at: Timestamp,
}

/// A new random token: 256 bits from the operating system's generator, as 43 URL-safe characters.
#[must_use]
pub fn generate() -> String {
    let mut bytes = [0_u8; 32];
    bytes[..16].copy_from_slice(Uuid::new_v4().as_bytes());
    bytes[16..].copy_from_slice(Uuid::new_v4().as_bytes());
    URL_SAFE_NO_PAD.encode(bytes)
}

/// What the database keeps of a token: the lower-case hex of its SHA-256.
#[must_use]
pub fn hash(token: &str) -> String {
    crate::rules::digest::hex(&crate::rules::digest::sha256(&[token.as_bytes()]))
}

/// Whether `token` could be one of ours, so a path segment of any other shape never reaches the
/// database.
fn well_formed(token: &str) -> bool {
    token.len() == 43
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Make a token of `kind` for `contact`, valid until `expires_at`, and return it. This is the only
/// time the token itself exists here.
///
/// # Errors
///
/// When the row cannot be written.
pub async fn issue<'e>(
    db: impl PgExecutor<'e>,
    kind: &str,
    contact: Uuid,
    detail: u8,
    expires_at: Timestamp,
) -> Result<String, sqlx::Error> {
    let token = generate();
    sqlx::query!(
        "INSERT INTO link_tokens (token_hash, kind, contact_pid, detail, expires_at) \
         VALUES ($1, $2, $3, $4, $5)",
        hash(&token),
        kind,
        contact,
        i16::from(detail),
        expires_at,
    )
    .execute(db)
    .await?;
    Ok(token)
}

/// A token's row as stored.
struct Stored {
    contact_pid: Uuid,
    detail: i16,
    expires_at: Timestamp,
}

/// A stored detail outside 0 to 255 is invalid data, so reading it is an error (RCA-IN-6).
impl TryFrom<Stored> for Target {
    type Error = sqlx::Error;

    fn try_from(row: Stored) -> Result<Self, sqlx::Error> {
        Ok(Self {
            contact: row.contact_pid,
            detail: u8::try_from(row.detail).map_err(|e| sqlx::Error::Decode(Box::new(e)))?,
            expires_at: row.expires_at,
        })
    }
}

/// What an unspent, unexpired token of `kind` names, **without spending it**: for the page a link
/// opens, which must change nothing.
///
/// # Errors
///
/// When the database cannot be read.
pub async fn peek<'e>(
    db: impl PgExecutor<'e>,
    kind: &str,
    token: &str,
) -> Result<Option<Target>, sqlx::Error> {
    if !well_formed(token) {
        return Ok(None);
    }
    sqlx::query_as!(
        Stored,
        "SELECT contact_pid, detail, expires_at FROM link_tokens \
         WHERE token_hash = $1 AND kind = $2 AND used_at IS NULL AND expires_at > now()",
        hash(token),
        kind,
    )
    .fetch_optional(db)
    .await?
    .map(Target::try_from)
    .transpose()
}

/// Spend a token of `kind`: the one request that finds it unspent and unexpired gets what it names,
/// and every later one gets `None`. Call it inside the transaction of the act it allows.
///
/// # Errors
///
/// When the database cannot be written.
pub async fn consume<'e>(
    db: impl PgExecutor<'e>,
    kind: &str,
    token: &str,
) -> Result<Option<Target>, sqlx::Error> {
    if !well_formed(token) {
        return Ok(None);
    }
    sqlx::query_as!(
        Stored,
        "UPDATE link_tokens SET used_at = now() \
         WHERE token_hash = $1 AND kind = $2 AND used_at IS NULL AND expires_at > now() \
         RETURNING contact_pid, detail, expires_at",
        hash(token),
        kind,
    )
    .fetch_optional(db)
    .await?
    .map(Target::try_from)
    .transpose()
}

/// Spend every confirmation link outstanding for `contact` and `purpose`. A withdrawal does this
/// ([`crate::consents::exit_enrolments`]), so a link that still works was asked for after it, and
/// confirming by it is the person's own later choice (CRM-T426).
///
/// # Errors
///
/// When the database cannot be written.
pub async fn void_confirmations<'e>(
    db: impl PgExecutor<'e>,
    contact: Uuid,
    purpose: &str,
) -> Result<u64, sqlx::Error> {
    // A purpose that no link can name has none outstanding.
    let Some(detail) = crate::rules::tokens::PURPOSES
        .iter()
        .position(|p| *p == purpose)
        .and_then(|i| i16::try_from(i).ok())
    else {
        return Ok(0);
    };
    let done = sqlx::query!(
        "UPDATE link_tokens SET used_at = now() \
         WHERE contact_pid = $1 AND kind = $2 AND detail = $3 AND used_at IS NULL",
        contact,
        CONFIRM,
        detail,
    )
    .execute(db)
    .await?;
    Ok(done.rows_affected())
}

/// Delete the rows of tokens that expired or were spent more than [`KEEP_DAYS`] ago.
///
/// # Errors
///
/// When the database cannot be written.
pub async fn sweep<'e>(db: impl PgExecutor<'e>) -> Result<u64, sqlx::Error> {
    let days = i32::try_from(KEEP_DAYS).unwrap_or(i32::MAX);
    let done = sqlx::query!(
        "DELETE FROM link_tokens WHERE expires_at < now() - make_interval(days => $1) \
         OR used_at < now() - make_interval(days => $1)",
        days,
    )
    .execute(db)
    .await?;
    Ok(done.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stored detail outside 0 to 255 is an error, not 0 (RCA-IN-6).
    #[test]
    fn a_stored_detail_that_does_not_fit_is_an_error() {
        let row = |detail| Stored {
            contact_pid: Uuid::nil(),
            detail,
            expires_at: crate::clock::now(),
        };
        assert_eq!(Target::try_from(row(255)).unwrap().detail, 255);
        assert_eq!(Target::try_from(row(0)).unwrap().detail, 0);
        assert!(Target::try_from(row(256)).is_err());
        assert!(Target::try_from(row(-1)).is_err());
    }

    #[test]
    fn a_token_is_long_random_url_safe_and_never_repeats() {
        let a = generate();
        assert_eq!(a.len(), 43);
        assert!(well_formed(&a));
        assert_ne!(a, generate());
    }

    #[test]
    fn what_is_kept_is_a_hash_that_does_not_contain_the_token() {
        let token = generate();
        let kept = hash(&token);
        assert_eq!(kept.len(), 64);
        assert!(kept.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(!kept.contains(&token));
        assert_eq!(kept, hash(&token), "the same token always hashes the same");
        assert_ne!(kept, hash(&generate()));
        // A known value, so the hash cannot change by accident: SHA-256 of "abc".
        assert_eq!(
            hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn only_the_right_shape_reaches_the_database() {
        assert!(!well_formed(""));
        assert!(!well_formed("garbage"));
        assert!(!well_formed(&"a".repeat(44)));
        assert!(!well_formed(&format!("{}/", "a".repeat(42))));
        assert!(!well_formed(&format!("{}%", "a".repeat(42))));
        assert!(well_formed(
            &"a-_".repeat(15).chars().take(43).collect::<String>()
        ));
    }
}
