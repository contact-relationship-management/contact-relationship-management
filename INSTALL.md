# Install and use

## Prerequisites

- Rust 1.101.0 (pinned in `rust-toolchain.toml`); the crates declare a minimum of 1.99 (`rust-version`, two releases behind stable 1.101)
- PostgreSQL 19 (or `podman compose`)
- Node.js and pnpm, for the front end

## Try it in one command (demo)

From a fresh clone, with no other repository:

```bash
podman compose up --build        # or: docker compose up --build
curl http://localhost:1241/_health/live
```

This starts PostgreSQL, Redis and the API ([compose.yaml](compose.yaml)). **Demo only:** sign-in is off, email is simulated,
and the port is published on this machine's loopback address only. Use synthetic data. The family bridges stay off until you
set their URLs, so nothing here needs the PPM or WPM repositories. For a real deployment, turn authentication on
(see [spec/auth.md](spec/auth.md)) and run with `APP_ENV=production`.

[Tutorial: first calls to the API](docs/tutorial-first-api-calls.md) continues from here with `curl`: a contact, consent,
a simulated campaign and the audit trail.

## Rust service

```bash
cd contact-relationship-management-service-with-rust
podman compose -f compose.test.yaml up -d   # test PostgreSQL and Redis
cargo build
cargo test                                   # DB-free unit and request tests
cargo test -- --ignored                      # database-backed tests
```

See the service [README](contact-relationship-management-service-with-rust/README.md)
for the quick start, configuration, and endpoints.

## Sending email

By default the service sends nothing: campaign sends are simulated. To send
real mail, set `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE=smtp` and the `CONTACT_RELATIONSHIP_MANAGEMENT_SMTP_*` variables. The
service refuses to start with a bad combination.

| Variable | Meaning |
|---|---|
| `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE` | `simulated` (default), `smtp`, `brevo`, `mailjet`, `ses`, `azure`, `mailgun` or `sendgrid` |
| `CONTACT_RELATIONSHIP_MANAGEMENT_BREVO_API_KEY` | `brevo` mode: the API key (sent as `api-key`) |
| `CONTACT_RELATIONSHIP_MANAGEMENT_MAILJET_API_KEY`, `CONTACT_RELATIONSHIP_MANAGEMENT_MAILJET_API_SECRET` | `mailjet` mode: the API key pair (basic auth) |
| `CONTACT_RELATIONSHIP_MANAGEMENT_SES_REGION`, `CONTACT_RELATIONSHIP_MANAGEMENT_SES_ACCESS_KEY_ID`, `CONTACT_RELATIONSHIP_MANAGEMENT_SES_SECRET_ACCESS_KEY` | `ses` mode (optional `CONTACT_RELATIONSHIP_MANAGEMENT_SES_SESSION_TOKEN`, and `CONTACT_RELATIONSHIP_MANAGEMENT_SES_CONFIGURATION_SET`, which SES events need). Static keys only; no instance-role lookup |
| `CONTACT_RELATIONSHIP_MANAGEMENT_AZURE_ENDPOINT`, `CONTACT_RELATIONSHIP_MANAGEMENT_AZURE_ACCESS_KEY` | `azure` mode: the Communication Services endpoint and its base64 access key; `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_FROM` must be a verified sender address |
| `CONTACT_RELATIONSHIP_MANAGEMENT_MAILGUN_API_KEY`, `CONTACT_RELATIONSHIP_MANAGEMENT_MAILGUN_DOMAIN` | `mailgun` mode (`CONTACT_RELATIONSHIP_MANAGEMENT_MAILGUN_API_BASE=https://api.eu.mailgun.net` for the EU region) |
| `CONTACT_RELATIONSHIP_MANAGEMENT_MAILGUN_SIGNING_KEY` | Mailgun's webhook signing key; Mailgun callbacks are verified with it (not with `CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET`) |
| `CONTACT_RELATIONSHIP_MANAGEMENT_SENDGRID_API_KEY` | `sendgrid` mode |
| `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_API_URL` | Override the vendor endpoint (a test double); `https` in production |
| `CONTACT_RELATIONSHIP_MANAGEMENT_SMTP_HOST`, `CONTACT_RELATIONSHIP_MANAGEMENT_SMTP_PORT` | The server; port defaults to 587 (465 with `implicit`) |
| `CONTACT_RELATIONSHIP_MANAGEMENT_SMTP_TLS` | `starttls` (default), `implicit` or `none` |
| `CONTACT_RELATIONSHIP_MANAGEMENT_SMTP_USERNAME`, `CONTACT_RELATIONSHIP_MANAGEMENT_SMTP_PASSWORD` | Set together, or neither |
| `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_FROM` | The `From` mailbox, for example `CRM <crm@example.org>` |
| `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_BATCH` | Contacts sent per batch (default 200); the job runs batches until done |
| `CONTACT_RELATIONSHIP_MANAGEMENT_SMTP_ACCEPT_INVALID_CERTS` | Development only; refused in production |
| `CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET` | 32+ characters; signs the unsubscribe link in every message. Required with `smtp` |
| `CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET_PREVIOUS` | Replaced secrets, comma-separated. Links already sent keep working while their secret is listed. To rotate: set the new secret and list the old one |
| `CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_URL` | The address recipients reach this service at, for the link (`https` in production). Required with `smtp` |
| `CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET` | 32+ characters; enables `POST /webhooks/email` for provider outcomes (delivered, hard or soft bounce, complaint). Requests carry `X-CRM-Timestamp` and `X-CRM-Signature: sha256=` (HMAC-SHA256 of `timestamp.body`); five-minute window |
| `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_ALLOW_PRODUCTION` | Required to use any real mode in production, because the vendor, agreement and legal review is open (CRM-T39) |
| `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_DEV_DOMAIN` | Development only: in `stub` upstream mode, mail goes to `<person id>@<domain>` |

With a real sender, `POST /api/campaigns/{pid}/run` checks the campaign and
hands the sending to a background job, answering `202` while it runs (`200`
once complete). In production, `workers.mode` is `BackgroundQueue` (jobs are
kept in PostgreSQL), so run a worker: `cargo run -- start --all`
in development, or a separate `start --worker` process. A job goes on
while contacts it has not tried remain; when only failed sends are left it stops
(the campaign stays `running`), and `run` again resumes it. Cancelling a
campaign stops the job at its next message: one already being handed to the
provider at that moment can still go.
Simulated mode, and the test configuration, still finish inside the request.

`POST /api/nurture/advance` mails due nurture steps through the same sender;
each step then needs a `body`. Nothing calls it for you: see [Scheduled calls](#scheduled-calls).

`brevo` and `mailjet` send through the vendor's HTTP API with `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_FROM`
and the same unsubscribe and webhook settings. Point the vendor's callback at
`POST {CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_URL}/webhooks/email/brevo` (bearer token, or a custom header
`X-CRM-Webhook-Token`) or `/webhooks/email/mailjet` (`https://crm:SECRET@host/…`
basic auth), with `CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET` as the secret. For the clouds:
SES publishes events to an SNS topic (add an HTTPS subscription to
`/webhooks/email/ses` with `https://crm:SECRET@host/…`; the service confirms the
subscription itself, for AWS hosts only; SNS message signatures are not
verified); Azure sends delivery reports through Event Grid (a webhook
subscription to `/webhooks/email/azure` with `X-CRM-Webhook-Token` as a
delivery property). Mailgun callbacks go to `/webhooks/email/mailgun` and
SendGrid's Event Webhook to `/webhooks/email/sendgrid` (basic auth in the URL;
SendGrid's ECDSA signature is not verified). Google Cloud has no email-sending
service of its own: use SendGrid or Mailgun, or its SMTP relay with
`CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE=smtp` (no outcome callbacks). These adapters follow the vendors'
documentation and have not been run against live accounts.

The CRM holds no email addresses. In `CONTACT_RELATIONSHIP_MANAGEMENT_UPSTREAM_MODE=http` it asks the
person service for an `email` field at send time and stores nothing.

### Local mail server

`scripts/email-dev.sh` runs [Stalwart](https://stalw.art) in Podman and
configures a domain `crm.test` (with a catch-all) and one account:

```bash
scripts/email-dev.sh up      # start and configure (safe to repeat)
scripts/email-dev.sh check   # send a message and read it back
scripts/email-dev.sh live    # run the service's real-SMTP test against it
scripts/email-dev.sh down    # stop; mail is kept
scripts/email-dev.sh reset   # stop and delete all mail
```

To send a campaign through it from the service:

```bash
CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE=smtp CONTACT_RELATIONSHIP_MANAGEMENT_SMTP_HOST=127.0.0.1 CONTACT_RELATIONSHIP_MANAGEMENT_SMTP_PORT=2587 \
CONTACT_RELATIONSHIP_MANAGEMENT_SMTP_USERNAME=crm@crm.test CONTACT_RELATIONSHIP_MANAGEMENT_SMTP_PASSWORD=crm-dev-password \
CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_FROM='CRM <crm@crm.test>' CONTACT_RELATIONSHIP_MANAGEMENT_SMTP_ACCEPT_INVALID_CERTS=1 \
CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_DEV_DOMAIN=crm.test \
CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET=dev-only-unsubscribe-secret-0123456789 \
CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_URL=http://localhost:1241 cargo run -- start
```

Mail lands in the `crm@crm.test` mailbox; read it over JMAP at
`http://127.0.0.1:8081` (`crm@crm.test` / `crm-dev-password`) or IMAPS on
`2993`. The web admin is the same address (`admin` / `dev-admin-change-me`).
**Development only**: fixed passwords, a self-signed certificate, loopback
ports. Details are in
`contact-relationship-management-service-with-rust/compose.email.yaml`.

## Publishing events

If you use the event outbox, set `CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_STREAM_URL` and
schedule `cargo run -- task publish_events` from the service directory. Review the
[receiver and acknowledgement requirements](spec/integrations.md#publishing-the-event-outbox-crm-t466)
before enabling publication.

## Scheduled calls

The server sends reminders and runs due workflows itself. SLA breaches and automatic closing, nurture steps, webhook
deliveries and retention happen only when something calls their route, so schedule `POST /api/sla/sweep`,
`POST /api/nurture/advance`, `POST /api/webhook-subscriptions/relay` and `POST /api/retention/sweep` with a service
or administrator token. The [operations runbook](spec/compliance/operations-runbook.md#5a-scheduled-calls) gives the
intervals and a command.

## Family bridges

The CRM has four bridges to its sibling services, the project portfolio
service (PPM) and the worker service (WPM), under `/api/bridges`. They are
admin only, except the events route, which is authenticated by its signature:

- a won deal opens a delivery idea in PPM;
- WPM's departments become teams, whose members are `person:` references;
- WPM posts signed hire and leave events that pause and resume a contact's
  marketing;
- the employment check asks WPM which contacts are its workers today.

The outbound bridges are stub-first: nothing leaves the process unless
`CONTACT_RELATIONSHIP_MANAGEMENT_UPSTREAM_MODE=http` is set.

| Variable | Meaning |
|---|---|
| `CONTACT_RELATIONSHIP_MANAGEMENT_UPSTREAM_MODE` | `http` sends the outbound calls; unset (or anything else) is stub mode |
| `CONTACT_RELATIONSHIP_MANAGEMENT_PPM_SERVICE_URL`, `CONTACT_RELATIONSHIP_MANAGEMENT_PPM_SERVICE_TOKEN` | PPM's base URL and an optional bearer token |
| `CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_URL`, `CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_TOKEN` | WPM's base URL and a bearer token. A token is sent only over `https` or to this machine |
| `CONTACT_RELATIONSHIP_MANAGEMENT_WPM_ORGANIZATION_REF` | The `organization:` URN the employment check asks about (CRM-R94). `CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_TOKEN` must belong to an HR identity of that organization in WPM. A value that is not an `organization:` URN stops the service from starting; unset, the check answers `502` in `http` mode |
| `CONTACT_RELATIONSHIP_MANAGEMENT_WPM_WEBHOOK_SECRET` | 32+ characters; enables `POST /api/bridges/wpm/events` (CRM-R92). Set the same value as WPM's `WPM_WEBHOOK_SECRET_<NAME>` for the subscription. Requests carry `x-wpm-signature: t=<unix>,v1=<hex>` (HMAC-SHA256 of `t.body`), with a five-minute window. Unset, the route is `404` |

The [family bridges tutorial](docs/tutorial-family-bridges.md) walks through a
signed hire and leave with `openssl` and `curl`, and through the employment
check. None of the bridges has been run against a running WPM or PPM.

## Svelte front end

**Guided tour:** set `CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR=on`, start the UI and press **Start the
tour** on `/tour`, or sign in as `example@example.com`. The tour is off when
the setting is absent. No email is sent and no service is needed; every screen shows fictitious data. Each sign-in gets its own copy of the
data, held in memory (at most 200 at a time).

```bash
cd contact-relationship-management-ui-with-svelte
pnpm install
CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR=on pnpm dev
```

To use a running service instead of the tour, the UI needs the service's
`/api` base in `CONTACT_RELATIONSHIP_MANAGEMENT_API_URL`. The proxy appends the path after `/api/proxy/`
to this value, and the default, `http://localhost:1241/api`, is a service
started as above, so only the authentication service needs setting:

```bash
AUTH_API_URL=http://localhost:<auth port> pnpm dev
```

A service elsewhere sets the whole base, `/api` included, for example
`CONTACT_RELATIONSHIP_MANAGEMENT_API_URL=https://crm.example.org/api`; a trailing slash is dropped.

Signing in that way needs the family authentication service at `AUTH_API_URL`
(the UI calls its `/api/auth/magic-link` and `/api/auth/token`). The CRM
service does not provide those routes.

To offer only single sign-on, set `PUBLIC_OIDC_SIGNIN_ENABLED=true` and
`PUBLIC_FEDERATION_ONLY=true` on the UI, and `AUTH_MAGIC_LINK_ENABLED=false` on
the authentication service. The UI keeps `/verify` open, because single sign-on
ends there, so it is the authentication service that stops e-mailed links.

The built server (`node build`, or the image from `Containerfile`) takes its own
address to be `https://` plus the `Host` header, and refuses every write from any
other. Over plain HTTP, set `ORIGIN` (for a trial, `ORIGIN=http://localhost:3000`),
or `PROTOCOL_HEADER=x-forwarded-proto` behind a proxy that sets that header. See
[serving the built server](contact-relationship-management-ui-with-svelte/README.md#serving-the-built-server).

See its [README](contact-relationship-management-ui-with-svelte/README.md).

## Whole-repo check

```bash
scripts/ci-check.sh <stage>
```

GitHub Actions and Woodpecker run the same stages, so a local pass is the CI pass. The stages:

| Stage | What it checks |
|---|---|
| `fmt`, `clippy` | Rust formatting and lints (warnings are errors), both feature sets |
| `test`, `test-db` | unit tests; the request tests against PostgreSQL |
| `front-end` | `svelte-check`, unit tests with coverage, the build, then `pnpm lint` (Prettier and ESLint) |
| `e2e` | Playwright in a browser, including the guided tour |
| `lint` | spelling (`typos`), GitHub workflow security (`zizmor`), Markdown (`rumdl`), the assurance pack and the documents' figures |
| `mutants` | `cargo mutants` over the domain rules and the matcher: it changes each rule a little, and a change no test notices is reported as missed. Slow (hours), so GitHub runs it weekly; run it on one file with `scripts/ci-check.sh mutants --no-config -f src/rules/<file>.rs -- --lib` |
| `api-types` | the UI's generated API types match the service's OpenAPI document |
| `supply-chain` | known vulnerabilities, licences and sources for Rust and the UI, and the SBOMs written to `sbom/` |
| `semver` | the matcher crate's public API against its last published release |
| `scripts` | `shellcheck` on `scripts/*.sh` and `bin/*`, the tests of those scripts, and the load tests' verdict logic (needs Node) |
| `coverage` | Rust line coverage with PostgreSQL and Redis; fails below 99% for the matcher or 97.2% for the service |

`typos`, `zizmor` and `rumdl` are installed with `cargo install typos-cli zizmor rumdl`.

This software is not ready for production ([path to production](locales/en-us/path-to-production/index.md)); use synthetic data only.
