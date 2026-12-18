//! Start-up safety checks for regulated deployments (CRM-T30).
//!
//! The family default is `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH` off so a developer can run the
//! service with no identity provider. That default must never reach
//! production unnoticed, so in the `production` environment the service
//! refuses to boot with enforcement off unless the operator says so
//! explicitly.

/// Why a production start was refused.
pub const INSECURE_REFUSAL: &str = "refusing to start in production with CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH off; \
    set CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH=1 (see spec/auth.md, activation runbook) or, to accept the risk \
    knowingly, CONTACT_RELATIONSHIP_MANAGEMENT_ALLOW_INSECURE=1";

/// Decide whether a start is allowed. `Ok(Some(warning))` means allowed but
/// the operator overrode the safe default; `Ok(None)` means fully safe.
///
/// # Errors
///
/// [`INSECURE_REFUSAL`] when `production` is true, enforcement is off, and
/// the explicit override is absent.
pub fn production_start_check(
    production: bool,
    require_auth: bool,
    allow_insecure: bool,
) -> Result<Option<&'static str>, &'static str> {
    if !production || require_auth {
        return Ok(None);
    }
    if allow_insecure {
        return Ok(Some(
            "CONTACT_RELATIONSHIP_MANAGEMENT_ALLOW_INSECURE is set: serving production traffic with authentication OFF",
        ));
    }
    Err(INSECURE_REFUSAL)
}

/// [`production_start_check`] over the process environment.
///
/// # Errors
///
/// As [`production_start_check`].
pub fn check_process(production: bool) -> Result<(), &'static str> {
    let allow = crate::settings::current().allow_insecure;
    if let Some(warning) = production_start_check(production, crate::auth::require_auth(), allow)? {
        tracing::error!("{warning}");
    }
    Ok(())
}

/// Why a start was refused when keys were supplied but none could be loaded.
pub const UNUSABLE_FIELD_KEYS: &str = "CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS or CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS_FILE is set \
    but no keyring could be loaded from it (an invalid key list or an unreadable file); refusing to start rather than \
    store plaintext";

/// Why a start was refused when encryption is required and no keys were supplied.
pub const MISSING_FIELD_KEYS: &str = "CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_FIELD_ENCRYPTION is on but no valid \
    CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS / CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS_FILE is configured";

/// Whether the field-encryption keys are as the operator asked (CRM-T41). Keys that were
/// `supplied` but did not give a keyring always stop the start: the operator meant to encrypt,
/// and a typo must not turn into plaintext at rest. With
/// `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_FIELD_ENCRYPTION` on (`required`), no keys at all also
/// stop it.
///
/// # Errors
///
/// [`UNUSABLE_FIELD_KEYS`] or [`MISSING_FIELD_KEYS`].
pub fn field_encryption_check(
    required: bool,
    supplied: bool,
    configured: bool,
) -> Result<(), &'static str> {
    match (configured, supplied, required) {
        (true, _, _) | (false, false, false) => Ok(()),
        (false, true, _) => Err(UNUSABLE_FIELD_KEYS),
        (false, false, true) => Err(MISSING_FIELD_KEYS),
    }
}

/// [`field_encryption_check`] over the process environment and keyring.
///
/// # Errors
///
/// As [`field_encryption_check`].
pub fn check_field_encryption() -> Result<(), &'static str> {
    let settings = crate::settings::current();
    field_encryption_check(
        settings.require_field_encryption,
        settings.field_keys.is_some()
            || settings
                .field_keys_file
                .as_deref()
                .is_some_and(|path| !path.trim().is_empty()),
        crate::crypto::current().is_some(),
    )
}

/// Why a start was refused when an ABAC policy was supplied but could not be loaded.
pub const UNUSABLE_ABAC_POLICY: &str = "CONTACT_RELATIONSHIP_MANAGEMENT_ABAC_POLICY or CONTACT_RELATIONSHIP_MANAGEMENT_ABAC_POLICY_FILE is set \
    but could not be read or parsed; refusing to start rather than fail open to the built-in default policy";

/// Whether a configured ABAC policy loaded cleanly. A supplied policy that fails to read or parse
/// always stops startup: silently falling back to `Policy::default_policy()` would strip masking
/// obligations and custom deny rules.
///
/// # Errors
///
/// [`UNUSABLE_ABAC_POLICY`] when a policy was configured but failed to load.
pub fn abac_policy_check(loaded: bool) -> Result<(), &'static str> {
    if loaded {
        Ok(())
    } else {
        Err(UNUSABLE_ABAC_POLICY)
    }
}

/// [`abac_policy_check`] over the process environment.
///
/// # Errors
///
/// [`UNUSABLE_ABAC_POLICY`] when an inline policy or policy file is configured but unreadable or
/// invalid.
pub fn check_abac_policy() -> Result<(), &'static str> {
    match crate::auth::try_policy_from_env() {
        Ok(_) => abac_policy_check(true),
        Err(error) => {
            tracing::error!(%error, "ABAC policy could not be loaded at start-up");
            abac_policy_check(false)
        }
    }
}

/// Why a start was refused when the Redis connection could go in the clear.
pub const REDIS_IN_THE_CLEAR: &str = "CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL could go in the clear; use \
    rediss:// or, on a network that encrypts its own traffic, set \
    CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_ALLOW_INSECURE=true";

/// Whether production may use this Redis address (CRM-R102, CRM-T279), as `DB_URL` is judged: over TLS, on
/// this machine, or `allowed` by the operator. An address that does not parse is left for the connection
/// to name. The address is never repeated, as it can hold a password.
///
/// # Errors
///
/// [`REDIS_IN_THE_CLEAR`].
pub fn redis_transport_check(
    url: &str,
    production: bool,
    allowed: bool,
) -> Result<(), &'static str> {
    use redis::{ConnectionAddr, IntoConnectionInfo as _};
    if !production || allowed {
        return Ok(());
    }
    let Ok(info) = url.into_connection_info() else {
        return Ok(());
    };
    let ConnectionAddr::Tcp(host, _) = info.addr() else {
        return Ok(());
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let this_machine = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if this_machine {
        Ok(())
    } else {
        Err(REDIS_IN_THE_CLEAR)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn production_redis_is_over_tls_or_on_this_machine_unless_allowed() {
        use super::redis_transport_check as check;
        for remote in [
            "redis://redis.example.com:6379",
            "redis://:secret@10.0.0.5:6379/1",
            "redis://localhost.example.com",
            "redis://[2001:db8::1]:6379",
        ] {
            assert_eq!(
                check(remote, true, false),
                Err(REDIS_IN_THE_CLEAR),
                "{remote}"
            );
            assert!(check(remote, true, true).is_ok(), "allowed: {remote}");
            assert!(
                check(remote, false, false).is_ok(),
                "not production: {remote}"
            );
        }
        for fine in [
            "rediss://redis.example.com:6379",
            "redis://localhost:6379",
            "redis://127.0.0.1",
            "redis://[::1]:6379",
            "unix:///run/redis.sock",
            "not a url",
        ] {
            assert!(check(fine, true, false).is_ok(), "{fine}");
        }
    }
    #[test]
    fn unusable_abac_policy_stops_startup() {
        assert!(abac_policy_check(true).is_ok());
        assert_eq!(abac_policy_check(false), Err(UNUSABLE_ABAC_POLICY));
    }
    #[test]
    fn field_encryption_is_required_only_when_asked() {
        use super::field_encryption_check as check;
        // (required, supplied, configured)
        assert!(
            check(false, false, false).is_ok(),
            "no keys, none asked for"
        );
        assert!(check(true, true, true).is_ok());
        assert!(check(false, true, true).is_ok());
        assert_eq!(check(true, false, false), Err(MISSING_FIELD_KEYS));
    }

    /// Keys that were given but could not be loaded stop the start whether or not encryption is
    /// required: before, the service logged an error and stored plaintext.
    #[test]
    fn supplied_keys_that_do_not_load_are_refused() {
        use super::field_encryption_check as check;
        assert_eq!(check(false, true, false), Err(UNUSABLE_FIELD_KEYS));
        assert_eq!(check(true, true, false), Err(UNUSABLE_FIELD_KEYS));
    }

    use super::*;

    #[test]
    fn non_production_is_never_blocked() {
        assert_eq!(production_start_check(false, false, false), Ok(None));
    }

    #[test]
    fn production_with_auth_is_safe() {
        assert_eq!(production_start_check(true, true, false), Ok(None));
    }

    #[test]
    fn production_without_auth_is_refused() {
        assert_eq!(
            production_start_check(true, false, false),
            Err(INSECURE_REFUSAL)
        );
    }

    #[test]
    fn explicit_override_allows_with_a_warning() {
        assert!(matches!(
            production_start_check(true, false, true),
            Ok(Some(_))
        ));
    }

    #[test]
    fn process_checks_succeed_under_default_non_production_env() {
        assert!(check_process(false).is_ok());
        assert!(check_field_encryption().is_ok());
        assert!(check_abac_policy().is_ok());
    }
}
