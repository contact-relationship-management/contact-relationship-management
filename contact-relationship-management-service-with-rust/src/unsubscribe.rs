//! Signed unsubscribe links for campaign mail (CRM-T39, RFC 8058). The confirmation and preference
//! links are not signed any more: they are single-use random tokens kept as a hash
//! ([`crate::link_tokens`], CRM-R79).
//!
//! Every message carries a link that withdraws the recipient's marketing
//! consent. The link holds no secret of the recipient's: it is the contact
//! and campaign identifiers plus an HMAC-SHA256 tag, so it cannot be forged
//! or enumerated. Its first byte names the format, and so the algorithm, and the
//! next four the key (CRM-R116); a key that has been replaced still verifies while
//! it is listed in `CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET_PREVIOUS`, and links sent
//! before links named anything still verify under any listed key. It carries no expiry, because a recipient must be able to
//! unsubscribe from an old message. The withdrawal itself is the ordinary
//! consent change (append-only history, enrolments exited, audited).

use std::sync::{Arc, RwLock};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use uuid::Uuid;

use crate::rules::digest;

/// The token format: version 2 is HMAC-SHA-256 over the version, the key id and the identifiers.
/// A version 1 token had neither: 32 bytes of identifiers and 32 of tag.
const VERSION: u8 = 2;

/// Shortest accepted `CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET`.
const MIN_SECRET: usize = 32;

/// Makes and checks unsubscribe links.
#[derive(Clone)]
pub struct Unsubscriber {
    secret: Vec<u8>,
    /// Replaced secrets, accepted and never signed with.
    previous: Vec<Vec<u8>>,
    base: String,
}

impl std::fmt::Debug for Unsubscriber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Unsubscriber")
            .field("base", &self.base)
            .field("secret", &"<redacted>")
            .field("previous", &self.previous.len())
            .finish()
    }
}

impl Unsubscriber {
    /// Build from `CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET` and `CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_URL`.
    ///
    /// # Errors
    ///
    /// A message when either is missing or unusable. In production the public
    /// URL must be `https`.
    pub fn new(secret: &str, public_url: &str, production: bool) -> Result<Self, String> {
        if secret.len() < MIN_SECRET {
            return Err(format!(
                "CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET must be at least {MIN_SECRET} characters"
            ));
        }
        let base = public_url.trim().trim_end_matches('/').to_string();
        let secure = base.starts_with("https://");
        let local = base.starts_with("http://");
        if !(secure || (local && !production)) {
            return Err(
                "CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_URL must be an https URL (http is allowed outside \
                        production)"
                    .to_string(),
            );
        }
        if base.contains(char::is_whitespace) {
            return Err(
                "CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_URL must not contain whitespace"
                    .to_string(),
            );
        }
        Ok(Self {
            secret: secret.as_bytes().to_vec(),
            previous: Vec::new(),
            base,
        })
    }

    /// Also accept links signed with `secrets` (comma-separated), which have been replaced.
    ///
    /// # Errors
    ///
    /// A message when one is shorter than a secret may be.
    pub fn with_previous(mut self, secrets: &str) -> Result<Self, String> {
        for secret in secrets.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if secret.len() < MIN_SECRET {
                return Err(format!(
                    "every CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET_PREVIOUS entry must be at least {MIN_SECRET} characters"
                ));
            }
            self.previous.push(secret.as_bytes().to_vec());
        }
        Ok(self)
    }

    fn keys(&self) -> impl Iterator<Item = &[u8]> {
        std::iter::once(self.secret.as_slice()).chain(self.previous.iter().map(Vec::as_slice))
    }

    /// Names a key without revealing it: the first bytes of a MAC of a fixed label under it.
    fn key_id(secret: &[u8]) -> Option<[u8; 4]> {
        let [a, b, c, d, ..] = digest::hmac_sha256(secret, &[b"crm-unsubscribe-key-id"])?;
        Some([a, b, c, d])
    }

    /// The token for one recipient of one campaign. Empty when the key is refused, which HMAC does
    /// for no length; no one's token is empty.
    #[must_use]
    pub fn token(&self, contact: Uuid, campaign: Uuid) -> String {
        let Some(kid) = Self::key_id(&self.secret) else {
            return String::new();
        };
        let mut signed = vec![VERSION];
        signed.extend_from_slice(&kid);
        signed.extend_from_slice(contact.as_bytes());
        signed.extend_from_slice(campaign.as_bytes());
        let Some(tag) = digest::hmac_sha256(&self.secret, &[&signed]) else {
            return String::new();
        };
        signed.extend_from_slice(&tag);
        URL_SAFE_NO_PAD.encode(signed)
    }

    /// The contact and campaign a genuine token names, or `None` when it is
    /// malformed, names a format or key not accepted here, or its tag does not
    /// verify (compared in constant time).
    #[must_use]
    pub fn verify(&self, token: &str) -> Option<(Uuid, Uuid)> {
        let bytes = URL_SAFE_NO_PAD.decode(token).ok()?;
        let (signed, tag) = bytes.split_at_checked(bytes.len().checked_sub(32)?)?;
        let payload = match signed.len() {
            // Version 1, sent before links named their format and key.
            32 => {
                self.keys()
                    .find(|key| digest::hmac_sha256_verify(key, &[signed], tag))?;
                signed
            }
            37 => {
                let (head, payload) = signed.split_at_checked(5)?;
                let (version, kid) = head.split_first()?;
                if *version != VERSION {
                    return None;
                }
                let key = self
                    .keys()
                    .find(|key| Self::key_id(key).is_some_and(|id| id == kid))?;
                if !digest::hmac_sha256_verify(key, &[signed], tag) {
                    return None;
                }
                payload
            }
            _ => return None,
        };
        let (contact, campaign) = payload.split_at_checked(16)?;
        let contact = Uuid::from_slice(contact).ok()?;
        let campaign = Uuid::from_slice(campaign).ok()?;
        Some((contact, campaign))
    }

    /// A link on the public address: `path` is `confirm` or `preferences`.
    #[must_use]
    pub fn link(&self, path: &str, token: &str) -> String {
        format!("{}/{path}/{token}", self.base)
    }

    /// The full link put in a message.
    #[must_use]
    pub fn url(&self, contact: Uuid, campaign: Uuid) -> String {
        format!(
            "{}/unsubscribe/{}",
            self.base,
            self.token(contact, campaign)
        )
    }
}

fn slot() -> &'static RwLock<Option<Arc<Unsubscriber>>> {
    static SLOT: RwLock<Option<Arc<Unsubscriber>>> = RwLock::new(None);
    &SLOT
}

/// The configured unsubscriber, if any.
#[must_use]
pub fn current() -> Option<Arc<Unsubscriber>> {
    slot()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// Install (or clear) the process-wide unsubscriber.
pub fn install(value: Option<Unsubscriber>) {
    *slot()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = value.map(Arc::new);
}

/// Configure from the environment at start-up. Real mail needs links: when
/// `smtp_mode` is on and either variable is missing the service refuses to
/// start.
///
/// # Errors
///
/// A message when real mail is on without a usable configuration, or when a
/// partial configuration is present.
pub fn init(smtp_mode: bool, production: bool) -> Result<(), String> {
    install(configured(smtp_mode, production)?);
    Ok(())
}

/// The unsubscriber the environment configures, `None` for none. Installs nothing.
///
/// # Errors
///
/// As [`init`].
pub fn configured(smtp_mode: bool, production: bool) -> Result<Option<Unsubscriber>, String> {
    let secret = std::env::var("CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET").ok();
    let url = std::env::var("CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_URL").ok();
    match (secret, url) {
        (Some(secret), Some(url)) => {
            let previous =
                std::env::var("CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET_PREVIOUS")
                    .unwrap_or_default();
            Ok(Some(
                Unsubscriber::new(&secret, &url, production)?.with_previous(&previous)?,
            ))
        }
        (None, None) if !smtp_mode => Ok(None),
        _ => Err(
            "CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET and CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_URL are both required, and \
                        required for CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE=smtp: every message must carry an \
                        unsubscribe link"
                .to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "0123456789abcdef0123456789abcdef";

    fn make() -> Unsubscriber {
        Unsubscriber::new(SECRET, "https://crm.example.org/", true).unwrap()
    }

    #[test]
    fn a_token_round_trips() {
        let (c, k) = (Uuid::new_v4(), Uuid::new_v4());
        assert_eq!(make().verify(&make().token(c, k)), Some((c, k)));
    }

    #[test]
    fn a_tampered_token_is_rejected() {
        let u = make();
        let token = u.token(Uuid::new_v4(), Uuid::new_v4());
        let mut bytes = URL_SAFE_NO_PAD.decode(&token).unwrap();
        bytes[0] ^= 1; // name a different contact, keep the old tag
        assert_eq!(u.verify(&URL_SAFE_NO_PAD.encode(bytes)), None);
        assert_eq!(u.verify("garbage"), None);
        assert_eq!(u.verify(""), None);
    }

    #[test]
    fn a_token_from_another_secret_is_rejected() {
        let other = Unsubscriber::new(&SECRET.replace('0', "9"), "https://x.test", true).unwrap();
        let token = other.token(Uuid::new_v4(), Uuid::new_v4());
        assert_eq!(make().verify(&token), None);
    }

    #[test]
    fn a_link_is_under_the_public_url_for_each_path() {
        let token = "t".repeat(43);
        assert_eq!(
            make().link("confirm", &token),
            format!("https://crm.example.org/confirm/{token}")
        );
        assert!(
            make()
                .link("preferences", &token)
                .starts_with("https://crm.example.org/preferences/")
        );
    }

    #[test]
    fn the_link_is_under_the_public_url() {
        let url = make().url(Uuid::new_v4(), Uuid::new_v4());
        assert!(url.starts_with("https://crm.example.org/unsubscribe/"));
    }

    #[test]
    fn weak_or_insecure_settings_are_refused() {
        assert!(Unsubscriber::new("short", "https://x.test", true).is_err());
        assert!(Unsubscriber::new(SECRET, "http://x.test", true).is_err());
        assert!(Unsubscriber::new(SECRET, "http://localhost:1241", false).is_ok());
        assert!(Unsubscriber::new(SECRET, "ftp://x.test", false).is_err());
        assert!(Unsubscriber::new(SECRET, "https://x.test /bad", true).is_err());
    }

    #[test]
    fn install_and_current_round_trip() {
        let prev = current();
        install(Some(make()));
        assert!(current().is_some());
        install(None);
        assert!(current().is_none());
        if let Some(arc) = prev {
            install(Some((*arc).clone()));
        }
    }

    #[test]
    fn debug_hides_the_secret() {
        assert!(!format!("{:?}", make()).contains(SECRET));
    }

    /// CRM-R116: a link sent before links named anything, and one signed with a replaced secret,
    /// still work; an unknown format or key does not.
    #[test]
    fn old_links_survive_the_new_format_and_a_new_secret() {
        let (contact, campaign) = (Uuid::new_v4(), Uuid::new_v4());
        let mut version_one = Vec::new();
        version_one.extend_from_slice(contact.as_bytes());
        version_one.extend_from_slice(campaign.as_bytes());
        let tag = digest::hmac_sha256(SECRET.as_bytes(), &[&version_one]).unwrap();
        version_one.extend_from_slice(&tag);
        let version_one = URL_SAFE_NO_PAD.encode(version_one);
        let version_two = make().token(contact, campaign);

        let rotated = Unsubscriber::new(&SECRET.replace('0', "9"), "https://x.test", true).unwrap();
        for token in [&version_one, &version_two] {
            assert_eq!(make().verify(token), Some((contact, campaign)));
            assert_eq!(rotated.verify(token), None, "the old secret is not listed");
            let kept = rotated
                .clone()
                .with_previous(&format!(" {SECRET} ,"))
                .unwrap();
            assert_eq!(kept.verify(token), Some((contact, campaign)));
        }

        let mut bytes = URL_SAFE_NO_PAD.decode(&version_two).unwrap();
        assert_eq!(bytes[0], VERSION);
        // A format this build does not know, tagged correctly under a known key.
        bytes[0] = 3;
        bytes.truncate(37);
        let tag = digest::hmac_sha256(SECRET.as_bytes(), &[&bytes]).unwrap();
        bytes.extend_from_slice(&tag);
        assert_eq!(make().verify(&URL_SAFE_NO_PAD.encode(bytes)), None);
        assert!(rotated.with_previous("short").is_err());
    }
}
