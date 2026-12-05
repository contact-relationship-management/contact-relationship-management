//! The one place SHA-256 and HMAC-SHA-256 are computed (CRM-R115), so that an algorithm is changed
//! here. Values that are kept or sent and may have to outlive a change name their algorithm
//! themselves: see [`super::audit_chain`] and the service's unsubscribe tokens. Provider request
//! signing uses SHA-256 because the provider's protocol says so, and changes only with it.

use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

fn state(key: &[u8], parts: &[&[u8]]) -> Option<Hmac<Sha256>> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).ok()?;
    for part in parts {
        mac.update(part);
    }
    Some(mac)
}

/// The SHA-256 of `parts` joined end to end.
#[must_use]
pub fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}

/// The HMAC-SHA-256 under `key` of `parts` joined end to end. `None` when the key is refused, which
/// HMAC does for no length; a caller then fails closed.
#[must_use]
pub fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> Option<[u8; 32]> {
    state(key, parts).map(|mac| mac.finalize().into_bytes().into())
}

/// Whether `tag` is the whole HMAC-SHA-256 of `parts` under `key`, compared in constant time.
#[must_use]
pub fn hmac_sha256_verify(key: &[u8], parts: &[&[u8]], tag: &[u8]) -> bool {
    state(key, parts).is_some_and(|mac| mac.verify_slice(tag).is_ok())
}

/// `bytes` in lower-case hex.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_published_vectors_hold() {
        // FIPS 180-4 "abc", and RFC 4231 test case 2.
        assert_eq!(
            hex(&sha256(&[b"a", b"bc"])),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let parts: [&[u8]; 2] = [b"what do ya want ", b"for nothing?"];
        let tag = hmac_sha256(b"Jefe", &parts).unwrap();
        assert_eq!(
            hex(&tag),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert!(hmac_sha256_verify(b"Jefe", &parts, &tag));
        assert!(
            !hmac_sha256_verify(b"Jefe", &parts, &tag[..31]),
            "not truncated"
        );
        assert!(!hmac_sha256_verify(b"jefe", &parts, &tag));
    }

    /// CRM-R115: no other source file of the service or the domain uses the hash crates, outside
    /// its tests.
    #[test]
    fn nothing_else_computes_a_hash_or_mac() {
        fn walk(dir: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && !path.ends_with("rules/digest.rs")
                    && !path.ends_with("tests.rs")
                {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let code = text.split("#[cfg(test)]\nmod ").next().unwrap_or("");
                    if ["sha2::", "hmac::", "Sha256::", "Hmac::<"]
                        .iter()
                        .any(|name| code.contains(name))
                    {
                        found.push(path.display().to_string());
                    }
                }
            }
        }
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut found = Vec::new();
        walk(&here.join("src"), &mut found);
        walk(&here.join("../src"), &mut found);
        assert_eq!(found, Vec::<String>::new());
    }
}
