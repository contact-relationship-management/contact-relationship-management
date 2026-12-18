//! The TLS provider of the process (CRM-R112, CRM-D29): `rustls` over `aws-lc-rs`, whose first
//! key-exchange group is the post-quantum hybrid `X25519MLKEM768`.
//!
//! The group list is `rustls`'s own default: the hybrid first and the classical groups kept after
//! it, so an older peer still connects. Nothing here pins or reorders it.
//!
//! **What it covers.** The HTTP clients, the SMTP sender and the Redis connections take the
//! process default. `sqlx` names its own provider, which is `aws-lc-rs` while no dependency asks
//! it for `ring`. A peer has to offer the hybrid too. See
//! `spec/post-quantum-cryptography/inventory.md`.

use rustls::crypto::CryptoProvider;

/// The provider this service installs: `aws-lc-rs` with `rustls`'s default groups.
#[must_use]
pub fn provider() -> CryptoProvider {
    rustls::crypto::aws_lc_rs::default_provider()
}

/// Make [`provider`] the process default.
///
/// Call it first in `main`: some libraries can install `ring`, which has no post-quantum group,
/// if nothing is installed yet, and the first installation is the one that stays. Calling it again is harmless.
pub fn install_provider() {
    // An error means a default is installed already.
    let _ = provider().install_default();
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rustls::crypto::CryptoProvider;
    use rustls::pki_types::{PrivatePkcs8KeyDer, ServerName};
    use rustls::{ClientConfig, NamedGroup, RootCertStore, ServerConfig};
    use rustls::{ClientConnection, ServerConnection};

    use super::provider;

    /// A peer with no post-quantum group: this provider, offering `X25519` only.
    fn classical() -> CryptoProvider {
        CryptoProvider {
            kx_groups: vec![rustls::crypto::aws_lc_rs::kx_group::X25519],
            ..provider()
        }
    }

    /// The group a client with this service's provider agrees with a server that has `server`'s.
    fn negotiated(server: CryptoProvider) -> NamedGroup {
        let signed = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
        let cert = signed.cert.der().clone();
        let key = PrivatePkcs8KeyDer::from(signed.signing_key.serialize_der());
        let mut roots = RootCertStore::empty();
        roots.add(cert.clone()).unwrap();
        let client_config = ClientConfig::builder_with_provider(Arc::new(provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let server_config = ServerConfig::builder_with_provider(Arc::new(server))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key.into())
            .unwrap();
        let name = ServerName::try_from("localhost").unwrap();
        let mut client = ClientConnection::new(Arc::new(client_config), name).unwrap();
        let mut server = ServerConnection::new(Arc::new(server_config)).unwrap();
        for _ in 0..8 {
            let mut wire = Vec::new();
            while client.wants_write() {
                client.write_tls(&mut wire).unwrap();
            }
            let mut unread = wire.as_slice();
            while !unread.is_empty() {
                server.read_tls(&mut unread).unwrap();
                server.process_new_packets().unwrap();
            }
            let mut wire = Vec::new();
            while server.wants_write() {
                server.write_tls(&mut wire).unwrap();
            }
            let mut unread = wire.as_slice();
            while !unread.is_empty() {
                client.read_tls(&mut unread).unwrap();
                client.process_new_packets().unwrap();
            }
            if !client.is_handshaking() && !server.is_handshaking() {
                break;
            }
        }
        assert!(!client.is_handshaking(), "the handshake did not finish");
        client.negotiated_key_exchange_group().unwrap().name()
    }

    #[test]
    fn the_hybrid_group_is_negotiated() {
        assert_eq!(negotiated(provider()), NamedGroup::X25519MLKEM768);
    }

    /// An older peer is not refused.
    #[test]
    fn a_classical_peer_still_connects() {
        assert_eq!(negotiated(classical()), NamedGroup::X25519);
    }

    /// What a client with this service's provider makes of a `ServerHello` of this version.
    fn answered_with(version: [u8; 2]) -> Result<(), rustls::Error> {
        let mut client = ClientConnection::new(
            Arc::new(
                ClientConfig::builder_with_provider(Arc::new(provider()))
                    .with_safe_default_protocol_versions()
                    .unwrap()
                    .with_root_certificates(RootCertStore::empty())
                    .with_no_client_auth(),
            ),
            ServerName::try_from("localhost").unwrap(),
        )
        .unwrap();
        client.write_tls(&mut Vec::new()).unwrap();
        // Version, 32 random bytes, no session id, ECDHE-RSA-AES128-GCM-SHA256, no compression.
        let mut hello = version.to_vec();
        hello.extend([7; 32]);
        hello.extend([0, 0xc0, 0x2f, 0]);
        let mut wire = vec![22, version[0], version[1], 0, 42, 2, 0, 0, 38];
        wire.extend(hello);
        client.read_tls(&mut wire.as_slice()).unwrap();
        client.process_new_packets().map(|_| ())
    }

    /// CRM-R102: an outgoing connection is TLS 1.2 or 1.3. A server that answers with 1.1 is refused;
    /// the same answer as 1.2 is taken, so it is the version that is refused.
    #[test]
    fn a_server_that_offers_less_than_tls_1_2_is_refused() {
        assert!(answered_with([3, 2]).is_err(), "TLS 1.1");
        assert!(answered_with([3, 1]).is_err(), "TLS 1.0");
        answered_with([3, 3]).expect("TLS 1.2");
    }

    /// The installation only holds if it comes before anything else can install `ring`.
    #[test]
    fn main_installs_the_provider_before_the_app_runs() {
        let main = include_str!("bin/main.rs");
        let install = main.find("tls::install_provider()").expect("not installed");
        let run = main.find("App::run(").expect("no App::run");
        assert!(install < run);
    }
}
