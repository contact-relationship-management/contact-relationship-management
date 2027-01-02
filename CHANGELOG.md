# Changelog

All notable changes to this repository are summarized here. The format is
based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Each
subproject keeps a detailed changelog:

- [Rust service](contact-relationship-management-service-with-rust/CHANGELOG.md)
- [Svelte front end](contact-relationship-management-ui-with-svelte/CHANGELOG.md)
- [iOS app](contact-relationship-management-mobile-app-with-swift/CHANGELOG.md)
- [Android app](contact-relationship-management-mobile-app-with-kotlin/CHANGELOG.md)

## [Unreleased]

## [0.8.2] — 2027-01-02

### Changed

- Lily Design System packages in the web UI and the documentation site, and the local development mail server
  (Stalwart 1.3), are up to date.

### Fixed

- `scripts/email-dev.sh up` configures the development mail server again.

## [0.8.1] — 2027-01-01

### Fixed

- The release's start-up check of the web UI image asks over IPv4, so it passes on Ubuntu 26.04 runners (CRM-T575).
  0.8.0 reached crates.io, but its container images and GitHub release were not published; 0.8.1 is the first release
  of both with the changes listed under 0.8.0.

## [0.8.0] — 2027-01-01

### Security

- A bounce recorded during a contact merge is lost when the merge is undone ([GHSA-jjp4-fhxj-cj8c](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-jjp4-fhxj-cj8c)).
- Undoing a lead import leaves attached files and custom field values behind ([GHSA-w77f-2jwp-h47p](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-w77f-2jwp-h47p)).
- A merge can leave a nurture enrolment active under a withdrawn purpose ([GHSA-jrp5-w7x4-86x4](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-jrp5-w7x4-86x4)).
- Concurrent web form submissions can create two contacts for one person ([GHSA-93rh-jr2x-q5fv](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-93rh-jr2x-q5fv)).
- Masked readers can read sensitive custom fields, files and tags on accounts ([GHSA-j5pv-58m2-r3jh](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-j5pv-58m2-r3jh)).
- A contact merge ignores consent withdrawn for phone, SMS and post ([GHSA-x365-p3p4-6v8r](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-x365-p3p4-6v8r)).
- A contact merge drops the consent jurisdiction of the merged contact ([GHSA-6p98-qjpr-8jmm](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-6p98-qjpr-8jmm)).
- Recipient addresses are stored and logged in mail provider error text ([GHSA-59v4-cgwf-8v4v](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-59v4-cgwf-8v4v)).
- A contact merge can cause a message to be sent again ([GHSA-wcxr-qw4r-9893](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-wcxr-qw4r-9893)).
- The mail provider client follows redirects ([GHSA-64qf-pm6q-xmh2](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-64qf-pm6q-xmh2)).
- Misspelt security settings are read as off ([GHSA-wxh7-vj4x-fhvr](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-wxh7-vj4x-fhvr)).
- The iOS privacy cover does not cover the activity form ([GHSA-3cqq-4hmx-cjxf](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-3cqq-4hmx-cjxf)).
- Also fixed, in features no release had shipped: an approved supplier could take break-glass access and read unmasked;
  the exit export accepted a typed name as its second approval; and other faults in the new consent, retention, export,
  support-grant and encryption features (CRM-T482 to CRM-T512).

### Upgrading

- Run the ten new migrations before starting the service. One of them removes addresses from stored send error texts.
- **Breaking:** the exit export needs a second administrator's approval in their own signed-in request.
- **Breaking:** an on/off setting with an unrecognised value now stops the service or the web UI at start-up. Check your
  settings first (CRM-T489, CRM-T543).
- `check` refuses every configuration that `start` would refuse, and a residency rule now also covers the event
  receiver.
- The first retention sweep after upgrading permanently deletes attachments, tags, links and custom field values left
  on leads, accounts and deals already removed. Back up first if you may need them.
- Anyone signed in to the web UI has to sign in again. Federated-only deployments also set
  `AUTH_MAGIC_LINK_ENABLED=false` on the authentication service.

### Added

- Consent rules as jurisdiction profiles: editable profiles and purposes, consent per channel, a jurisdiction on a
  contact, campaign or nurture sequence, counts by profile in the campaign preview, and sender details in commercial mail
  (CRM-T166).
- Ticket themes with a recurrence view, a team on a ticket, leadership pack outcomes, a contact-load view, account teams,
  roles and dates on network memberships, engagement exercises and deferring a possible duplicate (CRM-T319, CRM-T320,
  CRM-T324, CRM-T326, CRM-T328).
- Supplier support access that a person at the customer approves, with a time limit, early revoke and an export
  (CRM-T280).
- An exit export approved by two people, retention horizons per table and an erasure certificate template (CRM-T285).
- Encryption of file attachments at rest, with key rotation (CRM-T279).
- A task that hands over every attached file readable and checked before keys are destroyed (CRM-T582).
- A setting that maps directory groups to personas, and hiding magic links when sign-in is federated only (CRM-T277).
- Metrics and an alert for a lagging audit stream (CRM-T281).

### Changed

- The toolchain is Rust 1.101.0 and the minimum supported version is 1.99.
- The web UI uses `axa-sveltekit-bff` and TypeScript 7.1.2 (CRM-T458).

### Fixed

- Fixed import undo and retries, report quotas, webhook delivery, paging of exchange rates and lists on the web and
  mobile apps, and other findings of the second December audit (CRM-T457).
- A release needs a passing Swift run for the iOS app, and a scheduled job's failure stays on its status page across
  skipped runs (CRM-T570, CRM-T574).
- The pre-push gate records every way past it, the demo test fails when set-up fails or another server answers, and the
  changed-lines mutation gate fails without its base commit (CRM-T571 to CRM-T573).
- The runbook and INSTALL name the calls a deployment has to schedule, the tour commands turn the tour on, and the
  readiness page, SECURITY.md and other documents are corrected (CRM-T578 to CRM-T581).
- Web UI sign-in, the public help centre, ticket themes and the display of failed loads; the lint and API-type gates
  run again (CRM-T540 to CRM-T548).
- Merging contacts, retention, the subject-access export, send errors and consent profiles keep their limits
  (CRM-T500 to CRM-T512).
- Elevations, masked account reads, support grant revocation and the Keycloak group claim (CRM-T482 to CRM-T490).
- Large insight answers, `db truncate`, the audit-stream alert, attachment key rotation and other service faults
  (CRM-T520 to CRM-T535).
- The Android log form stays on screen while saving, the iOS privacy cover covers every sheet, and the site's sitemaps
  list the evaluation pages (CRM-T560 to CRM-T563).

## [0.7.5] — 2026-12-27

### Added

- Added the optional `publish_events` task for acknowledged event outbox delivery (CRM-T466).

### Fixed

- Fixed mobile activity saves and retries, deal forecasts, amount precision and upload limits.
- Preserved delivery progress through retention, enforced retry limits and corrected final consent checks, webhook timing, workflow previews and configuration validation.
- Corrected demo setup, benchmark verdicts and CI records (CRM-T459 through CRM-T476).

### Changed

- Updated Rust dependencies including matcher 0.2.6 and axa 0.31.1, mobile Lily and Android libraries, build tools and pinned images. Scoped Pages deployment permissions to the deploy job (CRM-T477).

## [0.7.4] — 2026-12-26

### Changed

- Moved the service dependency on `contact-relationship-management-matcher` from `0.2.4` to `0.2.5`, updated `taiki-e/install-action` to `2.91.8`, and updated the GitHub Pages workflow's pinned actions (`pnpm/action-setup` `6.1.1`, `actions/setup-node` `7.2.0`, `actions/upload-pages-artifact` `5.0.1`) (`CRM-T455`).

## [0.7.3] — 2026-12-26

### Added

- Exposed outbound TLS key-exchange group counts (`tls_key_exchanges_total{group="…"}`) on `/metrics.prom` using `axa::tls::install_counting_provider()` so classical fallbacks are observable (`CRM-R112`, `CRM-T451`, `CRM-T452`).

### Changed

- Updated dependencies within the two-day cooldown and Lily Design System packages (`CRM-D30`): `croner` 5.1.2, `jsonschema` 0.67.0, `thiserror` 2.0.24, `@sveltejs/kit` 3.7.0, adapters, `vite` 8.4.6, `marked` 18.4.4, `@lilydesignsystem/*`, `taiki-e/install-action` 2.91.7, and `github/codeql-action` 4.39.7 (`CRM-T453`).
- Upgraded `axa` to `0.31.0` and `axa-test` to `0.22.0` (skipping the two-day publish-age cooldown on the owner's instruction) and raised the minimum supported Rust version (`rust-version`) from `1.98` to `1.99` across all three Rust crates (CRM-T451). Timed-out write requests now return `504` instead of `408` (`code` remains `request_timeout`).
- Migrated deprecated Svelte `{@const}`, `class:`, and `use:enhance` usages in the web UI and documentation site to Svelte 5 `{const ... = $derived(...)}`, `class` arrays/objects, and `{@attach fromAction(enhance)}` (`CRM-T452`).

## [0.7.2] — 2026-12-25

### Fixed

- Tickets keep their original service targets and working hours when they resume. Campaigns keep their first audience, even when empty.
- Team totals count each share once. Reports apply their row limit after conversion and suppression. The web UI shows exact amounts and flags failed refreshes.
- Apply the database migration before upgrading the service. See the [service changelog](contact-relationship-management-service-with-rust/CHANGELOG.md) for upgrade details (CRM-T450).

## [0.7.1] — 2026-12-25

### Added

- The contact's page says when marketing to the contact is stopped, why and since when, and lets a user who may delete the contact lift the stop (CRM-T448).

### Changed

- How many records carry a tag, what a workflow's dry run would do, and the retention report leave out the records the caller may not read (CRM-T447). The actions themselves still reach every record.

### Fixed

- A setting refused at start-up says what it must be. A secret that is too short was said to need to be "a number within its range" (CRM-T449).

## [0.7.0] — 2026-12-24

### Added

- An erasure can keep a keyed one-way fingerprint of a person who had asked not to be contacted, so that marketing stays stopped if they are added again under the same person reference (CRM-T379). Off by default: nothing is kept until `CONTACT_RELATIONSHIP_MANAGEMENT_DO_NOT_CONTACT_KEY` is set. Take privacy advice first. Adds a table.

### Changed

- Counts of leads and contacts leave out the ones the caller may not read (CRM-T444): reports, the executive pack, the campaign funnel and the data-protection views.
- Quota and team attainment are refused (`403`, error `hidden_deals`) when they would credit a deal the caller may not read, and the quotas page says so instead of showing a figure (CRM-T445).
- Stored forecast snapshots and their trend are refused (`403`, error `hidden_deals`) to a caller who may not read every deal (CRM-T446).
- A campaign's audience is fixed at its first run: a contact who becomes eligible while it is running waits for the next campaign (CRM-T399). Consent is still checked before each message.
- An account is read and changed by its owner and tier (`resource.owner`, `resource.owner_ref`, `resource.tier`), as contacts and deals are by theirs, in its own routes and in every list, view, report and search that shows accounts (CRM-T403). A deployment whose policy has a rule on `resource.owner` should check it: the rule now reaches accounts. The reference policy behaves as before.

## [0.6.5] — 2026-12-24

### Fixed

- A report of deals or tickets leaves out the ones the caller may not read, in counts and in sums, as the dashboards already did (CRM-T443). Reports of contacts and leads still count them all.

## [0.6.4] — 2026-12-24

### Added

- A page for business calendars in the web UI, `/business-calendars`, and the choice of one for an SLA policy (CRM-T441).
- Working hours in a business calendar can end at midnight, written `24:00` (CRM-T442).

## [0.6.3] — 2026-12-24

### Added

- An administrator can run a waiting job again or clear it, from **Waiting jobs** or the API, and the list names the campaign (CRM-T384). Campaign sends that failed are listed too (CRM-T437).
- An SLA policy can be changed or removed through the API (CRM-T438).
- A page for SLA policies in the web UI, `/sla-policies` (CRM-T439).

### Fixed

- The exchange rates and quotas pages fit a phone (CRM-T440).

## [0.6.2] — 2026-12-23

### Fixed

- Two people changing one record's tags keep each other's changes (CRM-T434).

### Changed

- The evaluation pages name Codefloe.com, not Codeberg.org, as the code escrow in the EU (CRM-T433).
- Dependencies: the Lily Design System pickers, calendar, gantt chart and kanban board, Svelte, axa 0.27.1 and tokio, within the cooldown (CRM-T435).

## [0.6.1] — 2026-12-23

### Security

- **High:** with Mailgun, a complaint or bounce sent again after a failure could be refused, so the person could be mailed again. The [service changelog](contact-relationship-management-service-with-rust/CHANGELOG.md) describes it (CRM-T431). [GHSA-pc73-wq9h-cm9p](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-pc73-wq9h-cm9p)

## [0.6.0] — 2026-12-23

### Security

- Ten vulnerabilities found by the project's own audit of 0.5.0, five of them high: consent, erasure, access to contacts, mail suppression, stored secrets, webhook addresses and sign-in links. The [service](contact-relationship-management-service-with-rust/CHANGELOG.md) and [front end](contact-relationship-management-ui-with-svelte/CHANGELOG.md) changelogs describe each (CRM-T424 to CRM-T428).
- `rusty_paseto` 0.10.2, for RUSTSEC-2026-0714 (CRM-T422).

### Fixed

- The findings of the [audit of 2026-12-22](docs/audits/2026-12-22.md): campaigns, consent, retention, tickets, the matcher, the web UI and the mobile apps (CRM-T422 to CRM-T428). The component changelogs list them. The service uses matcher 0.2.4 (CRM-T429). After upgrading, run `cargo run -- task repair_erasures` in the service directory (`/app/crm-service task repair_erasures` in the image).
- A release tag publishes nothing until CI has passed for that commit on `main` (CRM-T423).
- The default pre-push run scans for secrets, and a renamed file is checked in the project it left as well as the one it joined (CRM-T423).
- The weekly job smokes images built from the checkout rather than v0.3.0, and a scheduled job that has not run for days is reported as overdue. `scripts/image-smoke.sh` and `scripts/ui-image-smoke.sh` need an image argument (CRM-T423).
- `bin/test-demo` fails when the UI does not start, and `make run-demo` starts the service and the UI together (CRM-T423).

## [0.5.0] — 2026-12-20

### Fixed

- Added an API request test for time-decay attribution at and above the former 128-bit weight-product overflow limit
  (`134_217_728` and `9_007_199_254_740_993` minor units), closing the remaining verification gap of `CRM-T397` and
  re-assessing/removing `docs/audits/codex-2026-12-03.md`.
- A campaign send kept a database connection for as long as the mail provider took to answer. In development, with a
  pool of one, a single slow send stopped every other campaign's job; with a larger pool, enough slow sends would do
  the same. The connection is now given back before the provider is called (CRM-T414).
- Running a campaign on a deployment with a job queue wrote no audit row for the request: the request was counted as
  a change without an audit row (which the example `CrmWriteWithoutAudit` alert pages on), and refused under
  `CONTACT_RELATIONSHIP_MANAGEMENT_WRITE_AUDIT=strict`. It now audits `campaign_run_requested` with the queued job
  (CRM-T412).
- Undoing a contact import at the moment someone wrote a note, deal or tag on one of its contacts could remove that
  contact and leave the write attached to it. The undo now waits for the write and keeps the contact (CRM-T410). An account import's undo does the same
  for a contact, deal, partnership, membership, activity, tag, field, file or link naming one of its accounts, and a
  write naming an account the undo has removed is refused (`404`). Lead conversion refuses an account that does not
  exist.
- Undoing a lead import while someone wrote a note on one of its leads could remove the lead and keep the note. The
  undo now waits for the note and keeps the lead; a note written after the undo is refused (`404`) (CRM-T411).
- A deal, ticket or nurture enrolment opened on a contact while the contact was being erased was not seen by the
  erasure's refusal, so the erasure went ahead with it open. Each now waits for the erasure and is refused (`404`);
  workflow runs lock their contact for the run. A deal naming a contact that does not exist is now refused (`404`).
- An activity, tags, custom field values, a file, an external link, a working-group membership, a lead or a web-form
  submission written to a contact while the contact was being erased could be
  kept after the erasure. Each now waits for the erasure and is refused (`404`); a web form sent meanwhile goes
  to a new contact (CRM-T409).
- A record tagged while the tag was being deleted kept a tagging of the deleted tag. The two now take turns, and the
  record gets the tag made again.
- A campaign, nurture sequence or SLA policy made while the email template or business calendar it names was being
  deleted could be kept naming one that no longer existed; a policy left so counted its deadlines in plain time. The
  check now holds the template or calendar until the new record is saved.
- A custom field value written while the field's choices were being changed could be kept with a choice the field no
  longer had. The write and the change now take turns on the field's definition.
- A workflow with more than one `set_field` step on a contact kept only the last: each step wrote the four settable
  fields from the contact as the run first read it, undoing the steps before it (and any change made since). Each
  step now reads the contact again, locked.
- With sign-in off, logging an activity on a record that does not exist was accepted and kept; it is a `404` in
  every mode, as it already was with sign-in required.
- A preference choice or confirmation link that changes nothing no longer counts as a write without an audit row.
- A cancelled campaign stays cancelled and stops sending at the next message (CRM-T394), and a send no longer stops
  while contacts it has not tried remain (CRM-T396). See the service changelog for what to check after a cancellation
  made during a real send on an earlier release.

### Added

- Specification [`spec/tests/optimizations/index.md`](spec/tests/optimizations/index.md) (`CRM-D22`, `CRM-T184`–`CRM-T191`, `CRM-T259`, `CRM-T260`, `CRM-T306`, `CRM-T418`), documenting non-weakening safety invariants, `smoke`/`changed` tiers, `kache` sanitization, matcher/domain profiles, Vitest `node` opt-ins, 4-mirror `ci-gate.stamp` deduplication, and measured timings, linked from `spec/index.md`, `spec/testing.md`, `spec/local-ci-cd.md`, `llms.txt`, and `llms.json`.
  - **Not done / not verified:** this documentation change re-verified `lint` (`typos`, `zizmor`, `rumdl`, `check-assurance-pack.py`), `pins`, `site` content sync, and `docs site` smoke; Rust, UI, mobile, `test-db`, `e2e`, `coverage`, `api-types`, and `supply-chain` stages were not re-run.
- Local incremental CI stages and 4-mirror pre-push deduplication (`CRM-T418`): `scripts/ci-changes.sh` classifies paths (including cross-project test reads) into `service matcher ui site swift kotlin docs scripts`; `scripts/ci-check.sh smoke` (cheap-first, `CRM_CI_ONLY`, kache sanitization, single-pass service clippy + `--lib` nextest) and `scripts/ci-check.sh changed` run only affected slices; `scripts/pre-push-gate.sh` defaults to `smoke`, checks out outside `.git/` so Vitest Svelte tests load cleanly, and caches verified slices per `(mode, commit)` in `<git common dir>/ci-gate.stamp`.
  - **Not verified in this change:** `swift` and `kotlin` mobile smoke runs (no Lily checkout in the worktree), `test-db`, `e2e`, `coverage`, `api-types`, and `supply-chain`.
- `task orphan_files` lists attachment files that nothing names: left by an upload stopped before its row was
  saved, or by a release before removals were queued. `task orphan_files apply:yes` removes them, which cannot be
  undone. It refuses when no stored file is named by any attachment, as a directory paired with another database
  would look (CRM-T325).
- The check that a successful write leaves an audit row (CRM-T343) covers public paths too (unsubscribe,
  web forms, inbound mail, provider events, knowledge-base feedback); outside `/api` it names the matched route, so
  a token in the path is not logged.
- A tutorial for first calls to the API with `curl`: a contact, consent, a simulated campaign and the audit trail
  ([docs/tutorial-first-api-calls.md](docs/tutorial-first-api-calls.md), CRM-T408). It is on the site at
  `/api-tutorial/`.
- The `mobile-kotlin` and `mobile-swift` stages write a CycloneDX bill of materials for each app to `sbom/`
  (CRM-T404). They are not attached to a release, and nothing audits them for known vulnerabilities.

### Security

- `lettre` 0.11.26 for RUSTSEC-2026-0665 to RUSTSEC-2026-0669 (SMTP command and header injection through line
  breaks, a quadratic line-ending conversion, among others) (CRM-T400).
- Woodpecker no longer pipes an installer script from the network into a shell: Node comes as an exact version checked
  against its published SHA-256, the Rust image is 1.100 by digest, and `scripts/check-ci-entry-point.py` no longer
  allows the old command (CRM-T401). The pipeline was not run on Codeberg after the change.

### Changed

- Matcher test/release profile (`opt-level = 2` on dependencies, `opt-level = 1` + `overflow-checks = true` on `[profile.test]`, `overflow-checks = true` on `[profile.release]`) and `// @vitest-environment node` opt-in on 32 pure non-DOM UI unit test suites (reducing Vitest CPU time from 36.45s to 22.67s at 99.8% line coverage, `CRM-T418`).
- Both front ends take the latest Lily Design System releases, whose theme picker adds "NHS Wales DHCW Light" and
  "NHS Wales DHCW Dark". Editing a contact or account sends only the fields that changed, so it no longer puts back
  what someone else changed meanwhile (CRM-T415). Lily's npm packages are exempt from the release cooldown (CRM-D30).
- A campaign says what happens to a message whose outcome is unknown, because its run was lost after handing the
  message to the provider: `unknown_outcome` is `resend` (for a message that must reach the person) or
  `do_not_resend` (a newsletter, say). A new campaign is `do_not_resend` unless it asks; campaigns that exist keep
  `resend`, as before. It is chosen on the web UI's campaign form, with the consent purpose, and changed with
  `PUT /api/campaigns/{pid}/unknown-outcome` or on the campaign's page until the campaign completes or is cancelled,
  audited (CRM-T380, CRM-T413).
- The `supply-chain` stage also audits the site's production dependencies and writes bills of materials for the
  matcher and the site (`sbom/matcher.cdx.json`, `sbom/site.cdx.json`); the mobile apps still have none (CRM-T404).
- Markdown relative links are checked again (rumdl `MD057`), except in the three spec pages that link to sibling
  projects outside the repository (CRM-T405).
- PostgreSQL 19 replaces 18 everywhere it is pinned: `compose.yaml`, `compose.test.yaml`, the GitHub Actions and
  Woodpecker database services, and the chaos, image-smoke and migrate-with-data scripts, each by digest. The demo keeps
  its database in `tmpfs`, so nothing needs migrating; a deployment on 18 upgrades its server with `pg_upgrade` or a
  dump and restore before it uses these files. The database tests ran on 19.0.
- Rust 1.100.1 (`rust-toolchain.toml`); the crates still declare 1.98.
- `jsonschema` 0.65 in the service; the matcher's lock drops the yanked `serde` 1.0.229 for 1.0.228. Front end and
  site: Lily `themes` 0.10, `svelte-picker-bar` 0.11, `svelte-theme-picker` 0.6, `svelte-locale-translations` 0.7,
  `@vitest/coverage-v8` 5.1.2, `marked` 18.4. The site stays on TypeScript 6: `svelte-check` fails to load 7.
- Actions: `cosign-installer` 4.1.4, `codeql-action` 4.39.5, `install-action` 2.90.12, `setup-node` 7.2.0, by commit SHA.
- `serde_json` 1.0.157 in the service, for RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659.
- Added `/faq/` to the GitHub Pages documentation site, Schema.org JSON-LD entity/FAQ/page markup (`SoftwareApplication`,
  `SoftwareSourceCode`, `WebSite`, `FAQPage`, `WebPage`), and per-locale `/<locale>/search-index.json` +
  `/<locale>/search/` (reducing root `/search-index.json` from 3.0 MB to 90 KB; `CRM-T420`). The 21 non-English
  `nav.faq` labels are unreviewed machine drafts.
- Bumped `AI_STATEMENT.md` to 1.1.0 (`CRM-T407`), harmonized `AGENTS.md`, `CONTRIBUTING.md`, `README.md`,
  `skills/*/SKILL.md`, `scripts/build-llms.py`, `llms.txt`, and `llms.json` (`CRM-T421`).
- Updated dependencies, GitHub Actions pins (`taiki-e/install-action` v2.91.0, `github/codeql-action/*` v4.39.6),
  container digests (`distroless/nodejs26-debian13`, `stalwartlabs/stalwart:v1.2`), `lily-design-system.lock`,
  `axa` 0.27.0, `authentication-verifier` 0.10.0, `axa-test` 0.18.0, `jsonschema` 0.66.1, `jiff` 1.1.1,
  `rustls` 0.23.49, `redis` 1.8.5, `aws-lc-rs` 1.20.0, `serde` 1.0.230, and `contact-relationship-management-matcher`
  0.2.3 (`CRM-T419`). `ring` is no longer pulled in by `rustls`, `sqlx-core`, `reqwest`, `lettre`, or `redis`.

## [0.4.0] — 2026-11-30

### Changed

- Dependencies updated across the service, the matcher, the front end and the site; `curve25519-dalek` 5.1.0 in the
  tests, and RUSTSEC-2026-0620 on the runtime copy (4.1.3, through `rusty_paseto`) is a reviewed ignore: its AVX-512
  backend is nightly-only in 4.x (CRM-T353).
- Vietnamese has no singular plural form; the 17 `.one` strings were removed (CRM-T346). Translations stay machine-written.

### Added — tests and checks (CRM-T347 to CRM-T352, CRM-T354)

- Service tests wait on state, not fixed pauses; a census fails a test that sleeps without a paused clock.
- The enforcement test walks every OpenAPI route without a token, compares malformed and unknown identifiers, and proves
  every `GET` writes nothing but an audit read. The PASETO path refuses a token for another audience, issuer or key id.
- CI guards that the local matcher patch is used (CRM-T344); the pre-push gate checks the site content.

## [0.3.0] — 2026-11-24

### Changed

- Licence: `CC-BY-SA-4.0` replaces `CC-BY-NC-SA-4.0` in the SPDX expression of every package, `LICENSE.md` and `LICENSES/` (2026-11-24, at the owner's request). Releases already published keep the expression they were published with.

### Added — iOS and Android apps (CRM-R111, CRM-T302 to CRM-T304)

- Two native clients, Swift with SwiftUI and Kotlin with Jetpack Compose, drawn with the Lily Design System: contacts,
  a contact's activities, deals and tickets, deals by stage, tickets with SLA breaches, and logging an activity. They
  call the API with an OIDC token from PKCE sign-in and store nothing but their settings (CRM-D28,
  [spec/mobile-apps](spec/mobile-apps/index.md)). `scripts/fetch-lily.sh` fetches Lily at a pinned commit;
  `ci-check.sh mobile-swift` and `mobile-kotlin` test and build them.

### Fixed — localized numeric input (CRM-T268)

- Deal and quota forms reject misplaced digit separators. The FX form preserves all nine
  supported decimal places when a reader enters a rate in the page's number format.

## [0.2.0] — 2026-11-18

Service, domain crate and UI 0.2.0: images on GitHub Container Registry, the service and the domain
crate on crates.io. The matcher stays at 0.2.1, unchanged in behaviour and API.

### Changed — one integration-test binary (CRM-T263, 2026-11-17)

- The service's integration tests are one binary, `tests/main.rs`, in place of seven, each of which
  linked the whole service. After a change to the service they build in about 9 seconds here, from
  about 15.

### Added — more benchmarks, and page load in a browser (CRM-T262, 2026-11-17)

- Criterion benchmarks of business calendars, templates, webhooks and the time types, and
  `pnpm perf:pages`, which times eleven UI pages cold and warm, plain and throttled to a phone.
  Results in `BENCHMARKS.md`.

### Changed — benchmarks in one stage, coverage by tarpaulin (CRM-T266, 2026-11-17)

- `scripts/ci-check.sh bench` runs the criterion benchmarks of the matcher and the domain rules, and
  can keep a run as a named baseline and compare a later one with it. `BENCHMARKS.md` has every case
  rerun.
- The coverage report uses `cargo-tarpaulin`. It leaves test code out, so it reads 30% where the old
  tool read 45%: the same tests reach the same code, and the old figure counted the tests' own lines.

### Changed — jiff 1.0.0 (CRM-T265, 2026-11-17)

- The service and its domain rules use jiff 1.0.0, the version axa's job queue already uses, so one
  version is compiled instead of two. No change in behaviour.

### Changed — axa 0.20.0 (CRM-T264, 2026-11-17)

- The service uses axa 0.20.0 and `axa-test` 0.11.0. A request body compressed with Zstd is now refused
  with `415`, and a caller that accepts only Zstd is answered uncompressed; gzip, Brotli and deflate are
  unchanged. The build no longer compiles the C zstd library.

### Changed — axa 0.19.0 (CRM-T261, 2026-11-17)

- The service uses axa 0.19.0 and `axa-test` 0.10.0. axa's job queue now uses jiff, so nothing the
  service ships builds `chrono`. No change in behaviour.

### Changed — the domain rules are their own crate (CRM-T260, 2026-11-17)

- `contact-relationship-management-domain`, in the service's workspace, holds the business rules and
  their dates and times, with no routes or storage (CRM-D25). An edit to a rule rebuilds a small
  crate, and its tests build without the service.

### Changed — mutation testing (CRM-T259, 2026-11-17)

- Mutation testing covers the matcher, and on every push and pull request the lines a change
  touches; mutants build in seconds. New tests pin the webhook address guard's ranges, the matcher's
  weights and parsing, and other boundaries that surviving mutants showed no test held.

### Changed — dates and times on jiff (CRM-T258, 2026-11-17)

- The service's dates, times and time zones use `jiff` in place of `chrono` and `chrono-tz`, which
  RustSec now lists as unmaintained. The API's JSON, the OpenAPI document and the dates and times
  the service accepts are unchanged.

### Added — a formal security policy (CRM-T257, 2026-11-17)

- `SECURITY.md` is now a formal policy: scope, how to report, response targets by severity (CVSS
  v4.0), coordinated disclosure with GitHub security advisories, supported versions and a safe
  harbour. The site publishes `/.well-known/security.txt` (RFC 9116).

### Changed — axa 0.17.0 (CRM-T254, 2026-11-17)

- The service uses axa 0.17.0 and `axa-test` 0.8.0. A path with a trailing slash is now a `308`
  to the path without it, not a `404`, and the service has a `health` command for an image with
  no `curl`.

### Added — the privacy notice translated, and linked from the UI (CRM-T252, 2026-11-17)

- The privacy notice in all 11 site locales at `/<locale>/privacy/`: Welsh, Chinese, Hindi and
  Arabic machine-written and unreviewed. The UI's footer links to it in the UI's language where the
  site has one, and in English otherwise.

### Added — privacy notice; the site's theme picker (CRM-T251, 2026-11-16)

- `docs/privacy-notice.md`, also at `/privacy/` on the site, lists what the site and the UI keep in the
  browser and why. Nothing is now kept until a choice is made: the UI kept the language and text
  size, and the site the text size and time zone, on a first visit.
- The site's theme picker offers "Follow this device" first and keeps the choice in a cookie and in
  `localStorage` (Lily picker bar 0.7.0, theme picker 0.4.0).

### Changed — no theme-picker override (CRM-T250, 2026-11-16)

- The UI takes Lily picker bar 0.7.0, which asks for theme picker 0.4, so the pnpm override goes.

### Changed — Follow this device, kept in a cookie (CRM-T249, 2026-11-16)

- The UI's theme picker offers "Follow this device" first and keeps the choice in a cookie, which
  the server reads to send the page in that theme. Lily theme picker 0.4.0, picker bar 0.6.0 and
  headless 0.9.0, the last two in the site too.

### Changed — axa 0.15.0 (CRM-T247, 2026-11-16)

- The service uses axa 0.15.0 and `axa-test` 0.6.0. No change in behaviour.

### Added — load tests and benchmarks (CRM-T242, 2026-11-15)

- Criterion benchmarks of the service's rules; k6 calls for most of the API, a weighted mixed
  workload, and seed, endpoint and breakpoint scripts; a UI bundle-size report. Results in
  `BENCHMARKS.md`. Segment previews fail the endpoint test (CRM-T243, open).

### Changed — Playwright 1.65.0 (CRM-T239, 2026-11-15)

- The UI and the site use `@playwright/test` 1.65.0.

### Removed — the service's old k6 scripts (CRM-T238, 2026-11-15)

- `contact-relationship-management-service-with-rust/tests/load/distributed.js` and
  `long_running.js`, which nothing ran and which `tests/load/` and `tests/long-running/` replace.

### Added — one range per shared front-end dependency (CRM-T234, 2026-11-14)

- A root `package.json` holds `syncpack`; the `front-end` CI stage runs `syncpack lint` over the
  UI and site manifests. The site's `typescript` and `vite` pins became `^` ranges, as in the UI.

### Changed — the schema on sqlx's migrator (CRM-T229, 2026-11-10)

- One baseline stands for the 59 earlier migrations. A database they built takes it as applied
  on its next `db migrate` and runs nothing; one with only part of them is refused.
- `db down` is refused: the baseline has no down step. Undo a migration by restoring a backup.

### Changed — the last helpers, the audit trail and the seed on sqlx (CRM-T216, 2026-11-10)

- Every handler and helper now runs on `sqlx`; only the migrations and the entity types are left
  on `SeaORM`. Nothing a caller sees changes.

### Changed — the workflow engine and consent per purpose on sqlx (CRM-T215, 2026-11-10)

- Workflows, consent per purpose, consent profiles and the organization's calendar run on
  `sqlx`. Nothing a caller sees changes.

### Changed — leads, deals, the forecast and workflow rules on sqlx (CRM-T214, 2026-11-10)

- Leads, pipelines, deals, the forecast and the workflow rules' endpoints run on `sqlx`. Nothing
  a caller sees changes.

### Changed — merge, unmerge and subject rights on sqlx (CRM-T213, 2026-11-10)

- Merge, unmerge, subject access, erasure and retention run on `sqlx`. Erasure binds the contact
  it erases instead of writing it into its SQL.

### Changed — contacts, accounts, activities and engagement on sqlx (CRM-T212, 2026-11-10)

- Contacts, accounts, activities, stakeholders, partnerships, memberships and working groups read
  and write through `sqlx`. An engagement change and its audit row now commit together.

### Changed — consent, segments, campaigns and nurture on sqlx (CRM-T211, 2026-11-10)

- The marketing handlers, deliveries and link tokens run on `sqlx`. A segment's preview sample is
  the first five matching contacts by creation order.

### Changed — imports and family bridges on sqlx (CRM-T210, 2026-11-10)

- Lead, contact and account imports and the PPM and WPM bridges run on `sqlx`. Nothing a caller
  sees changes.

### Changed — web forms and public consent pages on sqlx (CRM-T209, 2026-11-10)

- Web forms, the unsubscribe, confirmation and preference pages and the mail webhooks run on
  `sqlx`. Nothing a visitor or a mail provider sees changes.

### Changed — support, the board and external links on sqlx (CRM-T208, 2026-11-10)

- Tickets, SLA policies, articles, board edits and external links read and write through `sqlx`.
  A ticket's or an article's change is now decided on the row as locked in its transaction.

### Changed — axa 0.11.0: new probes and `DB_URL` (CRM-T228, 2026-11-10)

- **Breaking for deployments.** The database setting is `DB_URL`, not `DATABASE_URL`, and the
  health probes are `/_health/live`, `/_health/ready` and `/_health/startup`; `/_ping`,
  `/_health` and `/_readiness` are gone (`401` with sign-in on, `404` without). Change both before deploying.
- API responses are no longer compressed (they are all `no-store`, which axa now never
  compresses). A database that cannot serve answers `503`, not `500`. Responses carry cross-origin and
  permissions policies.

### Changed — insights, dashboards, attribution and the knowledge base on sqlx (CRM-T207, 2026-11-10)

- These read through `sqlx`. Attribution now names a deleted campaign `(deleted campaign)`, as its
  schema always said, where it kept the old name.

### Changed — one advisory ignored, with its reason (CRM-T227, 2026-11-10)

- `cargo audit` ignores RUSTSEC-2026-0459, C SQLite in a crate that is locked but never built,
  until sqlx lets the fixed version be locked.

### Changed — axa 0.10.0 (CRM-T226, 2026-11-09)

- The service moves to axa 0.10.0; its request-test helpers are the new `axa-test` crate. Nothing
  a client sees changes.

### Changed — quotas, custom fields, webhooks and more on sqlx (CRM-T206, 2026-11-09)

- Quotas and commission plans, custom fields, attachments, break-glass, webhooks, notifications
  and key rotation read and write through `sqlx`. A custom-field write that fails part way now
  keeps nothing, and its audit row goes with it.

### Changed — dependencies and minimum Rust (CRM-T225, 2026-11-09)

- Front-end and CI tool updates, the Lily Design System's latest releases, and the Rust crates
  declare 1.97 as their minimum (the toolchain stays at 1.99.1).

### Changed — more of the service on sqlx (CRM-T205, 2026-11-09)

- Saved views, reports, email templates, business calendars, teams, territories, exchange rates,
  tags and search read and write through `sqlx`. Nothing a client sees changes.

### Added — lockout by client address (CRM-T224, 2026-11-09)

- `LOCKOUT_CLIENT_ADDRESS_AFTER_COUNT` turns on axa's lockout: after that many failed sign-ins
  from one address, the address is refused for the window. Off unless set.

### Fixed — one clock for records (CRM-T221, 2026-11-08)

- Reminders, deadlines and record times no longer move when the application host's clock and the
  database's disagree: the service follows the database's.

### Changed — signed list cursors (CRM-T223, 2026-11-07)

- A list's next-page link can no longer be made up or reused for another list or filter. A link
  handed out before this change answers `422`, so start the list again. Production needs
  `CONTACT_RELATIONSHIP_MANAGEMENT_CURSOR_SECRET`.

### Changed — axa 0.7.0 (CRM-T222, 2026-11-07)

- A write that breaks a field's rule answers `422` instead of `500`, and a repeat read holding a
  list of tags gets `304`.

### Changed — axa's extractors, rate limiter and paging helpers (CRM-T219, 2026-11-07)

- A refused URL value, query parameter or request body no longer quotes what the caller sent;
  a body's refusal still names the member. Rate limits answer with axa's `429`. Lists keep their
  cursor and `Link` paging.

### Changed — axa 0.6.1 (CRM-T218, 2026-11-07)

- Every error now also carries `code`, the member axa uses, next to `error` and `description`,
  which stay. A write that breaks a unique or foreign key answers `409` where it answered `500`,
  and a timeout's `408` and a panic's `500` are problem documents with the security and CORS
  headers. `task seed` refuses to run outside development and test.

### Changed — the shared parts of the sqlx move (CRM-T204, 2026-11-07)

- Audit rows, outbox events and the two sealed columns now work through both database libraries,
  and the organization settings routes run on `sqlx` (CRM-D24). A client sees no change.

### Fixed — the middleware order and a forgeable rate-limit key (CRM-T217, 2026-11-07)

- The service's layers now sit inside axa's stack. Refusals carry the request id, the security
  headers and CORS, a preflight is no longer counted or refused, and a compressed error is a
  readable problem document.
- The rate limit, the lockout and the web-form and knowledge-base limits no longer believe what a
  caller writes. **Operators behind a proxy must set `TRUSTED_PROXIES`**;
  `CONTACT_RELATIONSHIP_MANAGEMENT_TRUST_FORWARDED_FOR` is no longer read.

### Changed — sqlx begins (CRM-T203, 2026-11-06)

- The first queries move from SeaORM to `sqlx::query!`, checked against a committed `.sqlx/`
  (CRM-D24). A client sees no change. `test-db` now needs `sqlx-cli` 0.9.0.

### Changed — axa 0.5 (CRM-T201, 2026-11-06)

- `db down`, `db reset` and `db truncate` are refused in production, and elsewhere need
  `AXA_DESTROY_DATA=true`. `db down` used to be allowed in production.
- A client that connects and sends nothing is dropped after `HEADER_READ_TIMEOUT_SECONDS`.
  The server speaks HTTP/1 only and holds at most `MAX_CONNECTIONS`, 10,000 by default.

### Changed — axa 0.4 (CRM-T200, 2026-11-06)

- Production refuses a `DATABASE_URL` that could go in the clear: set `sslmode`, or
  `DB_ALLOW_INSECURE=true` on a network that encrypts its own traffic.
- `--help` and `--version` describe this service, and the database timeouts are 5 seconds
  and 10 minutes, up from 500 ms each.

### Changed — Loco replaced with axa (CRM-T199, 2026-11-06)

- The service runs on Axum and axa 0.3, and keeps SeaORM for now. Settings come from the
  environment, not `config/*.yaml`. `LOCO_ENV` is `APP_ENV`, and `start --all` runs the
  server and the worker together. Drain `pg_loco_queue` before deploying.

### Fixed — webhook subscriptions and the application clock (CRM-T198, 2026-11-05)

- A webhook subscription is stamped by the application, as events are. With the database clock ahead, an event sent just
  after subscribing could be skipped.

### Added — a record of a passing local run (CRM-T189, 2026-11-05)

- A passing `scripts/ci-check.sh all` on a clean tree writes a note on `refs/notes/ci`, and posts a `local-ci` commit
  status when a status-only token is available. No token is configured yet, so no status is posted.

### Fixed — nightly mutants lost to `kache` (CRM-T197, 2026-11-05)

- `scripts/nightly.sh` runs mutants without `kache`, whose daemon failed C builds under load, leaving mutants reported
  as unviable that were never tested.

### Added — tests for the mutants that survived (CRM-T196, 2026-11-05)

- Tests for the period markers in reports, the day split in sums, the recency line in lead scoring, and service-level
  breaches exactly at the deadline. Two equivalent mutants are excluded by name with the reason.

### Changed — hosted mutation testing in seven shards (CRM-T195, 2026-11-05)

- `mutants.yml` runs seven parallel jobs in place of one that was cancelled at six hours. It has not run yet.

### Added — Arabic and Hindi home pages on the site (CRM-T194, 2026-11-05)

- `/ar-001/`, `/hi-in/` and `/hi-001/`, unreviewed machine translations. Every home page's "Translations:" sentence now
  names Arabic and Hindi.

### Added — nightly and weekly local jobs (CRM-T191, 2026-11-05)

- `scripts/nightly.sh` runs gitleaks, `supply-chain` and one seventh of the mutants nightly, and the image smokes
  weekly, on `origin/main` in a worktree of its own, and writes a last-run page. `scripts/install-nightly.sh` schedules
  them with launchd. A job starts only on wall power with a low load average (`scripts/machine-idle.sh`), and a skip
  is recorded. The nightly job ran once for real, before the gate; the weekly smokes have not run.
- The mutants stage takes `CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_JOBS`, default 2.

### Added — a helper for the test services (CRM-T186, 2026-11-05)

`scripts/ci-services.sh run <stage>...` runs stages against the pinned PostgreSQL and Redis containers on ports the
system chooses, under Podman or docker, and always stops them.

### Added — a pre-push gate (CRM-T187, 2026-11-05)

`scripts/install-pre-push.sh` installs a hook that runs the new `pre-push` stage on the commit being pushed, not the
working tree, in about 20 seconds when warm. `CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH="why"` skips it and records the reason. Nothing installs
it for you.

### Changed — every CI check goes through one script (CRM-T185, 2026-11-05)

`scripts/ci-check.sh` gains `pins`, `secrets` and `all`. `all` runs every stage but `mutants`, and goes on after a
failure. gitleaks and the pin check moved out of `ci.yml`, and `scripts/check-ci-entry-point.py` now fails the build if
a CI step checks anything outside the script. CRM-T184's timings and run history are in `spec/local-ci-cd.md`.

### Changed — the GitHub Pages site is the project's front door (CRM-T193, 2026-11-04)

A landing page in English, Welsh and Mandarin (the last two unreviewed machine drafts), a tutorial, a comparison
index and eight `/compare/<product>/` pages that say first where the other product is stronger and link their sources.
The full Lily picker bar with all 57 themes, in-browser search, endonym locale labels, and sitemaps. The README moved to
`/overview/`.

The site's own copy was then rewritten in a neutral business-analyst voice, in all three languages.

### Added — the GitHub Pages site is published (CRM-T178, 2026-11-04)

The site is live at <https://contact-relationship-management.github.io/>, exported to `contact-relationship-management/contact-relationship-management.github.io`. The
deploy workflow passed its first run and all 137 pages answered 200 on the live host, the native-script paths among
them. Not verified: axe and the Playwright suite against the live site (they run on `vite preview`).

### Security — supply-chain gates matched across the family (2026-10-31)

- A whole-history secret scan (`gitleaks`, pinned by SHA-256) runs in CI (`secrets` job); the reviewed findings (test
  keys, a signature test vector, scaffold defaults) are listed with reasons in `.gitleaksignore`.
- `scripts/check-actions-pinned.py --actions-only` runs in CI (`pins` job); `zizmor` already did.
- Every container image reference (compose files, Dockerfiles, CI service containers, scripts, `.woodpecker.yml`) now carries an
  `@sha256` digest (16 references; the same digests as WPM where the tag matches). `scripts/check-actions-pinned.py` checks images
  too, and skips `*:local` images the compose file builds itself. Dependabot's docker entries keep the digests current.
- A root `compose.yaml` runs a demo from a fresh clone (PostgreSQL, Redis, the API; sign-in off and stated so, email
  simulated, loopback port, images pinned by digest), as PPM and WPM already had. Built and smoke-tested with Docker:
  `/_ping` 200, a contact created, the audit chain verified, the WPM bridge route `404` while unconfigured.
- A root `AGENTS.md` (with `CLAUDE.md` including it) for agents and new contributors, as PPM and WPM have: the three projects, the
  gates, and the rule that this repository must work without its siblings. `.rumdl.toml` excludes the one-line `CLAUDE.md`.
- README: "Works on its own".

### Added — the tables for consent profiles, purposes and consent per channel (CRM-T166 step c, 2026-10-31)

Migration `000059` adds the jurisdiction codes, the append-only profile rows and acknowledgements, a purposes table seeded with today's four, a channel on consent (every existing consent and event becomes `email`'s), a consent jurisdiction code on contacts, campaigns and sequences, the organization's sender name, postal address and contact link, and the basis on each delivery. **Not done or verified:** nothing uses them yet, so every answer is still today's; the migration's rollback was not run. Details: the [service changelog](contact-relationship-management-service-with-rust/CHANGELOG.md).

### Added — the pure core of consent rules as jurisdiction profiles (CRM-T166 step b, 2026-10-31)

The service gains `rules::consent_regime`: the profile registry and resolver in the workforce planning app's WPM-D144 shape, and the decision whether a message may be sent on a channel and on which basis (granted, soft opt-in, implied, opt-out), with the two synthetic example profiles and a test that no profile gives exactly today's answers. **Not done or verified:** nothing uses it yet; no table, send path, API or screen changed. Details: the [service changelog](contact-relationship-management-service-with-rust/CHANGELOG.md).

### Changed — CRM-D21 and the scope of CRM-G2 decided by the product owner (CRM-T166, 2026-10-31)

CRM-D21 (consent rules as jurisdiction profiles) is confirmed with all twelve recommended answers; its questions are now recorded as decisions in [design](spec/design.md), with the alternatives kept. CRM-R6's story is reworded to decision 12: every marketing touch had a recorded basis under the profile in force, and with no profile the only basis is opt-in consent. The production gate CRM-G2 now covers the data-protection and e-marketing law of every jurisdiction the deployment sends to, as the deployer lists them, with the GDPR and PECR as the first worked case, and is passed per deployment by each deployer for its own recipients ([tasks](spec/tasks.md), [regulatory](spec/regulatory.md), the operations runbook's checklist). **Not done or verified:** spec only; no code, migration or test changed in this step; CRM-G2 stays open (nothing was reviewed); no law was read; not legal advice.

### Added — a design for consent rules as jurisdiction profiles, waiting on the product owner (CRM-T166, CRM-D21, 2026-10-31)

CRM-D21 in [design](spec/design.md), *proposed, needs product-owner confirmation*: consent regimes per channel (opt-in as today, soft opt-in for existing customers, implied consent with an expiry, opt-out) held as jurisdiction profiles in the workforce planning app's WPM-D144 shape, resolved from the contact's jurisdiction code, else the send's, else none (today's opt-in); purposes an administrator edits; consent per channel; a sender name, postal address and contact link the deployer sets, carried in each commercial message; the migration, under which no profile means exactly today's answers and nothing blocked today becomes sendable without a profile an administrator loaded; two synthetic test profiles of different shapes; twelve questions for the product owner, each with a recommendation. CRM-T166 is marked in progress, waiting on CRM-D21. **Not done:** no code, migration, test or screen; the regime shapes come from the register by region, where every region is *not yet read*; not legal advice.

### Added — the regulatory register by region; retention defaults and the access export say whose they are (CRM-T165, 2026-10-31)

[regulatory.md](spec/regulatory.md) ends with a register by region (international standards, the EU, the UK, the US, Canada, Latin America and the Caribbean, Africa, the Middle East and the Gulf, South Asia, East Asia, South-East Asia, Oceania), naming data-protection, e-marketing and medical-device examples for each; the [control mapping](spec/compliance/control-mapping.md) gains a row per region; the DPIA, its template and the record of processing are written for the applicable data-protection law, with the GDPR as the worked example and what another law's deployer does instead; the `docs/<country-or-body>/` convention is stated beside the generic mapping. `GET /api/retention` now answers `horizon_basis`, which says for each retention setting that its default is a starting point and no jurisdiction's period, and the access export's OpenAPI summary names the right of access under the law that applies to the deployer instead of "GDPR subject-access export". The production gate CRM-G2's scope (every jurisdiction sent to, or the GDPR and PECR only) is written as an open question for the product owner in [tasks](spec/tasks.md). **Not done or verified:** no law of any region was read and no source was consulted: every entry is marked *not yet read*, was written from general knowledge and may be wrong or out of date, and none of it is legal advice; the earlier "read so far" wording for the UK GDPR, the EU GDPR and PECR overstated this and is replaced. Each region names a few examples, not every country; no other country's assurance folder exists; the sweep's answer carries no `horizon_basis`; CRM-G2 is not decided.

### Changed — the worldwide requirement confirmed by the product owner (CRM-R95, 2026-10-31)

CRM-R95 (equitable capability worldwide) is confirmed, as CRM-D19 that implements it already was, in [requirements](spec/requirements.md), [worldwide](spec/worldwide.md), the [spec index](spec/index.md) and [tasks](spec/tasks.md). Its "not built" line now names only the two tasks still open (CRM-T165, CRM-T166). **Not done:** no code changed; past changelog entries that say "proposed" are left as history.

### Added — a deal with no stage move or activity for N days is flagged stalled (CRM-T183, 2026-10-31)

CRM-R4 asked for it and CRM-T6 was marked done without it. An open deal is now stalled when the organization's number of days (default 14, set by an administrator beside the calendar) has passed since its last stage move or the last activity logged on it; a closed deal never is. The service derives it on every read of the deal list (CRM-D20; migration `000058` records each deal's last stage move); the Kanban board flags the card and the deal page says since when. **Not done or verified:** the new texts are unreviewed machine drafts except English; activities on the deal's contact or account do not count; no dashboard count, notification or workflow trigger; no number per pipeline; the stale-deals insight is unchanged; not run against a live service with the UI. Details: the [service](contact-relationship-management-service-with-rust/CHANGELOG.md) and [UI](contact-relationship-management-ui-with-svelte/CHANGELOG.md) changelogs.

### Changed — the service uses the published matcher 0.2.0 (CRM-T87, 2026-10-31)

The maintainer published `contact-relationship-management-matcher` 0.2.0 to crates.io; the service now depends on it (was 0.1.2), so the duplicate check has the word lists by language (CRM-T169) and the phone rules for every script and trunk plan (CRM-T170). No service code changed. **Not done or verified:** no service release carries it; the duplicate check was not run against a live service with the UI; the word lists and trunk table are still unreviewed drafts. Details: the [service](contact-relationship-management-service-with-rust/CHANGELOG.md) and matcher changelogs.

### Changed — two decisions confirmed by the product owner (CRM-D19, CRM-D16, 2026-10-31)

CRM-D19 (jurisdiction is data, never code; a standard is a profile) is confirmed as written, in [design](spec/design.md) and [worldwide](spec/worldwide.md). CRM-D16 (the employment check asks under one deployer-held HR token, `CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_TOKEN`, rather than the caller's own as WPM-D135 asks) is confirmed as the accepted design; the design, the integrations table, CRM-R94, CRM-T160's notes and the bridges tutorial no longer read it as open. **Not done or verified:** no behaviour changed; the requirement CRM-R95 is still proposed (only the decision was confirmed); WPM's own spec still mentions the gap and was not edited here; the GitHub Pages site's copy of the two documents it shows (`docs.json`) was regenerated, not published; earlier changelog entries that say "proposed" were left as the history they are.

### Changed — the web form's refusals in the language of the request (CRM-T182, 2026-10-31)

The web form answered its accepted submissions in the request's language (CRM-T180) but refused in English. Its refusals (unusable name or address, another website, too many submissions, the person service unreachable) are now in the same language, with `Content-Language`; each refusal's machine-readable `error` code is unchanged. **Not done or verified:** every non-English text is an unreviewed machine draft; a body that is not the form's JSON shape is still refused in English before the form reads it; an unknown form's `404` has no text; request tests only, no browser. Details: the [service](contact-relationship-management-service-with-rust/CHANGELOG.md) and [UI](contact-relationship-management-ui-with-svelte/CHANGELOG.md) changelogs.

### Fixed — a deal closes on the organization's day, not UTC's (CRM-T181, 2026-10-31)

A deal's close moment is stored with its time; the day it closed on was taken as its UTC date. It is now the day in the organization's time zone wherever a close day is used: converting each deal at the rate of the day it closed (an account's CLV, reports, attribution and a campaign's ROI), attribution's `from`/`to`, and the deals counted in a quota's or a territory's period. **Not done or verified:** quota and team attainment have no zone test of their own (they share the tested SQL); windows measured in elapsed time over the close moment were left as they are; the UI's tour stand-in still uses UTC dates; not run against a live service with the UI. Details: the [service changelog](contact-relationship-management-service-with-rust/CHANGELOG.md).

### Changed — the web form's confirmation mail in the language of the request that asked for it (CRM-T180, 2026-10-31)

The confirmation mail a web form sends, and the form's answer, were English. They now follow the language of the page the form is on (an optional `language` field) or the request's `Accept-Language`, among the public pages' eight languages, and the mailed link opens the confirmation page in the same language. The contact's language is still not stored (CRM-R29): it comes from the request and travels only in the link. **Not done or verified:** every non-English text is an unreviewed machine draft; the form's error answers are English; the service still sends no preference mail, and campaign and nurture unsubscribe links do not name the template's language; no mail was sent through a real provider. Details: the [service](contact-relationship-management-service-with-rust/CHANGELOG.md) and [UI](contact-relationship-management-ui-with-svelte/CHANGELOG.md) changelogs.

### Fixed — the remaining "today"s follow the organization's or the caller's time zone (CRM-T179, 2026-10-31)

CRM-T171 left several "today"s on UTC's date. The follow-ups list (what is overdue), pipeline hygiene (a close date in the past) and the memberships window now use the caller's day (the `CRM-Time-Zone` header, else the organization's zone), and the insight cache no longer shares an answer between two zones. The knowledge base counts views, searches and votes on the organization's day, its deflection window ends there and counts tickets by the day they were opened there; a campaign funnel's rate day, a workflow task's due day, the WPM employment check's `since` day and the seed's rate day are the organization's. The WPM bridge contract carries no date in the employment check's answer, so nothing in the contract changed. **Not done or verified:** knowledge-base counts already stored keep their UTC day; the days deals closed on (close-day conversion, attribution's `from`/`to`) are still UTC dates; the memberships window and the employment check's day have no test of their own zone; not run against a live service with the UI. Details: the [service changelog](contact-relationship-management-service-with-rust/CHANGELOG.md).

### Added — an organization time zone and fiscal year; "today" and report periods follow them (CRM-T171, 2026-10-30)

"Today" in the service and report months were UTC's, and there was no fiscal year. An administrator now sets the organization's IANA time zone and the month its fiscal year starts (`/api/settings/organization`, migration `000057`, starting at UTC and January); a caller's own zone, sent by the UI in `CRM-Time-Zone`, decides its "today" (quota, team and territory attainment, import dates), and the organization's dates the forecast snapshot. Reports group by month, fiscal quarter or fiscal year in the organization's calendar, with `from`/`to` in its days. The reports page shows and sets the calendar. **Not done or verified:** UTC remains the starting value; some "today"s still read UTC (the KB window, attribution's rate date, the WPM bridge, campaign and workflow due days); no week groups and no non-Gregorian calendar; not run against a live service with the UI. Details: the [service](contact-relationship-management-service-with-rust/CHANGELOG.md) and [UI](contact-relationship-management-ui-with-svelte/CHANGELOG.md) changelogs.

### Changed — locales equal: public consent pages translated, UI literals in the catalogue, a review record per locale (CRM-T175, 2026-10-30)

The confirmation, preference and unsubscribe pages a data subject reads were English only; they now follow the reader's browser language (or the language chosen from links on each page) in the UI's eight languages, right to left in Arabic, and their error pages are no longer turned into JSON. The 58 English grid headers and the English text of the executive, partners, engagement, DPO and follow-ups pages are catalogue strings in all 8 locales. `de-de` and `zh-cn` stay regional codes, recorded as a limit with the reason; each locale has a review record in `contact-relationship-management-ui-with-svelte/spec/reviews/`, none reviewed. **Not done or verified:** all translations are unreviewed machine drafts; the consent mails are still English; English literals elsewhere in the UI were not scanned for. Details: the [service](contact-relationship-management-service-with-rust/CHANGELOG.md) and [UI](contact-relationship-management-ui-with-svelte/CHANGELOG.md) changelogs.

### Changed — names and template text in any language (CRM-T169, 2026-10-30)

The `given_name` merge token took the first word of the display name when no given name was stored, so "Wang Fang" got "Dear Wang"; it now takes its fallback. A template names its language (a BCP 47 tag; migration `000056`), and its built-in fallbacks are in that language for the UI's eight (machine drafts but English); a template in another language must give its own for each token it uses, so no English word lands in it; a template with no language keeps English, as before. The matcher's honorifics, name suffixes, nicknames and legal-form words are per-language data in several scripts, with joined forms such as `株式会社` and `女士` stripped; the imports guess columns named in any of the UI's eight languages. The templates page has a language field. **Not done or verified:** every non-English word list and fallback is an unreviewed machine draft; names without spaces are still not split into parts; a campaign cannot choose a template by each recipient's language; the service kept the published matcher 0.1.2 until 0.2.0 was published (resolved 2026-10-31: it depends on 0.2.0). Details: the [service](contact-relationship-management-service-with-rust/CHANGELOG.md) and [UI](contact-relationship-management-ui-with-svelte/CHANGELOG.md) changelogs and the matcher's.

### Fixed — the deal list fits a phone again with three forecast currencies (CRM-T176 follow-up, 2026-10-30)

CRM-T176 gave the tour three forecast currencies; their totals were joined by non-breaking spaces, so `/deals` scrolled sideways at 360px in CI (Linux Chromium). They now wrap. Details: the [UI changelog](contact-relationship-management-ui-with-svelte/CHANGELOG.md).

### Fixed — phone numbers and search in every script (CRM-T170, 2026-10-30)

The matcher read only ASCII digits, so a phone typed in Arabic-Indic or Devanagari digits was no number, and with a default calling code it dropped a leading `0` everywhere, which is wrong where the `0` is part of the number (Italy). It now reads any of 31 Unicode decimal digit sets and full width (the workforce planning service's table, WPM-T382) and drops a trunk prefix only by a table of 90 calling codes' plans (`0`, `8`, `06` or none); an unknown code drops nothing. Search cut Devanagari and Thai words at each vowel sign and treated a Chinese, Japanese or Thai name as one word, so part of it was not found; words now keep their marks, and scripts written without spaces are indexed and queried as character pairs (migration `000055`, `search_ngrams`), so `芳` finds `王芳`. Why n-grams and not a segmenter is in CRM-R33. **Not done or verified:** the trunk table is from public summaries, not each regulator; the service kept the published matcher 0.1.2 until 0.2.0 was published, so the duplicate check did not yet use the new phone rules (resolved 2026-10-31: it depends on 0.2.0); the n-gram index was not measured for size or speed; no transliteration across scripts. Details: the [service](contact-relationship-management-service-with-rust/CHANGELOG.md) and [UI](contact-relationship-management-ui-with-svelte/CHANGELOG.md) changelogs and the matcher's.

### Changed — the seed and the tour carry more than one currency, rate base and name shape (CRM-T176, 2026-10-30)

The service's seed made every deal in GBP with English placeholder names, and the tour's stand-in typed amounts as pounds times a hundred with every rate from GBP, so no exponent or name-order bug could show in a demo. The seed's deals are now in GBP, JPY (no decimals), KWD (three), EUR, INR and BRL, it sets six rates from five bases, and its contacts are named in seven scripts, given name first and family name first, some with the parts stored and some without. The tour adds a yen and a dinar deal, three rates from other bases and five contacts in Han, Devanagari, Vietnamese, Arabic and Japanese; its helpers take minor units, and its forecast totals each currency apart, as the service does. **Not done or verified:** the names were not checked by a speaker of each language; the won deals (attribution, executive) stay GBP; the request tests do not run the seed (it was run once on a throwaway database). Details: the [service](contact-relationship-management-service-with-rust/CHANGELOG.md) and [UI](contact-relationship-management-ui-with-svelte/CHANGELOG.md) changelogs.

### Fixed — the UI mirrors on the Arabic page (CRM-T174, 2026-10-30)

Logical CSS properties replace the physical left sides, and arrows and date ranges follow the page's writing direction, as the workforce planning UI's do; a scan test and an Arabic Playwright check with axe keep it so. **Not done:** the Lily components' own styles were not audited. Details: the [UI changelog](contact-relationship-management-ui-with-svelte/CHANGELOG.md).

### Fixed — the UI's plural forms follow each language's rules (CRM-T173, 2026-10-30)

Strings that fill a count choose their form with `Intl.PluralRules`, as the workforce planning UI's do, and each locale holds exactly its language's CLDR forms (six in Arabic and Welsh, one in Chinese), held there by a parity test. **Not done:** native review of the forms. Details: the [UI changelog](contact-relationship-management-ui-with-svelte/CHANGELOG.md).

### Fixed — the UI's dates, numbers, percentages and week follow the reader's locale (CRM-T172, 2026-10-30)

One formatter (`locale-format.ts`) and one calendar module (`reader-calendar.ts`) in the UI, shared in behaviour with the workforce planning UI's: numbers, percentages and dates in the page's locale, typed numbers with the locale's decimal mark, today in the reader's time zone, and the week's first day and weekend from CLDR for the reader's region. A scan test fails on hand-rolled formatting. **Not done:** the service's "today" and an organization time zone (CRM-T171). Details: the [UI changelog](contact-relationship-management-ui-with-svelte/CHANGELOG.md).

### Changed — the Pages site's deploy actions pinned by commit; TypeScript 7 held back there too (maintenance, 2026-10-30)

The site's `deploy.yml` now pins `actions/configure-pages` v6.0.0, `actions/upload-pages-artifact` v5.0.0 and `actions/deploy-pages` v5.0.1 to their commit SHAs with the tag in a comment, the workforce planning site's pins and the latest releases (published 2026-03-25, 2026-04-10 and 2026-09-01, so past the week's cooldown); before they were the tags v5, v3 and v4. The upload action's v4 drops dotfiles from the artifact; the build has none. The site's README and spec say so. Dependabot's first site PR (#32) was TypeScript 6.0.3 to 7.0.2 only, and `pnpm outdated` lists nothing else: with 7.0.2 in a scratch copy, `svelte-kit sync` (SvelteKit 3.1) fails with "Cannot read properties of undefined (reading 'readFile')" in `load_tsconfig`, so check and build both fail. The PR is left open with that reason and the lockfile is unchanged. **Gates run locally:** the content check, svelte-check, build, the 66 Playwright tests with axe, and `scripts/ci-check.sh lint`. **Not done or verified:** the deploy workflow has still never run; Dependabot does not watch it (the `github-actions` entry covers the root `.github` only); zizmor still flags its workflow-level `pages: write` and `id-token: write` (as in the workforce planning site); no Dependabot ignore rule was added for TypeScript 7.

### Added — a GitHub Pages documentation site, built here and not published (CRM-T177, 2026-10-30)

New subproject [contact-relationship-management.github.io/](contact-relationship-management.github.io/README.md), the family pattern of the workforce planning repository's `spec/monorepo-github-pages/`, adapted from the project portfolio site: SvelteKit 3 with `adapter-static` (137 prerendered pages), Svelte 5 runes, Lily `ThemePicker`, `TextSizePicker` and `LocalePicker`. Pages from this README, INSTALL, the family-bridges tutorial, the spec index, the locale status and the 121 role briefs in 11 locales, matched across scripts by `.locale-peer-id`; the Arabic pages are right to left; the site's own words follow the page's language in the CRM UI's way (machine drafts for Arabic, Welsh, Hindi and Chinese). `make publish-github-pages` runs `bin/publish-github-pages` (`git subtree push --prefix=contact-relationship-management.github.io github-pages main` after checks); `scripts/ci-check.sh site` and the CI job `site` run the content check, svelte-check, the build and 66 Playwright tests with axe. Spec [github-pages-site.md](spec/github-pages-site.md); the README says what the owner must do to publish (CRM-T178). **Not done or verified:** no `github-pages` remote, no exported repository, no push; the deploy workflow has never run; GitHub Pages serving the native-script brief paths; the documents other than the briefs are English; axe runs on 11 of the 121 briefs.

### Fixed — money in each currency's own minor unit; no built-in currency (CRM-T167, CRM-T168, CRM-R50, 2026-10-30)

Exchange-rate conversion assumed every currency had two decimals, so USD 1.00 at 150 became ¥15,000, not ¥150, in every converted report, forecast, attribution, ROI and CLV figure; the UI showed and typed `minor / 100` and `x * 100`, so a yen deal typed as 1500 was stored as 150,000. The service now holds the ISO 4217 minor-unit table (`rules::currency`, the same shape as the project portfolio service's) and `rules::fx::convert` scales by both exponents with one rounding; the UI formats and reads money through `src/lib/money.ts`, the behaviour the project portfolio and workforce planning UIs share, with the exponent from the same ISO 4217 table and a decimal comma accepted. Every currency code the API takes (deals, lead conversions, campaigns, quotas, rates, `convert_to`) must be in the table (`422` otherwise), a campaign without a currency is `422` rather than GBP, and the UI's forms start empty. CRM-R50 rewritten; [worldwide.md](spec/worldwide.md) rows 8 to 11 and 13 to 15 closed. **Found:** `Intl` (CLDR) and ISO 4217 disagree on 16 currencies' decimals; the two sibling UIs take `Intl`'s, so their forint or rupiah amounts disagree with their services; recorded in worldwide.md, the siblings not changed. **Not done or verified:** the rate field still needs a decimal point; percentages are CRM-T172's; the seed and tour are GBP only (CRM-T176); stored codes outside the table are not checked or rewritten and there is no database constraint; metals and funds without a minor unit are refused; not run with the UI against a live service.

### Added — the worldwide equity audit (CRM-T164, CRM-R95, CRM-D19, 2026-10-30)

[spec/worldwide.md](spec/worldwide.md) states the worldwide requirement CRM-R95 and the decision CRM-D19 (jurisdiction is data, a standard is a profile), both **proposed for the product owner**, and audits the spec (19 rows) and the code and UI (45 rows) against them, with file and line: 64 findings, 16 right, 23 partial, 25 gaps, filed as CRM-T165 to CRM-T176. The worst: money assumes two decimals in the UI and in exchange-rate conversion (CRM-T167, to follow the sibling apps' `money.ts`), the regulatory register and compliance mapping are UK and EU only (CRM-T165), consent has one shape and messages carry no postal address (CRM-T166), a built-in GBP default (CRM-T168), and UTC "today" with no fiscal periods (CRM-T171). Wording only: `regulatory.md`, `index.md`, the email-provider brief, the DPIA and its template now name their regimes and say the rest are not yet read; `llms.txt` and `llms.json` list the new file. **Not done or verified:** no behaviour changed; no law of any region was read; nothing was run; the identity registries, the role briefs, the design-system packages and the wording of each translation were not audited.

### Fixed — `compose.test.yaml` names commands that exist (maintenance, 2026-10-30)

The file and `scripts/ci-check.sh` pointed at a `scripts/test-db.sh` that was never added. They now give `podman compose -f compose.test.yaml up -d --wait`, `scripts/ci-check.sh test-db` and `down`, and say that a local PostgreSQL without the `loco` role works with `PG_USER=postgres` (the stage already reads `PG_*` and makes its own `ci_*` database). No script was added: only these comments named it, the README and INSTALL.md already use `podman compose`, and the stage already does what the script would. Checked: `up -d --wait` on ports 5433 and 6380, then `PG_PORT=5433 REDIS_PORT=6380 scripts/ci-check.sh test-db` (208 passed, 3 webhook tests failed; those 8 webhook tests pass against a local PostgreSQL, so likely the podman VM's clock, not investigated further), and `PG_USER=postgres REDIS_PORT=6380 scripts/ci-check.sh test-db` on a local PostgreSQL 18.4 (all 218 passed). **Not done:** the stage leaves its `ci_*` database behind, as before; nothing was run on Linux or with Docker.

### Fixed — the UI's default `CONTACT_RELATIONSHIP_MANAGEMENT_API_URL` reaches the service (maintenance, 2026-10-30)

The default and `.env.example` are now `http://localhost:1241/api`, the base the BFF proxy needs, so a default local setup reaches the service; a trailing slash is dropped and no `/api` is added to a value without it. A unit test pins the default and the upstream URL; INSTALL.md and the UI README say so. **Not verified:** the proxy against a running service.

### Changed — llms.txt and llms.json list every current document (maintenance, 2026-10-30)

Regenerated with `scripts/build-llms.py`, whose table now adds the bridges tutorial, the matcher, the service and UI index and stack-spec pages, the translation register, the DPIA, inventory, record of processing, risk management, GDS review and DTAC pages, NEWS, RFC and MAINTAINERS, and gives the current id ranges (CRM-R1 to R94, CRM-T0 to T163, CRM-D1 to D18). Left out on purpose: the per-locale role briefs (reached through `spec/locale/index.md`), the DTAC folder's README, and the AI-statement template under `spec/special-files-for-public-repos/`. There is no `*-skill` folder and no `*.github.io` folder for this repository, and none was made.

### Changed — the teams import asks the worker service for three fields only (CRM-T163, CRM-R73, CRM-D17)

WPM's worker list takes `fields` since WPM-R216, so `POST /api/bridges/wpm/teams-import` now asks for `fields=pid,department,person_ref` (paging and `status=active` unchanged) and no longer receives workers' names, jobs or pay. A WPM from before WPM-R216 answers `422`; the import then fails with `502` and changes no team, and it never falls back to the whole record. The DPIA, record of processing, integrations table and tutorial say so.

**Not done or not verified:** not run against a running WPM (the stand-in projects `fields` as WPM's source does).

### Added — a tutorial for the family bridges; the docs checked against the code (maintenance, 2026-10-30)

`docs/tutorial-family-bridges.md`: the four bridges, their environment variables, a signed WPM hire and leave sent with `openssl` and `curl`, the ordering of events, and the employment check. INSTALL.md has a "Family bridges" section (the two WPM settings were in the email table), the service README's route list is rebuilt from `app.rs` and the controllers and its quick start creates the database first, and the UI README's views, environment and test tables match `src/routes`, the config and the scripts; stale test counts were removed rather than recounted.

**Not done or not verified:** the tutorial's `curl` calls were not run, and nothing was run against a running WPM or PPM (the `openssl` signature was checked against the RFC 4231 vector the unit tests use). Found and not fixed: the UI's `CONTACT_RELATIONSHIP_MANAGEMENT_API_URL` default (`http://localhost:1241`, also in `.env.example`) lacks the `/api` the proxy needs, so the docs say to set it; `compose.test.yaml` mentions a `scripts/test-db.sh` that does not exist.

### Fixed — the agent guides match the code (maintenance, 2026-10-30)

The service's `AGENTS.md` linked `../../agents/share/rust-loco-stack.md`, which is not in this repository (the family notes are in `main-x-service`); it now says where they are. It names the bridge rule modules, the `worker:` alias and how to run the database tests; the UI's names its test folders and ports and drops the T17 to T20 wording. Sizes: service 4,165 bytes, UI 3,749 bytes. There is no root `AGENTS.md` or `CLAUDE.md`, and none was added. The code comments that cite `agents/share/*.md` were not changed.

### Fixed — the specification matches the code after CRM-T158 to CRM-T162 (maintenance, 2026-10-30)

Checked against the code with grep and reads, not by running anything: reps and agents are `person:<sub>` users, not worker-service records (index, integrations, scope, the inventory and record of processing); the WPM bridges, their audit rows and the `contact_employments`, `employment_last_events` and `wpm_events` tables are in the architecture, audit and domain model; the service spec's layout (54 migrations, the rules modules, the two background workers) and the UI spec's delivery state are current; SvelteKit 3 and 8 locales; CRM-R73's page limit is 51, not 100. Every CRM-R, CRM-D and CRM-T id is defined once (R1 to R94, D1 to D18, T0 to T162).

**Found not built, and now said so:** the stalled-deal flag of CRM-R4 (CRM-T6 was marked done with it) and the config-tunable scoring weights of CRM-R3 (only the defaults are used). Whether to build them or drop the claims is not decided. Not audited: `plan.md` (a dated 2026-10-10 assessment); requirement titles that still call sellers "workers" were left as they are.

### Changed — dependencies updated (maintenance, 2026-10-30)

Rust: `cargo update` in the service (aws-lc-rs 1.19, jsonschema 0.60.2, wasm-bindgen 0.2.130 and other patch releases; the matcher's lockfile was already current) and the service's minimum versions raised to what is locked (tokio 1.54, uuid 1.29, entity-ref 0.2.1, redis 1.8.0). loco-rs stays 1.2.0 (the latest), so sea-orm stays on 2.0. UI: `pnpm update` (svelte 5.57.3, typescript-eslint 8.72.1, @types/node 26.6.6) and two exact-pinned Lily packages moved up (svelte-locale-translations 0.4.0, svelte-picker-bar 0.5.1). Actions: every pin was already the newest release at least a week old (the Dependabot cooldown); the rust-cache and install-action comments now name the exact release (v2.9.3, v2.87.30) instead of `v2`.

**Held back:** TypeScript 7.0 (`svelte-kit sync` in SvelteKit 3.1 fails to load the tsconfig with it, and openapi-typescript 7.13 asks for TypeScript 5); install-action v2.87.31 and later (out less than a week); axum-test 22 (release candidate only); the matcher dependency stayed 0.1.2 (then the latest on crates.io; 0.2.0 was published and taken on 2026-10-31). The Rust toolchain (1.99.1), the pnpm used by CI and the images (11.0.8) and the Woodpecker images were not changed. **Gates run locally:** fmt, clippy, unit tests, the database and Redis request tests on a throwaway database, supply-chain (audit, deny, SBOMs written to the ignored `sbom/`), UI check, vitest, build, lint and Playwright. Not run: the image builds.

### Fixed — a CRM user is a `person:` reference, so imported teams meet their quotas (CRM-T162, CRM-D18, CRM-R59, CRM-R67, CRM-R73)

The family's sign-in subject is a person id: WPM matches it as `person:<sub>` and PPM addresses it so (checked in both apps' code and specs; CRM-D18 lists where). The CRM wrote it as `worker:<sub>`, so after CRM-T161 an imported team's `person:` members met no quota. Every field that names a CRM user (owners, assignees, the actor, notification recipients, quota, split and clawback holders, team members, workflow assignees and pools, `set_by`, a view's or report's owner) is now `person:<id>`, and the signed-in caller is `person:<sub>`. **`worker:<id>` is still accepted on input** and stored and answered as `person:<id>` (the same id), for a deprecation period with no end date yet. **Migration 54** rewrites stored `worker:<uuid>` user references, leaving alone teams last set by the WPM import (their members were WPM worker ids), history and WPM's event subjects; `updated_at` is kept. The `{{rep_name}}` template value now comes from the person service.

**Not done or not verified:** not run against a running WPM or with real sign-ins (the request tests use a stand-in WPM with sign-in off; the migration was run against a populated throwaway database by `scripts/migrate-person-refs.sh`, not a production-sized one). No `Deprecation` header is sent for `worker:` input, and when the alias goes is not decided. A team last set by an import before CRM-T161 keeps its `worker:` members until the next import. History (audit log, outbox, workflow run logs) still says `worker:`. UI and locale prose still calls sellers "workers". WPM's spec still records the mismatch as open.

### Fixed — imported teams name their members by `person:` reference (CRM-T161, CRM-R73, CRM-D17)

`POST /api/bridges/wpm/teams-import` now makes each team's members the workers' `person_ref` from WPM's list (validated as a `person:` URN), the reference contacts, employments and WPM's events use, instead of `worker:<pid>`. A worker without a valid one joins no team and is counted in the new `without_person_ref`; it never falls back to `worker:`. Teams an earlier import set with `worker:` members are replaced by the next import that names them; nothing is migrated. The import still keeps only `department` and `person_ref` (and reads `pid` to recognise a row).

**Not done or not verified:** not run against a running WPM (tested against a stand-in; WPM's `person_ref` was read from its source on 2026-10-30). Quotas are owned by `worker:` references, so an imported team's roll-up (CRM-R67) now matches no quota and lists its members in `without_quota`; no person-to-worker mapping is built, and `PUT /api/quotas/teams` still takes `worker:` members only, so an imported team cannot be re-saved by hand. Erasing a contact does not remove its `person_ref` from an imported team. WPM answers the import with whole worker records (pay included unless its policy masks it) and does not audit that list read: recorded for WPM's owner, WPM not changed, and WPM's own spec still calls the mismatch open. The `/quotas` page does not show `without_person_ref`.

### Added — the worker service is asked which contacts are its employees (CRM-T160, CRM-R94)

`POST /api/bridges/wpm/employment-check` (admin only, stub-first) sends WPM's overlap check (WPM-R208) the `person:` references of the live contacts, at most 500 a call and never a name, for `CONTACT_RELATIONSHIP_MANAGEMENT_WPM_ORGANIZATION_REF` under `CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_TOKEN`; each yes marks the contacts employees as a hire event would (audited with `via: wpm`), unless the last event applied was a leave; a no changes nothing. A button on `/quotas`. CRM-D16 records why one HR token and one configured organization.

**Not done or not verified:** not run against a running WPM (tested against a stand-in); the token is not the caller's own, as WPM-D135 asks; no schedule; one organization; a no never ends a pause, by design.

### Fixed — the worker service's events are put in order (CRM-T159, CRM-R93)

A hire or leave from WPM that is older (by `occurred_at`, then `effective_on`) than the last one applied for the same person and organization is answered `stale` and changes nothing, so a hire retried after the leave that followed it no longer pauses the contact again. The last kind and time are kept per person and organization while the person is a contact, shown in the subject-access export, deleted on erasure and pruned after a leave.

**Not done or not verified:** not run against a running WPM; an event arriving after the leave's row was pruned (30 days by default, WPM retries for about two) is not ordered; a hire or leave without `occurred_at` is now `422`.

### Added — the worker service's hire and leave events pause marketing (CRM-T158, CRM-R92)

`POST /api/bridges/wpm/events` takes WPM's signed `worker_hired`, `worker_terminated` and `worker_retired` events (`CONTACT_RELATIONSHIP_MANAGEMENT_WPM_WEBHOOK_SECRET`; `404` while unset). A hire marks the contacts with that `person_ref` employees of the organization, which leaves them out of segments, campaigns and nurture steps; a leave lifts it under the consent they already had. Applied once per event id, audited with `via: wpm`, shown on the contact's page. The spec has a "Family bridges" table in integrations.md, CRM-D15, and the DPIA, inventory and record of processing cover the new data.

**Not done or not verified:** no delivery from a running WPM was received (the tests sign requests with the same algorithm, and WPM was adding `data` in parallel); a future `effective_on` takes effect at once rather than when due; events are not ordered (a retried hire after a leave re-pauses); contacts created after their hire are not marked, and the client for WPM's overlap check (WPM-R208) that would find them is not built; the `worker:` versus `person:` reference mismatch in the teams import is unresolved.

### Added — a delay for clicks (CRM-T157, CRM-R91)

`GET /api/attribution` takes `min_click_seconds` (1 to 86,400, with `clicked` counted): clicks reported sooner after sending do not count; echoed in the answer.

### Added — position-model weights (CRM-T156, CRM-R90)

`GET /api/attribution` takes `end_percent` (1 to 49, for `position`): the share each of the first and last touches earns, 40 by default; echoed in the answer.

### Added — attribution settings (CRM-T155, CRM-R89)

`GET /api/attribution` takes `half_life_days` (4 to 90, for `time_decay`) and `min_open_seconds` (opens reported sooner after sending do not count); both are echoed in the answer.

### Added — a reply by e-mail resumes a waiting ticket (CRM-T154, CRM-R88)

`POST /webhooks/inbound-email` (signed like `/webhooks/email`) reads a sender and a subject; a subject carrying a ticket's reference (`[T-0a1b2c3d]`, shown on the ticket) from the ticket's contact puts a waiting ticket back to `open`. Nothing of the message is kept. Not checked against a real mail service.

### Added — a credential for the bridges (CRM-T153, CRM-R87)

`CONTACT_RELATIONSHIP_MANAGEMENT_PPM_SERVICE_TOKEN` and `CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_TOKEN`: sent as a bearer token to PPM and WPM, only over https or to this machine.

### Added — close-day rates in a campaign's ROI (CRM-T152, CRM-R86)

`GET /api/campaigns/{pid}/funnel` takes `rate_basis=close_day` with `convert=true`. The bridge to WPM reads at most 51 pages of workers (WPM refuses a larger offset), and both bridges' contracts were checked against the sibling services' source; neither sends credentials yet.

### Added — close-day rates in attribution (CRM-T151, CRM-R85)

`GET /api/attribution` takes `rate_basis=close_day`: each deal's share to a campaign is converted at the rate of the day the deal closed. Also: `cargo fmt` applied to four files that CI's format check would have refused.

### Added — a starting hazard analysis in the manner of ISO 14971 (CRM-T150, CRM-R84)

`spec/compliance/risk-management.md`: the standard's process against what the software does, thirteen hazards with their controls and status. No conformity is claimed.

### Added — close-day rates in reports (CRM-T149, CRM-R83)

A report of deal amounts can set `rate_basis: close_day` to convert each closing day's sums at that day's rate, for won or lost deals. Fixed on the way: the OpenAPI body test for the bridge routes, and a crash of the reports page when one currency had two rates.

### Added — closing a ticket left resolved (CRM-T148, CRM-R82)

An SLA policy may set `auto_close_days` (1 to 365); the sweep then closes a ticket that has stayed resolved for longer, counted from its last resolution.

### Added — articles suggested for a ticket (CRM-T133, CRM-R66)

`GET /api/tickets/{pid}/suggested-articles`: the published articles that share words with the ticket's title, best first, with the words they share; shown on the tickets page.

### Added — retention for delivery and event logs (CRM-T140, CRM-R81)

The retention sweep also prunes email deliveries and events (`CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS`, 730 days, never below 400) and the event outbox and webhook deliveries (`CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS`, 30 days, never below 7), only rows that are finished with.

### Added — ESLint and Prettier as tests (CRM-T147, CRM-R80)

`pnpm test` fails on a lint or formatting fault and tests the project's own lint rule; `pnpm lint` and `pnpm format` now cover tests, scripts and the configuration files.

### Changed — confirmation and preference links work once (CRM-T146, CRM-R79)

They are random tokens kept only as a hash, spent in the transaction of the act they allow, and deleted a week after they expire or are spent. A preference choice hands the page a fresh token. The unsubscribe link is unchanged, on purpose.

### Added — small groups are left out of reports (CRM-T145, CRM-R78)

A report leaves out any group with fewer than `CONTACT_RELATIONSHIP_MANAGEMENT_MIN_CELL_SIZE` records behind it (5 by default, 0 for none) and says how many it left out. Primary suppression only.

### Changed — every page is scanned for accessibility (CRM-T144, CRM-R77)

The axe gate now covers all pages, not 12, and a test fails if a page is added without being listed. Five barriers it found were fixed.

### Changed — no page shows the service's error text (CRM-T143, CRM-R76)

The UI says what kind of failure it was, in the reader's language, and never the service's own words; enforced by lint and a test.

### Added — a translation-review register (CRM-T142, CRM-R75)

Which locales are drafts and which a native speaker has reviewed (none yet), with a test that holds the register, the keys and the `{placeholders}` to the locale files.

### Added — personal-data inventory, retention schedule, DPIA and record of processing (CRM-T141, CRM-R74)

`spec/compliance/` gains an inventory of every table with its retention class, a DPIA filled in as far as the software goes, and an Art. 30 record; a test keeps the inventory complete. Four tables with no deletion path are named as a gap (CRM-T140).

### Added — bridges to PPM and WPM (CRM-T139, CRM-R72, CRM-R73)

`POST /api/bridges/ppm/deals/{pid}` opens one delivery idea in the project portfolio service for a won deal; `POST /api/bridges/wpm/teams-import` sets a team per department from the worker service. Admin only and stub-first: nothing leaves the process unless `CONTACT_RELATIONSHIP_MANAGEMENT_UPSTREAM_MODE=http`; set `CONTACT_RELATIONSHIP_MANAGEMENT_PPM_SERVICE_URL` and `CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_URL`. Checked against stand-ins, not the running services.

### Added — clawing credit back from a worker (CRM-T138, CRM-R71)

`GET`, `PUT` and `DELETE /api/quotas/clawbacks/{pid}` (admin only): an amount taken back from one worker's credit for a won deal, up to what they hold; attainment follows, for that worker alone.

### Added — CLV at the rate of the day each deal closed (CRM-T137, CRM-R70)

`GET /api/accounts/{pid}/clv?convert_to=&rate_basis=close_day` converts each won deal at the rate in force on its closing day, rounded once per deal; deals with no rate then are named, not taken at 1.0. The account page has a checkbox for it.

### Added — resolving or escalating a ticket that waits too long (CRM-T136, CRM-R69)

An SLA policy may set `wait_limit_action` (`flag`, `resolve` or `escalate`, with `escalate_to`) beside `max_wait_minutes`: the sweep resolves the ticket or reassigns it to that worker, once. It resolves rather than closes, since `closed` is final.

### Added — territories of named accounts (CRM-T135, CRM-R68)

`GET`, `PUT` and `DELETE /api/quotas/territories` and `GET /api/quotas/territory-attainment` (admin only): a territory is a named list of accounts, each in at most one, and the revenue won on them is added per currency, never converted. The `/quotas` page keeps territories and shows what was won.

### Added — teams and their quota roll-up (CRM-T134, CRM-R67)

`GET`, `PUT` and `DELETE /api/quotas/teams` and `GET /api/quotas/team-attainment` (admin only): teams of workers, and each team's quotas and credited won revenue added per currency, never converted. The `/quotas` page keeps teams and shows the roll-up.

### Added — splitting a won deal between workers (CRM-T132, CRM-R65)

`GET`, `PUT` and `DELETE /api/quotas/splits/{pid}` (admin only): a deal is credited to several workers in shares of 10000, shared to the minor unit, and quota attainment follows.

### Added — a limit on how long a ticket may wait (CRM-T131, CRM-R64)

An SLA policy may set `max_wait_minutes`; the sweep flags a `pending` ticket that has waited longer, once, and the tickets page marks it.

### Added — a customer reply resumes a waiting ticket (CRM-T130, CRM-R63)

`POST /api/tickets/{pid}/customer-reply` sends a `pending` ticket back to `open` and starts its SLA clock again.

### Added — the CLV margin and look-ahead converted (CRM-T129, CRM-R62)

`GET /api/accounts/{pid}/clv?convert_to=` also adds `margin_converted_minor` and `projection.converted`, at the same rates as the CLV.

### Added — retention taken from an account's own history (CRM-T128, CRM-R61)

`GET /api/accounts/{pid}/clv?retention_from=history&years=` reads each currency's retention from the latest year against the year before it, held at 100%.

### Added — a CLV panel on the account page (CRM-T127, CRM-R60)

The account page shows lifetime value per currency, with the margin and the discounted look-ahead when asked for.

### Added — margin and a discounted look-ahead on CLV (CRM-T126, CRM-R60)

`GET /api/accounts/{pid}/clv` takes `margin_bps`, `retention_bps`, `years` and `discount_bps`, and answers with `margin_minor` and `projection` per currency.

### Added — quotas and commission plans (CRM-T125, CRM-R59)

`/api/commission-plans`, `/api/quotas` and `GET /api/quotas/attainment` (admin only): what each worker is to win in a period, a tiered plan that pays on it, and where each worker stands, with the `/quotas` page.

### Added — opens and clicks as attribution touches (CRM-T124, CRM-R58)

Mail-provider open and click events are recorded once per message, only while the person still consents (the service never turns tracking on), and `GET /api/attribution?touches=sent,opened,clicked` can count them as touches.

### Added — a public help centre and a deflection report (CRM-T123, CRM-R57)

Published knowledge-base articles open to anyone under `/kb/` (off until `CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_KB` is set, rate limited, plain text, counted without identifying anyone), the `/help` pages, and `GET /api/insights/kb-deflection` with a Public help centre panel on the Articles page.

### Added — time-decay and position-based attribution (CRM-T122, CRM-R56)

Two more models for `GET /api/attribution` and the Attribution page, exact to the minor unit: `time_decay` (a touch's weight halves every 7 days before the deal closed) and `position` (40% first, 40% last, 20% between).

### Added — SLA clocks that stop while a ticket waits for the customer (CRM-T121, CRM-R55)

A ticket moved to `pending` stops its SLA clock and does not breach while it waits; leaving `pending` moves each deadline by the waiting that counted against it, in working time on a business calendar.

### Added — a sweep for money that skips masking (CRM-T120)

A test asks every `GET` endpoint as a masked reader, after the service has seeded one distinctive amount, and fails if the amount appears in any answer.

### Fixed — CLV is masked (CRM-T119)

`GET /api/accounts/{pid}/clv` returned an account's money to a caller whose collection read is masked. It now returns the count of won deals and `null` for the figures, as the forecast does.

### Added — converted CLV (CRM-T118, CRM-R54)

`GET /api/accounts/{pid}/clv` can show the lifetime value as one total in a chosen currency, naming the rates used and the amounts left out for want of a rate.

### Added — converted forecast (CRM-T117, CRM-R53)

`GET /api/forecast` and the deal board can show the forecast as one total in a chosen currency, naming the rates used and the totals left out for want of a rate.

### Added — converted campaign ROI (CRM-T116, CRM-R52)

The campaign funnel can count revenue won in other currencies at the exchange rate in force, so ROI is not understated, naming the rates used and the revenue left out for want of a rate.

### Added — converted attribution (CRM-T115, CRM-R51)

`GET /api/attribution` and the Attribution page can show every figure in one currency, naming the rates used and the credit left out for want of a rate.

### Added — exchange rates and converted reports (CRM-T114, CRM-R50)

Hand-entered exchange rates (a pair, a day, a source) and a deal report that shows its sums in one currency using the latest rate on or before a date, naming the rates and listing what it could not convert.

### Added — multi-touch attribution (CRM-T113, CRM-R49)

Won-deal revenue shared among the campaigns that touched the buyer, under a first-touch, last-touch or linear model, exact to the minor unit and per currency (`GET /api/attribution`), and an Attribution page.

### Added — Markdown lint (CRM-T94)

`rumdl` runs in the `lint` stage (`.rumdl.toml`), and Woodpecker gains the `lint` step it lacked. Formatting findings fixed in 16 files.

### Changed — dependencies (2026-10-25)

Cargo lockfiles brought to the latest compatible versions (service and matcher); `jsonschema` 0.58 to 0.60; the two GitHub Actions that were behind (`Swatinem/rust-cache` 2.9.3, `taiki-e/install-action` 2.87.30, still pinned by SHA); the Stalwart mail image digest in `compose.email.yaml`. The UI's Lily Design System packages and `vite` are at their latest. Not taken: TypeScript 7 (`svelte-check` does not run on it yet).

### Fixed

- Tests for the limits and the fixed filter values of the new rules (calendar, reports), found by mutation testing; a weekly mutation-testing workflow (CRM-T94).
- The release workflow no longer expands tag names, the actor or step outputs into shell scripts, keeps no token in the checkout, and uses no build cache in the job that signs and publishes; Dependabot waits a week before proposing a new release (found by `zizmor`, CRM-T94). Not yet run: test it with a release-candidate tag.
- On a phone-width screen (360 px) the page no longer scrolls sideways: the header wraps and form fields fit their panel (CRM-R46).

### Added

- A report builder: count records, or add up deal amounts per currency, grouped by one field, with filters and a date range, saved and shared like a view (CRM-R48).
- Tags on contacts, accounts, leads and deals: find records by tag, select a segment by tag, and have tags exported and erased with the person (CRM-R47).
- Business calendars: an SLA policy can count its targets in working time (windows per weekday, a time zone, holidays) instead of round the clock (CRM-R45).
- Lead assignment: a `lead_created` workflow trigger, a lead source condition and an `assign_owner` action that gives each new lead to a worker in turn or by load, with a notification, a run log and a dry run (CRM-R44).
- Import of contacts and accounts from a CSV, with a preview, duplicate advice, lookups in the person and organization services, no consent and no workflows, and undo (CRM-R43).
- File attachments on contacts, accounts, leads and deals: an allow-list of types checked against the file's start, a size limit, an optional malware-scan command, integrity-checked downloads that are always attachments, subject access and erasure (CRM-R42).
- Typed custom fields on contacts, accounts, leads and deals, with a sensitivity that decides masking, sealing, subject access and erasure (CRM-R41).
- Validation errors name the field in the contact and account edit forms; the executive pack and pipeline hygiene read less from the database; the sign-in tests share a process with the others (CRM-T78 to CRM-T80). The matcher is 0.2.0 in the tree, not published (CRM-T87; published 2026-10-31).
- Explainable workflow rules: a trigger, conditions in the segment filter language and a closed list of actions, with a dry run, a loop guard, consent re-checked inside enrolment, and a run log that says why each run happened (CRM-R40).
- `PUT /api/accounts/{pid}` to edit an account after creation (audited by field name), with an edit form on the account page (CRM-R39).
- A contact's optional `given_name`, and `PUT /api/contacts/{pid}` to edit a contact after creation (audited by field name), with an edit form on the contact page (CRM-R38).
- Email templates with merge tokens, a live preview for a made-up contact, and the unsubscribe link required in every body; campaigns and nurture steps can use one (CRM-R36).
- Saved views of the five main lists, per user or shared, in a view bar above each (CRM-R35).
- CSV import of leads with a per-row report, duplicate advice and undo (CRM-R34).
- Server-side search across the main records: accent-blind, typo-tolerant, respecting what the caller may read (CRM-R33).
- Task reminders and a notifications inbox: assigned tasks and SLA breaches notify the assignee once, only for records they may
  read (CRM-R32).
- Web form lead capture (`POST /forms/{slug}`): a sign-up form on a website makes a lead and asks the visitor to confirm
  before anything is mailed; origin check, rate limits and a honeypot protect it (CRM-R31).
- Production-readiness assessment ([spec/plan.md](spec/plan.md)), compliance
  evidence pack ([spec/compliance](spec/compliance/index.md)), tamper-evident
  audit chain, fail-closed production boot, security headers and CSP,
  supply-chain CI stage with SBOMs, hardened Containerfiles, and an axe
  accessibility gate.
- Special files for a public repository: README, LICENSE, CITATION.cff,
  CODEOWNERS, MAINTAINERS, GOVERNANCE, SECURITY, CONTRIBUTING, RFC, INSTALL,
  NEWS, COMPARISONS, BENCHMARKS, AI_STATEMENT.
- Standalone CI for GitHub Actions and Woodpecker.

### Changed

- The repository is self-contained: shared crates come from crates.io or a
  pinned git revision instead of monorepo paths.
- Front-end npm dependencies updated to latest.
