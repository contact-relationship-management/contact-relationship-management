//! CRM-T373: sealed fields, link tokens and webhook signatures read hostile text without a panic,
//! and accept nothing but what was written. The domain's parsers have their own such tests.

use base64::Engine as _;
use contact_relationship_management_domain::hostile::Hostile;
use uuid::Uuid;

const ROUNDS: u32 = 5_000;

#[test]
fn a_changed_sealed_value_never_opens_to_something_else() {
    let key = base64::engine::general_purpose::STANDARD.encode([7_u8; 32]);
    let ring = crate::crypto::Keyring::from_spec(&format!("k1:{key}")).unwrap();
    let sealed = ring.seal("Ada's note").unwrap();
    let mut hostile = Hostile::new(5);
    for _ in 0..ROUNDS {
        let changed = hostile.text(&[&sealed, "enc:v1:k1:", "enc:v1:k2:AAAA", "enc:v9:k1:AAAA"]);
        match ring.open(&changed) {
            // Text without the prefix is a value from before encryption, passed through.
            Ok(plain) => assert!(plain == "Ada's note" || plain == changed, "{changed:?}"),
            Err(_) => assert_ne!(changed, sealed),
        }
        let _ = ring.needs_rotation(&changed);
        let _ = crate::crypto::Keyring::from_spec(&changed);
    }
}

#[test]
fn only_the_issued_link_token_names_a_contact() {
    let links = crate::unsubscribe::Unsubscriber::new(
        "a-secret-of-at-least-thirty-two-bytes",
        "https://crm.example.test",
        true,
    )
    .unwrap();
    let (contact, campaign) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let token = links.token(contact, campaign);
    let mut hostile = Hostile::new(6);
    for _ in 0..ROUNDS {
        if let Some(named) = links.verify(&hostile.text(&[&token, "AAAA"])) {
            assert_eq!(named, (contact, campaign));
        }
    }
}

#[test]
fn a_webhook_signature_holds_for_one_body_only() {
    let secret = "whsec_hostile-input";
    let body = br#"{"id":"1"}"#;
    let now = 1_796_000_000;
    let mut hostile = Hostile::new(7);
    for _ in 0..ROUNDS {
        let timestamp = hostile.text(&["1796000000", "-9223372036854775808"]);
        let signature = hostile.text(&["v1=00", "00", "sha256=ff"]);
        assert!(!crate::webhook::verify(
            secret, &timestamp, &signature, body, now
        ));
        let _ = crate::webhook::verify(
            secret,
            &timestamp,
            &signature,
            &hostile.bytes(&[r#"{"id":"1"}"#]),
            i64::MAX,
        );
    }
}
