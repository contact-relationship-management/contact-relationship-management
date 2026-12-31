//! Field-level envelope encryption (CRM-T41): AES-256-GCM over selected
//! personal-data columns, with a keyring that supports rotation.
//!
//! Stored form: `enc:v1:<key id>:<base64url(nonce || ciphertext+tag)>`. A
//! value without the `enc:v1:` prefix is legacy plaintext and reads back
//! unchanged, so turning encryption on never strands existing rows; the
//! `rotate-field-keys` task re-seals everything under the active key.
//!
//! Keys come from `CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS` (`id:base64,id:base64`, 32-byte keys; the
//! **first** is the active one) or the file named by `CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS_FILE`.
//! With no keys configured values are stored as plaintext (development), and
//! `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_FIELD_ENCRYPTION=1` makes the service refuse to start in that
//! state. **Honest limits:** keys are read from the environment or a mounted
//! file, not fetched from a KMS (the [`Keyring`] is the seam for one); the
//! additional authenticated data names the format and key id but not the
//! column, so a ciphertext copied between encrypted columns would decrypt;
//! encrypted columns cannot be searched or filtered in SQL.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, RwLock};

use aes_gcm::aead::{Aead, Generate, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};

/// Prefix of every sealed value.
pub const PREFIX: &str = "enc:v1:";
/// Magic header of every sealed binary attachment (`CRMENC1\0`, CRM-T279).
pub const BYTES_MAGIC: &[u8; 8] = b"CRMENC1\0";
const NONCE_LEN: usize = 12;

/// Why a value could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CryptoError {
    /// The sealed value is malformed.
    Malformed,
    /// No key with this id is configured.
    UnknownKey(String),
    /// Authentication failed: wrong key or tampered data.
    Authentication,
    /// The value could not be sealed, which AES-GCM does only for a value past its length limit
    /// or a key id the ring does not hold.
    Seal,
}

impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed => write!(f, "malformed encrypted field"),
            Self::UnknownKey(id) => write!(f, "no field key with id `{id}` is configured"),
            Self::Authentication => write!(f, "encrypted field failed authentication"),
            Self::Seal => write!(f, "field could not be encrypted"),
        }
    }
}

impl std::error::Error for CryptoError {}

/// Whether `stored` is marked as sealed (`enc:v<number>:`) in a format other than [`PREFIX`].
fn is_other_format(stored: &str) -> bool {
    !stored.starts_with(PREFIX)
        && stored
            .strip_prefix("enc:v")
            .and_then(|rest| rest.split_once(':'))
            .is_some_and(|(version, _)| {
                !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit())
            })
}

/// Whether `stored` has the whole shape of a sealed value, of this format or another:
/// `enc:v<number>:<key id>:<base64url of at least a nonce and a tag>`. Text that merely begins like
/// one is ordinary text.
#[must_use]
pub fn looks_sealed(stored: &str) -> bool {
    /// The bytes AES-GCM adds to a sealed value: the tag, after the nonce.
    const TAG_LEN: usize = 16;
    stored
        .strip_prefix("enc:v")
        .and_then(|rest| rest.split_once(':'))
        .and_then(|(version, rest)| Some((version, rest.split_once(':')?)))
        .is_some_and(|(version, (kid, blob))| {
            !version.is_empty()
                && version.bytes().all(|b| b.is_ascii_digit())
                && !kid.is_empty()
                && URL_SAFE_NO_PAD
                    .decode(blob)
                    .is_ok_and(|blob| blob.len() >= NONCE_LEN + TAG_LEN)
        })
}

/// Whether `stored` is marked as sealed (`CRMENC<digit>\0`) in a binary format other than [`BYTES_MAGIC`].
fn is_other_bytes_format(stored: &[u8]) -> bool {
    !stored.starts_with(BYTES_MAGIC)
        && stored.starts_with(b"CRMENC")
        && matches!(stored.get(6..8), Some([digit, 0]) if digit.is_ascii_digit())
}

/// A set of named keys, one of them active for new writes.
#[derive(Clone)]
pub struct Keyring {
    active: String,
    keys: BTreeMap<String, Key<Aes256Gcm>>,
}

impl std::fmt::Debug for Keyring {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print key material.
        f.debug_struct("Keyring")
            .field("active", &self.active)
            .field("key_ids", &self.keys.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Keyring {
    /// Parse `id:base64,id:base64`; the first entry is the active key.
    ///
    /// # Errors
    ///
    /// A message when the spec is empty, an entry is malformed, an id is
    /// duplicated or contains `:`, or a key is not 32 bytes of base64.
    pub fn from_spec(spec: &str) -> Result<Self, String> {
        let mut keys = BTreeMap::new();
        let mut active = None;
        for entry in spec.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            let (id, encoded) = entry
                .split_once(':')
                .ok_or_else(|| "each field key must look like `id:base64`".to_string())?;
            if id.is_empty() || id.contains(':') {
                return Err("a field key id must be non-empty and contain no `:`".to_string());
            }
            let bytes = STANDARD
                .decode(encoded.trim())
                .map_err(|_| format!("field key `{id}` is not valid base64"))?;
            if bytes.len() != 32 {
                return Err(format!("field key `{id}` must be 32 bytes (AES-256)"));
            }
            if keys
                .insert(
                    id.to_string(),
                    Key::<Aes256Gcm>::try_from(bytes.as_slice())
                        .map_err(|_| format!("field key `{id}` must be 32 bytes (AES-256)"))?,
                )
                .is_some()
            {
                return Err(format!("field key id `{id}` is duplicated"));
            }
            active.get_or_insert_with(|| id.to_string());
        }
        Ok(Self {
            active: active.ok_or_else(|| "no field keys configured".to_string())?,
            keys,
        })
    }

    /// The id new values are sealed under.
    #[must_use]
    pub fn active_id(&self) -> &str {
        &self.active
    }

    fn aad(kid: &str) -> Vec<u8> {
        format!("crm-field-v1|{kid}").into_bytes()
    }

    fn bytes_aad(kid: &str) -> Vec<u8> {
        format!("crm-blob-v1|{kid}").into_bytes()
    }

    /// Seal `plain` under the active key.
    ///
    /// # Errors
    ///
    /// [`CryptoError::Seal`] when the cipher refuses the value, which in-memory text does not
    /// provoke. The value is never stored unsealed on this path.
    pub fn seal(&self, plain: &str) -> Result<String, CryptoError> {
        let key = self.keys.get(&self.active).ok_or(CryptoError::Seal)?;
        let cipher = Aes256Gcm::new(key);
        let nonce = Nonce::generate();
        let sealed = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plain.as_bytes(),
                    aad: &Self::aad(&self.active),
                },
            )
            .map_err(|_| CryptoError::Seal)?;
        let mut blob = nonce.to_vec();
        blob.extend_from_slice(&sealed);
        Ok(format!(
            "{PREFIX}{}:{}",
            self.active,
            URL_SAFE_NO_PAD.encode(blob)
        ))
    }

    /// Open a stored value; legacy plaintext (no prefix) is returned as is.
    ///
    /// # Errors
    ///
    /// [`CryptoError`] when the value is malformed, names an unknown key, or
    /// fails authentication.
    pub fn open(&self, stored: &str) -> Result<String, CryptoError> {
        let Some(rest) = stored.strip_prefix(PREFIX) else {
            // CRM-R113: a format this build does not know is refused, not passed as plaintext.
            if is_other_format(stored) {
                return Err(CryptoError::Malformed);
            }
            return Ok(stored.to_string());
        };
        let (kid, blob) = rest.split_once(':').ok_or(CryptoError::Malformed)?;
        let key = self
            .keys
            .get(kid)
            .ok_or_else(|| CryptoError::UnknownKey(kid.to_string()))?;
        let blob = URL_SAFE_NO_PAD
            .decode(blob)
            .map_err(|_| CryptoError::Malformed)?;
        if blob.len() <= NONCE_LEN {
            return Err(CryptoError::Malformed);
        }
        let (nonce, ciphertext) = blob.split_at(NONCE_LEN);
        let plain = Aes256Gcm::new(key)
            .decrypt(
                &Nonce::try_from(nonce).map_err(|_| CryptoError::Malformed)?,
                Payload {
                    msg: ciphertext,
                    aad: &Self::aad(kid),
                },
            )
            .map_err(|_| CryptoError::Authentication)?;
        String::from_utf8(plain).map_err(|_| CryptoError::Malformed)
    }

    /// Whether `stored` should be re-sealed: plaintext, or under an old key.
    #[must_use]
    pub fn needs_rotation(&self, stored: &str) -> bool {
        match stored.strip_prefix(PREFIX) {
            None => true,
            Some(rest) => rest
                .split_once(':')
                .is_none_or(|(kid, _)| kid != self.active),
        }
    }

    /// Seal raw `plain` bytes under the active key (CRM-T279, CRM-R102).
    ///
    /// Wire layout: `BYTES_MAGIC` (`8` bytes) || `u16` big-endian key-id length || UTF-8 key id ||
    /// `12`-byte nonce || AES-256-GCM ciphertext + tag.
    ///
    /// # Errors
    ///
    /// [`CryptoError::Seal`] when the active key is missing, its id exceeds `u16::MAX` bytes, or
    /// the cipher refuses the payload.
    pub fn seal_bytes(&self, plain: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let key = self.keys.get(&self.active).ok_or(CryptoError::Seal)?;
        let kid_bytes = self.active.as_bytes();
        let kid_len = u16::try_from(kid_bytes.len()).map_err(|_| CryptoError::Seal)?;
        let cipher = Aes256Gcm::new(key);
        let nonce = Nonce::generate();
        let sealed = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plain,
                    aad: &Self::bytes_aad(&self.active),
                },
            )
            .map_err(|_| CryptoError::Seal)?;
        let mut out = Vec::new();
        out.extend_from_slice(BYTES_MAGIC);
        out.extend_from_slice(&kid_len.to_be_bytes());
        out.extend_from_slice(kid_bytes);
        out.extend_from_slice(nonce.as_slice());
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    /// Open a stored binary payload; legacy plaintext (without [`BYTES_MAGIC`]) is returned as is.
    ///
    /// # Errors
    ///
    /// [`CryptoError`] when the payload is malformed, uses an unknown binary format version, names
    /// an unknown key, or fails authentication.
    pub fn open_bytes(&self, stored: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let Some(rest) = stored.strip_prefix(BYTES_MAGIC) else {
            if is_other_bytes_format(stored) {
                return Err(CryptoError::Malformed);
            }
            return Ok(stored.to_vec());
        };
        let (len_bytes, rest) = rest.split_at_checked(2).ok_or(CryptoError::Malformed)?;
        let len_arr: [u8; 2] = len_bytes.try_into().map_err(|_| CryptoError::Malformed)?;
        let kid_len = usize::from(u16::from_be_bytes(len_arr));
        if kid_len == 0 {
            return Err(CryptoError::Malformed);
        }
        let (kid_bytes, rest) = rest
            .split_at_checked(kid_len)
            .ok_or(CryptoError::Malformed)?;
        let kid = std::str::from_utf8(kid_bytes).map_err(|_| CryptoError::Malformed)?;
        let (nonce_bytes, ciphertext) = rest
            .split_at_checked(NONCE_LEN)
            .ok_or(CryptoError::Malformed)?;
        if ciphertext.is_empty() {
            return Err(CryptoError::Malformed);
        }
        let key = self
            .keys
            .get(kid)
            .ok_or_else(|| CryptoError::UnknownKey(kid.to_string()))?;
        Aes256Gcm::new(key)
            .decrypt(
                &Nonce::try_from(nonce_bytes).map_err(|_| CryptoError::Malformed)?,
                Payload {
                    msg: ciphertext,
                    aad: &Self::bytes_aad(kid),
                },
            )
            .map_err(|_| CryptoError::Authentication)
    }

    /// Whether a stored binary payload should be re-sealed: legacy plaintext or sealed under an old key.
    #[must_use]
    pub fn bytes_need_rotation(&self, stored: &[u8]) -> bool {
        let Some(rest) = stored.strip_prefix(BYTES_MAGIC) else {
            return true;
        };
        let Some((len_bytes, rest)) = rest.split_at_checked(2) else {
            return true;
        };
        let Ok(len_arr) = <[u8; 2]>::try_from(len_bytes) else {
            return true;
        };
        let kid_len = usize::from(u16::from_be_bytes(len_arr));
        let Some((kid_bytes, _)) = rest.split_at_checked(kid_len) else {
            return true;
        };
        std::str::from_utf8(kid_bytes).is_ok_and(|kid| kid != self.active)
    }
}

fn slot() -> &'static RwLock<Option<Arc<Keyring>>> {
    static SLOT: OnceLock<RwLock<Option<Arc<Keyring>>>> = OnceLock::new();
    SLOT.get_or_init(|| RwLock::new(load_from_env()))
}

fn load_from_env() -> Option<Arc<Keyring>> {
    let settings = crate::settings::current();
    let spec = settings.field_keys.clone().or_else(|| {
        let path = settings.field_keys_file.as_deref()?;
        std::fs::read_to_string(path.trim()).ok()
    })?;
    match Keyring::from_spec(&spec) {
        Ok(ring) => Some(Arc::new(ring)),
        Err(error) => {
            // The start check (`hardening::check_field_encryption`) refuses to go on without them.
            tracing::error!(%error, "invalid field-encryption keys");
            None
        }
    }
}

/// The process keyring, if any is configured.
#[must_use]
pub fn current() -> Option<Arc<Keyring>> {
    slot()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// Replace the process keyring (tests, and deployments that fetch keys at boot).
pub fn install(ring: Option<Keyring>) {
    *slot()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = ring.map(Arc::new);
}

/// Seal with the process keyring; plaintext when none is configured.
///
/// # Errors
///
/// As [`Keyring::seal`].
pub fn seal(plain: &str) -> Result<String, CryptoError> {
    current().map_or_else(|| Ok(plain.to_string()), |ring| ring.seal(plain))
}

/// Open with the process keyring. A sealed value with no keyring configured
/// is an error, never silently returned as ciphertext.
///
/// # Errors
///
/// [`CryptoError`] as for [`Keyring::open`]; sealed data with no keyring is
/// [`CryptoError::UnknownKey`].
pub fn open(stored: &str) -> Result<String, CryptoError> {
    match current() {
        Some(ring) => ring.open(stored),
        None if stored.starts_with(PREFIX) => {
            Err(CryptoError::UnknownKey("(none configured)".into()))
        }
        None if is_other_format(stored) => Err(CryptoError::Malformed),
        None => Ok(stored.to_string()),
    }
}

/// Seal raw bytes with the process keyring; plaintext when none is configured (CRM-T279).
///
/// # Errors
///
/// As [`Keyring::seal_bytes`].
pub fn seal_bytes(plain: &[u8]) -> Result<Vec<u8>, CryptoError> {
    current().map_or_else(|| Ok(plain.to_vec()), |ring| ring.seal_bytes(plain))
}

/// Open raw bytes with the process keyring. A sealed blob with no keyring configured fails closed.
///
/// # Errors
///
/// [`CryptoError`] as for [`Keyring::open_bytes`]; sealed bytes with no keyring return
/// [`CryptoError::UnknownKey`].
pub fn open_bytes(stored: &[u8]) -> Result<Vec<u8>, CryptoError> {
    match current() {
        Some(ring) => ring.open_bytes(stored),
        None if stored.starts_with(BYTES_MAGIC) => {
            Err(CryptoError::UnknownKey("(none configured)".into()))
        }
        None if is_other_bytes_format(stored) => Err(CryptoError::Malformed),
        None => Ok(stored.to_vec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_whole_shape_of_a_sealed_value_looks_sealed() {
        let ring = Keyring::from_spec("k1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")
            .expect("a test key");
        for plain in ["", "a note"] {
            assert!(looks_sealed(&ring.seal(plain).expect("sealed")));
        }
        let other_format = format!("enc:v2:k1:{}", "A".repeat(38));
        assert!(looks_sealed(&other_format));
        for typed in [
            "",
            "enc:v1:only a name",
            "enc:v1:k1:short",
            "enc:v:k1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            "plain text",
        ] {
            assert!(!looks_sealed(typed), "{typed:?}");
        }
    }

    #[test]
    fn every_crypto_error_says_what_failed_and_never_the_field() {
        assert!(CryptoError::Malformed.to_string().contains("malformed"));
        assert!(
            CryptoError::UnknownKey("k1".into())
                .to_string()
                .contains("`k1`")
        );
        assert!(
            CryptoError::Authentication
                .to_string()
                .contains("authentication")
        );
        assert!(
            CryptoError::Seal
                .to_string()
                .contains("could not be encrypted")
        );
    }

    fn spec(ids: &[(&str, u8)]) -> String {
        ids.iter()
            .map(|(id, byte)| format!("{id}:{}", STANDARD.encode([*byte; 32])))
            .collect::<Vec<_>>()
            .join(",")
    }

    fn ring(ids: &[(&str, u8)]) -> Keyring {
        Keyring::from_spec(&spec(ids)).unwrap()
    }

    #[test]
    fn round_trips_and_is_not_plaintext() {
        let ring = ring(&[("k1", 1)]);
        let sealed = ring.seal("dana@example.org").unwrap();
        assert!(sealed.starts_with("enc:v1:k1:"));
        assert!(!sealed.contains("dana"));
        assert_eq!(ring.open(&sealed).unwrap(), "dana@example.org");
    }

    #[test]
    fn every_seal_uses_a_fresh_nonce() {
        let ring = ring(&[("k1", 1)]);
        assert_ne!(ring.seal("same").unwrap(), ring.seal("same").unwrap());
    }

    #[test]
    fn unicode_and_empty_round_trip() {
        let ring = ring(&[("k1", 1)]);
        for text in ["", "héllo — 你好", "line\nbreak"] {
            assert_eq!(ring.open(&ring.seal(text).unwrap()).unwrap(), text);
        }
    }

    #[test]
    fn tampering_is_detected() {
        let ring = ring(&[("k1", 1)]);
        let sealed = ring.seal("secret").unwrap();
        let mut bytes = sealed.into_bytes();
        let last = bytes.len() - 2;
        bytes[last] = if bytes[last] == b'A' { b'B' } else { b'A' };
        let tampered = String::from_utf8(bytes).unwrap();
        assert_eq!(ring.open(&tampered), Err(CryptoError::Authentication));
    }

    #[test]
    fn a_wrong_key_fails_authentication() {
        let sealed = ring(&[("k1", 1)]).seal("secret").unwrap();
        assert_eq!(
            ring(&[("k1", 2)]).open(&sealed),
            Err(CryptoError::Authentication)
        );
    }

    #[test]
    fn the_key_id_is_authenticated() {
        // Same key bytes under two ids: moving a value to another id must fail.
        let ring = ring(&[("a", 7), ("b", 7)]);
        let sealed = ring.seal("secret").unwrap(); // under `a`
        let relabeled = sealed.replacen(":a:", ":b:", 1);
        assert_eq!(ring.open(&relabeled), Err(CryptoError::Authentication));
    }

    #[test]
    fn plaintext_reads_through_unchanged() {
        assert_eq!(ring(&[("k1", 1)]).open("email").unwrap(), "email");
    }

    #[test]
    fn rotation_reads_old_keys_and_seals_with_the_new_one() {
        let old = ring(&[("k1", 1)]);
        let sealed_old = old.seal("secret").unwrap();
        let rotated = ring(&[("k2", 2), ("k1", 1)]);
        assert_eq!(rotated.active_id(), "k2");
        assert_eq!(rotated.open(&sealed_old).unwrap(), "secret");
        assert!(rotated.needs_rotation(&sealed_old));
        assert!(rotated.needs_rotation("plain"));
        assert!(!rotated.needs_rotation(&rotated.seal("secret").unwrap()));
        // Once k1 is retired, its data is unreadable: fail loudly.
        let retired = ring(&[("k2", 2)]);
        assert_eq!(
            retired.open(&sealed_old),
            Err(CryptoError::UnknownKey("k1".into()))
        );
    }

    #[test]
    fn an_unknown_sealed_format_is_refused_and_never_passed_as_plaintext() {
        let ring = ring(&[("k1", 1)]);
        for stored in ["enc:v2:k1:AAAA", "enc:v10:anything"] {
            assert_eq!(ring.open(stored), Err(CryptoError::Malformed), "{stored}");
            assert_eq!(open(stored), Err(CryptoError::Malformed), "{stored}");
        }
        // Text that only looks a little like the marker is still legacy plaintext.
        for stored in ["enc:vendor: call back", "enc:v:x", "enc:v2 no colon"] {
            assert_eq!(ring.open(stored).unwrap(), stored);
        }
    }

    #[test]
    fn bad_specs_are_rejected() {
        assert!(Keyring::from_spec("").is_err());
        assert!(Keyring::from_spec("nocolon").is_err());
        assert!(Keyring::from_spec("k:not-base64!!").is_err());
        assert!(Keyring::from_spec(&format!("k:{}", STANDARD.encode([0_u8; 16]))).is_err());
        let one = STANDARD.encode([1_u8; 32]);
        assert!(Keyring::from_spec(&format!("k:{one},k:{one}")).is_err());
    }

    #[test]
    fn debug_never_prints_key_material() {
        let shown = format!("{:?}", ring(&[("k1", 9)]));
        assert!(shown.contains("k1"));
        assert!(!shown.contains(&STANDARD.encode([9_u8; 32])));
    }

    #[test]
    fn malformed_sealed_values_error() {
        let ring = ring(&[("k1", 1)]);
        assert_eq!(
            ring.open("enc:v1:nokeyseparator"),
            Err(CryptoError::Malformed)
        );
        assert_eq!(ring.open("enc:v1:k1:!!!"), Err(CryptoError::Malformed));
        assert_eq!(ring.open("enc:v1:k1:AAAA"), Err(CryptoError::Malformed));
        assert!(ring.needs_rotation("enc:v1:nocolon"));
    }

    #[test]
    fn process_keyring_seals_opens_and_refuses_ciphertext_when_unconfigured() {
        let prev = current();
        install(Some(ring(&[("k1", 7)])));
        let sealed = seal("sensitive@example.org").unwrap();
        assert!(sealed.starts_with(PREFIX));
        assert_eq!(open(&sealed).unwrap(), "sensitive@example.org");
        let sealed_bin = seal_bytes(b"binary-secret").unwrap();
        assert!(sealed_bin.starts_with(BYTES_MAGIC));
        assert_eq!(open_bytes(&sealed_bin).unwrap(), b"binary-secret");
        install(None);
        assert_eq!(seal("plain").unwrap(), "plain");
        assert_eq!(open("plain").unwrap(), "plain");
        assert!(matches!(open(&sealed), Err(CryptoError::UnknownKey(_))));
        assert_eq!(seal_bytes(b"plain").unwrap(), b"plain");
        assert_eq!(open_bytes(b"plain").unwrap(), b"plain");
        assert!(matches!(
            open_bytes(&sealed_bin),
            Err(CryptoError::UnknownKey(_))
        ));
        assert_eq!(open_bytes(b"CRMENC2\0payload"), Err(CryptoError::Malformed));
        if let Some(arc) = prev {
            install(Some((*arc).clone()));
        }
    }

    #[test]
    fn binary_seal_open_rotation_and_tamper_detection() {
        let k1 = ring(&[("k1", 11)]);
        let plain = b"%PDF-1.7\nconfidential-attachment-body\n%%EOF\n";
        let sealed = k1.seal_bytes(plain).unwrap();
        assert!(sealed.starts_with(BYTES_MAGIC));
        assert!(
            !sealed
                .windows(b"confidential".len())
                .any(|w| w == b"confidential")
        );
        assert_eq!(k1.open_bytes(&sealed).unwrap(), plain);
        assert!(!k1.bytes_need_rotation(&sealed));
        assert!(k1.bytes_need_rotation(plain));
        assert_eq!(k1.open_bytes(plain).unwrap(), plain);

        // Tampered ciphertext fails authentication.
        let mut tampered = sealed.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        assert_eq!(k1.open_bytes(&tampered), Err(CryptoError::Authentication));

        // Relabeling key id under identical key bytes fails authentication (AAD check).
        let same_bytes = ring(&[("a", 4), ("b", 4)]);
        let sealed_a = same_bytes.seal_bytes(plain).unwrap();
        let mut relabeled = sealed_a.clone();
        relabeled[10] = b'b';
        assert_eq!(
            same_bytes.open_bytes(&relabeled),
            Err(CryptoError::Authentication)
        );

        // Unknown future binary version fails closed.
        assert_eq!(
            k1.open_bytes(b"CRMENC2\0payload"),
            Err(CryptoError::Malformed)
        );

        // Key rotation opens old blobs and flags them for re-sealing.
        let rotated = ring(&[("k2", 22), ("k1", 11)]);
        assert_eq!(rotated.open_bytes(&sealed).unwrap(), plain);
        assert!(rotated.bytes_need_rotation(&sealed));
        let resealed = rotated.seal_bytes(plain).unwrap();
        assert!(!rotated.bytes_need_rotation(&resealed));
        let retired = ring(&[("k2", 22)]);
        assert_eq!(
            retired.open_bytes(&sealed),
            Err(CryptoError::UnknownKey("k1".into()))
        );
    }

    #[test]
    fn malformed_binary_envelopes_fail_closed_and_flag_rotation() {
        let k1 = ring(&[("k1", 11)]);
        let mut cases: Vec<Vec<u8>> = vec![
            // Truncated length field
            BYTES_MAGIC.to_vec(),
            [BYTES_MAGIC.as_slice(), &[0]].concat(),
            // Zero-length key id
            [BYTES_MAGIC.as_slice(), &[0, 0]].concat(),
            // Truncated key id
            [BYTES_MAGIC.as_slice(), &[0, 5, b'k', b'1']].concat(),
            // Non-UTF-8 key id
            [BYTES_MAGIC.as_slice(), &[0, 2, 0xFF, 0xFE], &[0_u8; 20]].concat(),
            // Truncated nonce
            [BYTES_MAGIC.as_slice(), &[0, 2, b'k', b'1'], &[0_u8; 5]].concat(),
            // Empty ciphertext after 12-byte nonce
            [BYTES_MAGIC.as_slice(), &[0, 2, b'k', b'1'], &[0_u8; 12]].concat(),
        ];
        for bad in cases.drain(..) {
            assert_eq!(k1.open_bytes(&bad), Err(CryptoError::Malformed), "{bad:?}");
        }
        assert!(k1.bytes_need_rotation(BYTES_MAGIC));
        assert!(k1.bytes_need_rotation(&[BYTES_MAGIC.as_slice(), &[0, 5, b'k']].concat()));
    }
}
