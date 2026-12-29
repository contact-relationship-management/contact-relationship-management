//! What an erasure leaves of a person who had asked not to be contacted (CRM-T379; the owner's
//! decision, 2026-12-24): a keyed one-way fingerprint of their person reference.
//!
//! While `CONTACT_RELATIONSHIP_MANAGEMENT_DO_NOT_CONTACT_KEY` is not set, nothing is written and
//! nothing is matched: an erasure then leaves nothing. With it, a contact whose reference matches is
//! sent no marketing, whatever consent is recorded, until a user lifts it. The fingerprint cannot be
//! read back into a reference, but whoever holds the key can test a reference against it, so it is
//! to be treated as personal data. It is found only when the person comes back under the same
//! reference, and only under the same key: a changed key leaves the earlier ones unmatched.

use axa::prelude::*;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sqlx::PgConnection;

use crate::controllers::privacy::TOMBSTONE_PERSON;
use crate::rules::digest;

/// The reason a stopped contact is shown with.
pub const REASON: &str = "do_not_contact";

/// The fingerprint of `person_ref` under `key`, the same for any case and surrounding space. `None`
/// for the reference an erased contact has, which is nobody's.
pub(crate) fn fingerprint(key: &str, person_ref: &str) -> Option<String> {
    let person = person_ref.trim().to_lowercase();
    if person == TOMBSTONE_PERSON {
        return None;
    }
    digest::hmac_sha256(
        key.as_bytes(),
        &[b"crm-do-not-contact-v1|", person.as_bytes()],
    )
    .map(|tag| URL_SAFE_NO_PAD.encode(tag))
}

/// The fingerprints of `person_refs` under the key in force; none without a key.
fn fingerprints(person_refs: &[String]) -> Vec<String> {
    let settings = crate::settings::current();
    let Some(key) = settings.do_not_contact_key.as_deref() else {
        return Vec::new();
    };
    person_refs
        .iter()
        .filter_map(|person| fingerprint(key, person))
        .collect()
}

/// Keep the fingerprints of `person_refs`. Returns how many are kept now, whether or not they were
/// before: none without a key.
///
/// # Errors
///
/// When the statement fails.
pub async fn keep(conn: &mut PgConnection, person_refs: &[String]) -> Result<usize> {
    let prints: std::collections::BTreeSet<String> =
        fingerprints(person_refs).into_iter().collect();
    if prints.is_empty() {
        return Ok(0);
    }
    let prints: Vec<String> = prints.into_iter().collect();
    sqlx::query!(
        "INSERT INTO do_not_contact_fingerprints (fingerprint) \
         SELECT fingerprint FROM UNNEST($1::varchar[]) AS kept (fingerprint) \
         ON CONFLICT (fingerprint) DO NOTHING",
        &prints as _,
    )
    .execute(conn)
    .await?;
    Ok(prints.len())
}

/// The start of the first day one of `person_refs` was kept, or `None` when none is.
///
/// # Errors
///
/// When the statement fails.
pub async fn since(
    conn: &mut PgConnection,
    person_refs: &[String],
) -> Result<Option<crate::time::Timestamp>> {
    let prints = fingerprints(person_refs);
    if prints.is_empty() {
        return Ok(None);
    }
    Ok(sqlx::query_scalar!(
        "SELECT min(created_on)::timestamptz AS \"since: crate::time::Timestamp\" \
         FROM do_not_contact_fingerprints WHERE fingerprint = ANY($1::varchar[])",
        &prints as _,
    )
    .fetch_one(conn)
    .await?)
}

/// Stop the `survivor` of a merge when the `merged` contact is stopped, as a suppressed mailbox follows
/// a merge (CRM-T363). The merged contact's own stays, and an unmerge lifts neither.
///
/// # Errors
///
/// When a statement fails.
pub async fn follow_merge(conn: &mut PgConnection, merged: &str, survivor: &str) -> Result<()> {
    if since(conn, &[merged.to_string()]).await?.is_some() {
        keep(conn, &[survivor.to_string()]).await?;
    }
    Ok(())
}

/// Remove the fingerprint of `person_ref`. Returns whether there was one.
///
/// # Errors
///
/// When the statement fails.
pub async fn lift(conn: &mut PgConnection, person_ref: &str) -> Result<bool> {
    let prints = fingerprints(&[person_ref.to_string()]);
    if prints.is_empty() {
        return Ok(false);
    }
    let done = sqlx::query!(
        "DELETE FROM do_not_contact_fingerprints WHERE fingerprint = ANY($1::varchar[])",
        &prints as _,
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERSON: &str = "person:0c4f1e2a-0000-4000-8000-0000000000aa";

    #[test]
    fn a_fingerprint_is_the_same_for_the_same_person_and_key_and_does_not_show_the_reference() {
        let key = "k".repeat(32);
        let kept = fingerprint(&key, PERSON).unwrap();
        assert_eq!(kept.len(), 43);
        assert!(!kept.contains("0c4f1e2a"));
        let shouted = format!("  {} ", PERSON.to_uppercase());
        assert_eq!(fingerprint(&key, &shouted).unwrap(), kept);
        assert_ne!(fingerprint(&"q".repeat(32), PERSON).unwrap(), kept);
        assert_ne!(
            fingerprint(&key, "person:0c4f1e2a-0000-4000-8000-0000000000ab").unwrap(),
            kept
        );
    }

    #[test]
    fn an_erased_contact_s_reference_is_nobody_s() {
        assert_eq!(fingerprint(&"k".repeat(32), TOMBSTONE_PERSON), None);
    }
}
