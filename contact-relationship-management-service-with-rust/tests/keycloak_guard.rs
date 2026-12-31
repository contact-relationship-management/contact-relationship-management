//! A Keycloak access token through the real blanket guard: authentication
//! (`request_claims`), the role map onto ABAC attributes, and the ABAC
//! decision, with `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH` on. DB-free: a local OIDC
//! provider (`authentication_verifier::test_idp`) stands in for Keycloak.
//!
//! One test function because the Keycloak verifier lives in a process-wide
//! `OnceLock` that reads the environment when `auth::init` first finds it
//! configured. Since CRM-T263 it shares the one test binary: it is `#[serial]`,
//! its variables are put back when it ends, and the verifier it leaves set is
//! harmless to the others, which send no Keycloak token (`--ignored` runs, the
//! ones that boot the app, do not run it at all). Built only with `keycloak`.

use authentication_verifier::test_idp::TestIdp;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, Method};
use contact_relationship_management::auth;
use serde_json::json;
use serial_test::serial;

use crate::scoped_auth::scoped;
use crate::scoped_env::ScopedEnv;

fn bearer(token: &str) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());
    h
}

async fn status(method: &Method, path: &str, headers: &HeaderMap) -> u16 {
    match auth::enforce_request(true, method, path, headers, &auth::policy().current()).await {
        Ok(()) => 200,
        Err((code, _)) => code.as_u16(),
    }
}

#[tokio::test]
#[serial]
async fn a_keycloak_token_is_authenticated_and_authorized_through_the_real_guard() {
    contact_relationship_management::tls::install_provider();
    let idp = TestIdp::start().await;
    let mut env = ScopedEnv::default();
    env.set(
        "CONTACT_RELATIONSHIP_MANAGEMENT_KEYCLOAK_URL",
        &idp.base_url,
    );
    env.set("CONTACT_RELATIONSHIP_MANAGEMENT_KEYCLOAK_REALM", "mxi");
    env.set(
        "CONTACT_RELATIONSHIP_MANAGEMENT_KEYCLOAK_AUDIENCES",
        "mxi-api",
    );
    env.set(
        "CONTACT_RELATIONSHIP_MANAGEMENT_KEYCLOAK_ROLE_MAP",
        &json!({ "editor": { "access": ["write"] }, "root": { "access": ["admin"] } }).to_string(),
    );
    auth::init().await;
    assert!(auth::keycloak_verifier().is_some(), "keycloak configured");

    let list = "/api/contacts";
    let merge = "/api/contacts/merge";
    let editor = bearer(&idp.token(|_| {}));
    let admin = bearer(&idp.token(|c| c["realm_access"] = json!({ "roles": ["root"] })));
    let nobody = bearer(&idp.token(|c| c["realm_access"] = json!({ "roles": ["offline_access"] })));

    // No credential, and public paths stay open.
    assert_eq!(status(&Method::GET, list, &HeaderMap::new()).await, 401);
    assert_eq!(
        status(&Method::GET, "/_health/live", &HeaderMap::new()).await,
        200
    );

    // `editor` maps to access=write: read and write, never delete or merge.
    assert_eq!(status(&Method::GET, list, &editor).await, 200);
    assert_eq!(status(&Method::POST, list, &editor).await, 200);
    assert_eq!(status(&Method::DELETE, list, &editor).await, 403);
    assert_eq!(status(&Method::POST, merge, &editor).await, 403);

    // `root` maps to access=admin: destructive allowed.
    assert_eq!(status(&Method::DELETE, list, &admin).await, 200);
    assert_eq!(status(&Method::POST, merge, &admin).await, 200);

    // A valid token with only unmapped roles is authenticated but grants
    // nothing: read-only under the default policy.
    assert_eq!(status(&Method::GET, list, &nobody).await, 200);
    assert_eq!(status(&Method::POST, list, &nobody).await, 403);

    // A directory group in the token's `groups` claim grants its mapped persona (CRM-R100).
    {
        let _mapped = scoped(|s| {
            s.group_persona_map = [(
                "/crm/administrators".to_string(),
                [("access".to_string(), vec!["admin".to_string()])].into(),
            )]
            .into();
        });
        let with_groups = |groups: serde_json::Value| {
            bearer(&idp.token(|c| {
                c["realm_access"] = json!({ "roles": [] });
                c["groups"] = groups;
            }))
        };
        let member = with_groups(json!(["/crm/administrators"]));
        let other = with_groups(json!(["/crm/visitors"]));
        let malformed = with_groups(json!("/crm/administrators"));
        assert_eq!(status(&Method::DELETE, list, &member).await, 200);
        assert_eq!(status(&Method::DELETE, list, &other).await, 403);
        // A claim that is not a list of names is refused, not read as no groups.
        assert_eq!(status(&Method::GET, list, &malformed).await, 401);
    }

    // Bad credentials are 401, never 200/403.
    let expired = bearer(&idp.token(|c| c["exp"] = json!(1_000_000_000)));
    let wrong_aud = bearer(&idp.token(|c| c["aud"] = json!(["other-client"])));
    assert_eq!(status(&Method::GET, list, &expired).await, 401);
    assert_eq!(status(&Method::GET, list, &wrong_aud).await, 401);
    assert_eq!(status(&Method::GET, list, &bearer("garbage")).await, 401);
    // A PASETO-shaped token is routed to the PASETO verifier (or refused
    // outright in a Keycloak-only build), never to Keycloak.
    assert_eq!(
        status(&Method::GET, list, &bearer("v4.public.AAAA")).await,
        401
    );
}
