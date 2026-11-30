---
name: contact-relationship-management-skill
description: How to install, run and use Contact Relationship Management (CRM), an open-source hub for contacts and accounts with relationship timelines, lead scoring, deal pipelines and forecasts, consent-first email campaigns, support tickets with SLAs, a knowledge base and dashboards, with a Rust Axum API and a SvelteKit client. Use when someone wants to try the demo, run the service or UI, configure email sending, call the API, or diagnose a startup or sign-in problem. Not production-ready. Not for changing the code (see contact-relationship-management-maintainer-skill).
---

# Using Contact Relationship Management

A central hub for the relationship lifecycle: sales automation (leads with rule-based scoring, Kanban deal pipelines,
stage-weighted forecasts), marketing automation (segments, campaigns, nurture sequences, **consent-first**), customer
support (tickets with SLA tracking, a knowledge base) and analytics (win rate, ROI, CLV, SLA health).

**Not ready for production.** The data is synthetic and no real email is sent unless a real mail mode is configured.
`locales/en-us/path-to-production/index.md` and `spec/regulatory.md` say what production would mean. Where this skill and
a repo document disagree, the document wins.

## Parts

| Directory | What |
|---|---|
| `contact-relationship-management-service-with-rust/` | JSON API on Axum and axa, PostgreSQL via sqlx; has no UI of its own |
| `contact-relationship-management-ui-with-svelte/` | SvelteKit client for sales, marketing and support; owns no data |
| `contact-relationship-management-matcher-with-rust/` | library: probability two contact records are the same person |
| `...-mobile-app-with-swift/`, `...-with-kotlin/` | iOS and Android apps with the same screens |
| `contact-relationship-management.github.io/` | static documentation site |

A contact is a **person-service record**, an account an organization-service record; the CRM stores the reference
(`person:<uuid>`) and its own relationship state, never a copy of a name or address. It works on its own: bridges to the
project-portfolio and workforce-planning services are opt-in by URL, off while unset (`docs/tutorial-family-bridges.md`).

## Run it

Prerequisites: Rust 1.100.0 (`rust-toolchain.toml`), PostgreSQL 18, Node and pnpm, Podman (`INSTALL.md`).

```bash
# One-command demo: PostgreSQL, Redis and the API. Sign-in OFF, email simulated, loopback only. Synthetic data only.
podman compose up --build
curl http://localhost:1241/_health/live

# The client UI with a guided tour on fictitious data, no service needed
cd contact-relationship-management-ui-with-svelte && pnpm install && pnpm dev     # sign in as example@example.com

# The service from source
cd contact-relationship-management-service-with-rust
podman compose -f compose.test.yaml up -d      # test PostgreSQL and Redis
cargo build && cargo test                       # DB-free tests; `cargo test -- --ignored` for database tests
```

`make run-demo` runs the demo service and UI; `make test` runs service and UI tests.

## Configure

- **Authentication**: production refuses to start without it. The demo's `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH=0`
  is for synthetic data only; `CONTACT_RELATIONSHIP_MANAGEMENT_ALLOW_INSECURE=1` overrides the refusal and must never be
  set for real or health-related data. For a real deployment use `APP_ENV=production` and `spec/auth.md`.
- **Email**: nothing is sent by default (campaign sends are simulated). Set
  `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE` to `smtp`, `brevo`, `mailjet`, `ses`, `azure`, `mailgun` or `sendgrid` plus that
  mode's variables (table in `INSTALL.md`). `smtp` also needs `..._UNSUBSCRIBE_SECRET` (32+ characters) and
  `..._PUBLIC_URL`. The service refuses to start on a bad combination.
- **Consent first**: nothing is sent to a contact without recorded consent; a bridge never grants it.

## Use the API

The service serves OpenAPI and Swagger, health routes (`/_health/live`) and `/metrics.prom`; the version is chosen with
the `Accepts-version` header. Read the served OpenAPI rather than guessing paths. Service README:
`contact-relationship-management-service-with-rust/README.md` (quick start, configuration, endpoints).

## Troubleshooting

- Service will not start: authentication is not configured, or a mail-mode combination is invalid; the log names it.
- Port 1241 busy: the demo publishes on loopback `1241`; stop the other project or change the mapping in `compose.yaml`.
- Nothing arrives by email: the default mode is simulated.
- Translations in other languages are machine-written until reviewed; do not call them reviewed.

## Where the docs are

`README.md`, `INSTALL.md`, `spec/index.md` (the specification), `spec/tasks.md` (`CRM-T*`), `COMPARISONS.md`,
`docs/` (tutorials, NHS DTAC 2.0 notes), `locales/` (role briefs in 16 languages), `CHANGELOG.md`, `llms.txt`. For
changing the repository use `contact-relationship-management-maintainer-skill`.
