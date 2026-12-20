---
name: contact-relationship-management-skill
description: Use when a person wants to try, run, configure or call the Contact Relationship Management (CRM) project: the demo stack, the Rust JSON API, the Svelte web client, the mobile apps, email modes, sign-in and the bridges. Not for changing the project's own code (use the maintainer skill).
---

# Contact Relationship Management: using the project

A CRM covering sales automation, marketing automation, customer support and analytics. A Rust JSON API (Axum, axa, sqlx,
PostgreSQL, Redis), a SvelteKit 3 / Svelte 5 browser client on the Lily Design System, and iOS (Swift) and Android (Kotlin)
apps. The specification in `spec/` is the source of truth.

## Be honest about the state

- **Not ready for production.** Use synthetic data only. No accreditation or certification is claimed (`spec/regulatory.md`).
- Do not put real personal data in examples, tests or fixtures.
- Translations (21 UI locales, 54 documentation-site locales, and role briefs in `locales/`) are machine drafts that no
  native speaker has reviewed. Never describe them as reviewed.
- A contact is a person-service record: the CRM stores a `person:<uuid>` reference, never a copy of a name or address.
- Consent comes first: nothing is sent to a contact without recorded consent, and a bridge never grants it.

## Try it

```bash
podman compose up --build          # PostgreSQL, Redis and the API; sign-in off, email simulated
curl http://localhost:1241/_health/live
```

Use Podman in instructions (CI still builds with Docker). The demo publishes the port on loopback only. The API path is `/api`
with no version in the path; the version is a header.

## Run the parts

| Part | Directory | Start |
| --- | --- | --- |
| Service | `contact-relationship-management-service-with-rust` | `cargo build`; tests need PostgreSQL 19 and Redis 8 |
| Web client | `contact-relationship-management-ui-with-svelte` | `pnpm install`, then the dev server (see its `AGENTS.md`) |
| iOS | `contact-relationship-management-mobile-app-with-swift` | Xcode 16+, `scripts/fetch-lily.sh` first |
| Android | `contact-relationship-management-mobile-app-with-kotlin` | JDK 17+, Android SDK, `scripts/fetch-lily.sh` first |
| Matcher | `contact-relationship-management-matcher-with-rust` | pure library for duplicate matching |

Prerequisites: Rust 1.100.1 (`rust-toolchain.toml`), Node 26, pnpm, Podman. Full steps: `INSTALL.md`.

## Configure

- **Sign-in.** Production refuses to start without authentication. `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH=0` is for
  synthetic demo data only. `CONTACT_RELATIONSHIP_MANAGEMENT_ALLOW_INSECURE=1` overrides the refusal: never set it where
  real or health-related data lives. Tokens are PASETO; Keycloak is an optional path (`spec/auth.md`).
- **Email.** Default is `simulated`: nothing is sent. Real sending needs `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE`
  (`smtp`, `brevo`, `mailjet`, `ses`, `azure`, `mailgun`, `sendgrid`) plus that mode's variables, and with `smtp` also
  `..._UNSUBSCRIBE_SECRET` (32+ characters) and `..._PUBLIC_URL`. A bad combination stops the service at start. The table is
  in `INSTALL.md`.
- **Bridges** to the project-portfolio and workforce-planning services are opt-in, set by URL, off while unset, and carry
  references and counts, never a record (`docs/tutorial-family-bridges.md`). The CRM works without them.

## Find answers

1. `README.md`, `INSTALL.md`, `docs/faq/index.md`.
2. The service README for endpoints; the OpenAPI document the running service serves.
3. `spec/index.md` for requirements (`CRM-R*`), decisions (`CRM-D*`) and tasks (`CRM-T*`). `spec/tasks.md` records what was
   verified and what was not; trust it over a guess.
4. `llms.txt` lists every document.

## When asked for something the project does not do

Say so and point at `spec/scope.md`. Do not invent endpoints, settings or guarantees. If a behaviour is not in the spec or the
code, report that you could not confirm it.
