# Cryptography inventory

This project's inventory under the [guidance](index.md), as it stood on 2026-12-04 (CRM-T356). **No cryptographer or
security officer has reviewed it, and nothing here makes the software "quantum-safe" or compliant with anything.**
"At risk" means at risk from a quantum computer only. "Owner" is who can change it: the **maintainer** of this
repository, or the **deployer**.

## Connections: key exchange

| Hop | Library | Hybrid `X25519MLKEM768` | At risk | Owner |
| --- | --- | --- | --- | --- |
| Browser or app to the UI or API | the deployer's TLS proxy; the service and UI listen in plain HTTP | not set by this repository | until the proxy offers it | deployer |
| UI server to the API and identity provider | Node.js 26 (`distroless/nodejs26-debian13`, CRM-T402; previously Node.js 24.14.0 / OpenSSL 3.5.5); no curve is set in code | agreed by the earlier UI image's Node `fetch` with a local server (2026-12-05); not re-captured on Node 26 | no, over TLS to a peer that has it | maintainer (image), deployer (TLS) |
| Service to HTTP peers: person, organization and worker services, bridges, webhooks, mail provider APIs, token key set, Keycloak | `reqwest` on `rustls` and `aws-lc-rs` (CRM-R112) | offered first | only if the peer lacks it | maintainer, peer |
| Service to SMTP | `lettre` on the same provider | offered first | only if the peer lacks it or has no TLS 1.3 | maintainer, peer |
| Service to Redis (`rediss://`) | `redis` on the same provider | offered first | only if the peer lacks it | maintainer, deployer |
| Service to PostgreSQL | `sqlx` on `rustls` and `aws-lc-rs` (CRM-R112) | offered first | if TLS is off, or the server does not offer it (its default does not) | maintainer, deployer |
| iOS and Android apps to the service | `URLSession`, `HttpURLConnection`; nothing is pinned | whatever the operating system does; not established | depends on the device | platform, deployer |
| Administration: SSH, VPN, backups in transit | the deployer's | not set by this repository | possibly | deployer |

**The database hop.** Since `axa` 0.25 (2026-12-06; now `axa` 0.31.0) `sqlx` uses `aws-lc-rs`. The deployer still has to turn TLS on in
`DB_URL`, and the server needs `ssl_groups = 'X25519MLKEM768:X25519:prime256v1'` on PostgreSQL 18 or later (19 here) with OpenSSL 3.5
or later; its default does not offer the hybrid. The compose files here run the database without TLS and are for
synthetic data.

`ring` stays in the dependency tree only through `jsonwebtoken` 9.3.1 (`authentication-verifier`, `axum-keycloak-auth`)
and `rusty_paseto` 0.10.2 (`authentication-verifier`); `rustls`, `sqlx-core`, `reqwest`, `lettre` and `redis` no longer
pull it in (verified 2026-12-20). Because `ring` remains in the lockfile, it is not banned in `deny.toml`. The binary
installs `aws-lc-rs` explicitly before any other crate can install `ring`.

## Data at rest, signatures and tokens

| Use | Algorithm | Where | At risk | Harm if broken | Owner |
| --- | --- | --- | --- | --- | --- |
| Sealed columns, sensitive custom fields, and file attachments | AES-256-GCM, value `enc:v1:<key id>:…` (text) and `CRMENC1\0` binary envelope (attachments) | `src/crypto.rs`, `src/attachments.rs` | no | | maintainer |
| How the field keys are stored and wrapped | the deployer's secret store | environment or file | **now**, if wrapped with RSA or elliptic curves | all sealed fields | deployer |
| Database disks and backups | the deployer's | | **now**, if keys are wrapped with RSA or elliptic curves | all stored data | deployer |
| Sign-in tokens | PASETO v4.public (Ed25519); Keycloak JWT as the issuer signs | `authentication-verifier` | later | forged sign-in | maintainer, identity provider |
| Unsubscribe links | HMAC-SHA-256; the token names its format and key | `src/unsubscribe.rs` | no | | maintainer |
| Confirmation and preference links | random, kept as SHA-256; from UUID version 4 | `src/link_tokens.rs` | no | | maintainer |
| Inbound and outbound webhooks | HMAC-SHA-256 | `src/webhook.rs`, `src/webhooks.rs`, domain `rules` | no | | maintainer, peer |
| Mail provider request signing | HMAC-SHA-256 | `src/provider_cloud.rs`, `src/provider_api.rs` | no | | provider |
| Audit chain, idempotency digests | SHA-256 | domain `rules/audit_chain.rs`, `src/idempotency.rs` | no | | maintainer |
| Sign-in from the apps (PKCE) | SHA-256 | the apps | no | | maintainer |
| Release images and SBOMs | cosign keyless signing, build provenance | `.github/workflows/release.yml` | later | a forged build | Sigstore, GitHub |
| Web and app certificates, store signing | RSA or elliptic curves | not in this repository | later | a false peer or build | deployer, platforms |

Contact records and notes are personal data that may have to stay secret for years, longer where they touch health.
No key or signature of this project is fixed in a device. No long-lived key or backup is re-wrapped by this repository.

## Where a sign-in token is held, and its size

An ML-DSA-65 signature is 3,309 bytes, 4,412 characters in base64url, so a token would be about 5 to 6 KB.

| Place | Limit | Seen on 2026-12-05 |
| --- | --- | --- |
| Database columns, Redis, cookies | none hold it: the browser's cookie is an opaque session id, link tokens are other things | read |
| UI server to the service (`Authorization`) | none set | a unit test forwards 8,000 characters |
| The service, over a socket | `hyper`'s defaults, as `axa` leaves them | the built binary answered headers of 6,000, 16,000 and 64,000 characters, with sign-in off |
| The service's layers with sign-in on | none | a request test with a 6,000-character token (signed with Ed25519, padded) |
| iOS and Android apps | sent as a header; no store of it was found | read |
| A reverse proxy or load balancer in front | its own; nginx and others default to a few KB per header | **not checked**: the deployer's |
| The identity provider, which issues it and takes it back at sign-out | its own | **not checked** |

## Seeing what is negotiated

`scripts/check-tls-group.sh` needs OpenSSL 3.5 or later. It exits 0 only for `X25519MLKEM768`.

- `peer host:port`: whether a peer agrees the hybrid with OpenSSL. A deployer runs it against each service, database
  proxy, mail server and identity provider; it shows what the peer offers, not what this service negotiated.
- `client <command>`: which group a client of ours agrees with a local server.

Inside the service, `GET /metrics.prom` publishes `tls_key_exchanges_total{group="…"}` from
`axa::tls::key_exchanges()` for connections that use the process provider (`reqwest`, `lettre`, `redis`), with example
alert `CrmTlsClassicalKeyExchange` in `config/prometheus-alerts.example.yml`. `sqlx` names `aws-lc-rs` directly and
is not counted there.

Seen on 2026-12-05 from images built that day from the working tree, both `X25519MLKEM768`: the service image
fetching its token key set, and Node 24.14.0 (OpenSSL 3.5.5) in the UI image fetching a URL. The peer was a local
`openssl s_server` (4.1.0) with a self-signed certificate: the group is agreed before the certificate is judged. No
handshake with a real database, Redis, mail server or identity provider was captured.

## Cryptographic dependencies

`scripts/check-crypto-inventory.py` (the `pins` stage) fails when a runtime dependency of the Rust crates or the web UI
is neither here nor classed in the script as doing no cryptography (CRM-R114). It does not read the Swift or Kotlin
manifests, development dependencies or transitive dependencies. A dependency cannot appear in both
categories. For example, `futures-util` schedules concurrent import lookups and webhook work
(CRM-T457). The HTTP client still handles the connections.

| Dependency | What it does here |
| --- | --- |
| `rustls` | the process's TLS provider (`aws-lc-rs`) |
| `reqwest` | outbound HTTPS |
| `lettre` | SMTP over TLS |
| `redis` | Redis over TLS |
| `sqlx` | PostgreSQL over TLS (`aws-lc-rs`) |
| `axa` | installs the counting `aws-lc-rs` provider and turns on `aws-lc-rs` for `rustls` and `sqlx` |
| `authentication-verifier` | verifies sign-in tokens |
| `aes-gcm` | field and file-attachment encryption (`src/crypto.rs`, `src/attachments.rs`) |
| `hmac` | signed links and webhooks |
| `sha2` | hashes |
| `uuid` | random identifiers, two of which make a link token |

## Against the guidance's rules

| Rule | State |
| --- | --- |
| 1 No cryptography of our own | maintained libraries only |
| 3, 4 Hybrid preferred, platform's list | done for the service's own clients, the database included (CRM-R112); no group or curve is pinned |
| 5 Native, reviewed code | `aws-lc-rs` |
| 6 Values name their algorithm and key | sealed fields do, and an unknown format is refused (CRM-R113); PASETO and webhook signatures do; unsubscribe tokens name their format and key, and audit hashes their algorithm (CRM-R116); link-token, fingerprint and attachment hashes name neither |
| 7 One small interface | HMAC and SHA-256 in one module (CRM-R115); changing the algorithm is a code change, not configuration; AES-GCM is in `src/crypto.rs` |
| 8 Sizes not assumed | checked for sign-in tokens, as below; the deployer's proxy and the identity provider were not (CRM-T359) |
| 9 A fallback is seen | **partly**: `tls_key_exchanges_total{group="…"}` on `/metrics.prom` counts completed handshakes by group on the process provider (`reqwest`, `lettre`, `redis`); `sqlx` names `aws-lc-rs` itself and is not counted, and `scripts/check-tls-group.sh` asks a peer from outside by hand (CRM-T360, CRM-T451) |
| 10 Availability | classical groups are kept; nothing is refused |
| 11 Inventory cannot go stale | CRM-R114, within the limits above |
| 12 No claim | none made |

## Not done, not verified

- No handshake with a deployed peer was captured. The negotiated group is tested in memory between two `rustls` ends, and
  was seen once from the built binary to a local `openssl s_server` 4.1.0 (the token key-set fetch, 2026-12-04). SMTP and
  Redis over TLS were not captured.
- No CycloneDX CBOM. No data-protection assessment. The dates that bind a deployer's country or sector were not checked.
- Nothing was measured from an iOS or Android device. The UI image handshake was captured on the earlier Node.js 24.14.0 image (2026-12-05), not yet re-captured on the Node.js 26 image.
