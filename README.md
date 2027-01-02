# Contact Relationship Management

A central hub for managing interactions with customers and prospects across
the relationship lifecycle: sales automation, marketing automation, customer
support, and analytics.

> ⚠️ **Not ready for production.** The data is synthetic, and no real email
> is sent unless a real mail mode is configured. See the
> [path to production](locales/en-us/path-to-production/index.md) for what
> production means here and an estimate of how far each part has got, and
> [spec/regulatory.md](spec/regulatory.md).

## What changed in 0.8.2

This release brings the Lily Design System packages in the web UI and the documentation site up to date, moves the local
development mail server to Stalwart 1.3 and fixes `scripts/email-dev.sh up`. The Rust code has not changed, and there are
no new migrations. Upgrading from 0.7.5 or earlier, read the 0.8.0 notes below first.

## What changed in 0.8.0

Container images are published as 0.8.1, which also corrects the release's start-up check; 0.8.0 is on crates.io only.

This release adds consent profiles by jurisdiction, ticket themes, account teams and time-limited supplier support
access, and fixes the findings of the 31 December audit, security ones included. It has breaking changes: read
[Upgrading](CHANGELOG.md#upgrading) first, and back up, as the first retention sweep permanently deletes what was left
on records already removed.

## What changed in 0.7.5

This release fixes activity saves on mobile, preserves nurture progress across re-enrolment,
checks consent at delivery and keeps deal totals and exported amounts accurate. Apply both new
database migrations before starting the service. Outbox deployments can enable the
[optional event publisher](INSTALL.md#publishing-events).

## What changed in 0.7.4

The service now uses `contact-relationship-management-matcher` `0.2.5`, and GitHub Actions SHA
pins were updated in the repository workflows (`taiki-e/install-action` `2.91.8`) and the GitHub
Pages deploy workflow (`pnpm/action-setup` `6.1.1`, `actions/setup-node` `7.2.0`,
`actions/upload-pages-artifact` `5.0.1`) (`CRM-T455`, `CRM-T456`).

## What changed in 0.7.3

Upgraded `axa` to `0.31.0` (`rust-version` is now `1.99`; timed-out write requests return `504`
instead of `408`). `/metrics.prom` now exposes outbound TLS key-exchange group counts
(`tls_key_exchanges_total`). Cleared Svelte 5 deprecation warnings in the web UI and documentation
site, adapted deal-board undo to `@lilydesignsystem/svelte-kanban-board` `0.9.2`, and updated
dependencies within the two-day cooldown (`CRM-T451`–`CRM-T454`).

## What changed in 0.7.2

Tickets keep their original service targets when work resumes. Campaigns keep their first
audience even if it was empty. Team totals count each worker’s share of a sale once,
and the reports and attribution pages show exact monetary amounts.
Before upgrading, apply the [database migration described in the service changelog](contact-relationship-management-service-with-rust/CHANGELOG.md).

## Contents

- [contact-relationship-management-service-with-rust](contact-relationship-management-service-with-rust/) —
  JSON API in Rust on Axum and axa (PostgreSQL through sqlx).
- [contact-relationship-management-matcher-with-rust](contact-relationship-management-matcher-with-rust/) —
  library: the probability that two contact records are the same person.
- [contact-relationship-management-ui-with-svelte](contact-relationship-management-ui-with-svelte/) —
  Svelte client for sales, marketing, and support.
- [contact-relationship-management-mobile-app-with-swift](contact-relationship-management-mobile-app-with-swift/) —
  iOS app (SwiftUI, Lily Design System for Swift) for a rep or agent away from a desk.
- [contact-relationship-management-mobile-app-with-kotlin](contact-relationship-management-mobile-app-with-kotlin/) —
  Android app (Jetpack Compose, Lily Design System for Kotlin), the same screens.
- [spec](spec/index.md) — the cross-cutting specification, the single source
  of truth for both editions.
- [contact-relationship-management.github.io](contact-relationship-management.github.io/README.md) —
  the documentation site for GitHub Pages (static SvelteKit), published at
  <https://contact-relationship-management.github.io/>.
- [docs](docs/) — tutorials and reference material:
  [the family bridges](docs/tutorial-family-bridges.md) (the project portfolio
  and worker services, signed WPM events, the employment check),
  [frequently asked questions](docs/faq/index.md), and the NHS
  [DTAC 2.0](docs/united-kingdom/national-health-service/digital-technology-assessment-criteria/2.0/index.md)
  notes.

## Quick start

See [INSTALL.md](INSTALL.md). In short: `cd
contact-relationship-management-ui-with-svelte && pnpm install && CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR=on pnpm dev`,
then sign in as `example@example.com` for a guided tour on fictitious data, with
no service needed. [The first-tour tutorial](docs/tutorial-first-tour.md) walks
through it.

To run the API with PostgreSQL and Redis as well, `podman compose up --build`
from the repository root starts a demo with sign-in off and email simulated
([compose.yaml](compose.yaml)). It is for synthetic data only.
[The first-API-calls tutorial](docs/tutorial-first-api-calls.md) continues from
there with `curl`.

## GitHub Pages site

[contact-relationship-management.github.io/](contact-relationship-management.github.io/README.md)
is a static site of this README, INSTALL, the FAQ, the family-bridges tutorial, the
specification index, the locale status and the role briefs in all 54 locales
(Arabic and Urdu right to left), with a landing page, tutorials, Schema.org
JSON-LD entity/FAQ markup, per-locale search indexes, and comparison pages,
published at <https://contact-relationship-management.github.io/>. It is built and tested here
(`scripts/ci-check.sh site`) and exported to the read-only repository
`contact-relationship-management/contact-relationship-management.github.io`,
which deploys it with GitHub Actions.

To publish a change, from a clone with the `github-pages` remote:

1. After editing any document the site shows, run `pnpm run sync` in the site's
   directory (CI fails on a stale copy).
2. Commit, then run `make publish-github-pages` from the repository root. That runs
   `bin/publish-github-pages`, which checks the remote, the site's copy of the
   documents and a clean directory, then runs
   `git subtree push --prefix=contact-relationship-management.github.io github-pages main`.
3. Watch the deploy run in the exported repository.

The remote lives in each clone, so a new clone adds it once:
`git remote add github-pages git@github.com:contact-relationship-management/contact-relationship-management.github.io.git`

Never work in the exported repository. See
[spec/github-pages-site.md](spec/github-pages-site.md).

## Works on its own

This repository builds, runs and is tested **without** the project-portfolio (PPM) or workforce-planning (WPM)
repositories: nothing here depends on their code. The bridges are opt-in and off until configured
(`CONTACT_RELATIONSHIP_MANAGEMENT_PPM_SERVICE_URL`, `CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_URL`, `CONTACT_RELATIONSHIP_MANAGEMENT_WPM_WEBHOOK_SECRET`; see [INSTALL.md](INSTALL.md)); the inbound
webhook answers `404` while its secret is unset. A bridge carries references and counts, never a record.
Walk-through: [docs/tutorial-family-bridges.md](docs/tutorial-family-bridges.md).

## Documents

[INSTALL](INSTALL.md) · [CONTRIBUTING](CONTRIBUTING.md) · [RFC](RFC.md) ·
[NEWS](NEWS.md) · [CHANGELOG](CHANGELOG.md) · [COMPARISONS](COMPARISONS.md) ·
[BENCHMARKS](BENCHMARKS.md) · [GOVERNANCE](GOVERNANCE.md) ·
[MAINTAINERS](MAINTAINERS.md) · [SECURITY](SECURITY.md) · [post-quantum cryptography](spec/post-quantum-cryptography/index.md) ·
[AI_STATEMENT](AI_STATEMENT.md) · [CITATION.cff](CITATION.cff) ·
[LICENSE](LICENSE.md)

## Contact

Joel Parker Henderson <joel@joelparkerhenderson.com>
