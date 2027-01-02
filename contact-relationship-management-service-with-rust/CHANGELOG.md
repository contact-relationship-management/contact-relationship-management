# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.8.2] — 2027-01-02

### Fixed

- `scripts/email-dev.sh up` configures the development mail server again: the pinned Stalwart CLI (now 1.0.14) reads
  the server's schema, and the submission listener uses the field name `implicitTls`.

### Changed

- The development mail server is Stalwart 1.3.
- Mutation tests run with cargo-nextest, which kills a test that a mutant makes hang. Install
  `cargo-nextest` to run `scripts/ci-check.sh mutants` or `mutants-diff`.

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

Run the ten new migrations before starting the service: ticket themes, account teams, network member roles and dates,
engagement exercises, ticket teams, duplicate deferrals, support grants, the text of a theme's action, exit export
requests and addresses in stored send errors. The first retention sweep also removes what was left on records already
removed.

### Added

- `task export_attachments dir:<empty directory>` hands over every attached file readable and checked, for the exit
  procedure (CRM-T582).
- Consent profiles and purposes (`/api/consent-profiles`, `/api/consent-purposes`), consent per channel, a consent
  jurisdiction on contacts, imports, web forms, campaigns and nurture sequences, and counts by profile in the campaign
  preview (CRM-T166).
- Sender details on the organization settings, added to campaign and nurture mail. A profile that requires them holds the
  send until they are set (CRM-T166).
- Ticket themes and recurrence, ticket teams with record-level access, leadership pack outcomes, contact load, account
  teams, network member roles and dates, engagement exercises and duplicate deferrals (CRM-T319, CRM-T320, CRM-T324,
  CRM-T326, CRM-T328).
- Customer-approved supplier support grants under `/api/support-grants` (CRM-T280).
- `POST /api/operations/exit-export`, `CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_OVERRIDES` and an erasure certificate
  template (CRM-T285).
- Attachment contents and theme actions are sealed with the field keys, and `rotate_field_keys` covers them (CRM-T279).
- `CONTACT_RELATIONSHIP_MANAGEMENT_GROUP_PERSONA_MAP`, directory groups to personas (CRM-T277).
- Audit-stream lag gauges and the `CrmAuditStreamLagging` alert (CRM-T281).
- A notice for sensitive concerns on a web form, read with `GET /forms/{slug}` (CRM-T321).
- `limit` and `cursor` on stale-deals and follow-ups, and on their MCP tools.
- Events `deal_reopened` and `priority_changed`.
- Metric `record_counts_read`.

### Changed

- Rust 1.101.0 builds the service; the minimum supported version is 1.99.
- **Breaking:** the exit export needs a second administrator's approval in their own signed-in request:
  `POST /api/operations/exit-export/requests`, then `.../requests/{pid}/approve`, then
  `POST /api/operations/exit-export` with `{"request_pid": "..."}`. It reads one snapshot and
  takes no `Idempotency-Key` (CRM-T486, CRM-T487, CRM-T488).
- **Breaking:** an on/off setting with a value other than 1/true/yes/on or 0/false/no/off now stops start-up, and
  `CONTACT_RELATIONSHIP_MANAGEMENT_WRITE_AUDIT` takes `strict` or nothing. Check your settings before upgrading
  (CRM-T489).
- A merge of two contacts with different consent jurisdictions is refused with `409`. Each purpose entry in a merge or
  unmerge answer now names its `channel`.
- The subject-access export also holds consent states on every channel, engagement exercises, reasons a possible
  duplicate was put off, and ticket themes with their actions.
- The retention sweep also removes the attachments, tags, external links and custom field values of the records it
  deletes, and counts them. A lead import's undo keeps a lead that has any of these.
- `check` now refuses every configuration `start` would refuse without connecting.
- `CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_STREAM_URL` is part of the residency answer and start check.
- The ticket theme recurrence insight gives `total` as `null` while a group is left out.
- An unknown ticket `status` filter, or custom-field `entity` filter, is 422.
- The MCP segment preview takes any consent purpose the CRM defines.

### Fixed

- Erased tour contacts and their merged duplicates stay out of active data.
- Import undo and retries, sales outside a worker's own quota in team reports, concurrent import lookups in file order,
  webhook delivery and removal, and paged exchange rates (CRM-T457).
- The final consent decision is recorded after every address lookup (CRM-T465).
- Limited which personas may take a read elevation; revoking a support grant ends the requester's elevations. The
  service enforces this itself, so a policy file of your own is covered too (CRM-T482).
- A masked read hides an account's personal and sensitive custom fields and its files (CRM-T483).
- A revoked support grant stops being honoured at once (CRM-T484).
- Keycloak's `groups` claim reaches the directory group persona map (CRM-T490).
- A merge and its undo keep the stricter consent on every channel, end enrolments under withdrawn purposes, keep the
  consent jurisdiction and mailbox suppression, and keep the delivery that says most about a message having gone.
- Simultaneous web-form submissions and imports make one contact per person.
- A contacts retention override applies to merged contacts too.
- Stored and logged send errors hold no address, and the mail provider client follows no redirect.
- An unacknowledged consent-profile row can no longer loosen a send.
- Queued webhooks are sent even when new events cannot be fanned out.
- An insight answer over 1 MiB is served, not a 500.
- `db truncate` completes on a database that holds audit rows.
- The audit-stream backlog is reported before a first batch is accepted.
- Stale deals age a reopened deal from its reopening.
- Open-deal and open-ticket gauges are current at each scrape.
- Attachment key rotation reports every file it could not re-seal and holds each attachment while rewriting it.
- A very large deal amount no longer fails the forecast.
- A ticket theme action cannot be the mask placeholder.
- Cached insight answers are kept apart by the kind of elevation in force.

## [0.7.5] — 2026-12-27

### Added

- Added the optional `publish_events` task for acknowledged event outbox delivery (CRM-T466).

### Fixed

- Preserved nurture progress, bounded retries and recorded the final consent decision. Run the two new migrations for progress and delivery outcomes before starting the service.
- Aligned keyed upload and import limits, corrected webhook retry timing and error handling, and fixed least-open previews and configuration checks.

### Changed

- Updated matcher to 0.2.6, axa to 0.31.1, axa-test to 0.22.1, lettre to 0.11.27 and Redis to 1.8.6 (CRM-T477).

## [0.7.4] — 2026-12-26

### Changed

- `contact-relationship-management-matcher` `0.2.4` → `0.2.5` (`CRM-T455`).

## [0.7.3] — 2026-12-26

### Added

- `tls_key_exchanges_total{group="…"}` counter on `GET /metrics.prom`, populated from `axa::tls::install_counting_provider()` for outbound TLS connections using the process provider (`reqwest`, `lettre`, `redis`), plus the example alert rule `CrmTlsClassicalKeyExchange` (`CRM-R112`, `CRM-T451`, `CRM-T452`).

### Changed

- Updated `croner` 5.1.0 → 5.1.2, `jsonschema` (and `referencing` / `jsonschema-*`) 0.66.1 → 0.67.0, and `thiserror` / `thiserror-impl` 2.0.21 → 2.0.24 within the two-day cooldown (`CRM-T453`).
- `axa` `0.27.1` → `0.31.0` and `axa-test` `0.18.1` → `0.22.0` (with `axa-cursor-pagination` `0.1.7`, `axa-environment` `0.2.2`, `axa-postgres-job-queue` `0.8.1`, `axa-postgres-sqlx` `0.2.5`, `axa-redis-cache` `0.3.6` and `axa-request-rate-limit` `0.3.9`), taken inside the two-day publish-age cooldown on the owner's instruction without changing the cooldown setting (CRM-T451).
- `rust-version` is now `1.99` (up from `1.98`), as required by `axa` `0.30+`.
- Inherited from `axa` `0.28`–`0.31`: timed-out write requests (`POST`, `PUT`, `PATCH`, `DELETE`) return `504` instead of `408` (`code` stays `request_timeout`), `--environment development` or `test` is refused when `APP_ENV` names a deployment, and `Queue::connect` creates the `axa_queue_running` partial index and refuses a broader unique index beside `axa_queue_unique`.

## [0.7.2] — 2026-12-25

### Fixed

- An assignment that commits while a calendar, template or commission plan is being removed now prevents removal.
- Tickets keep their targets and calendar through pauses. Both deadlines fall back together when a calendar is too sparse. Wait and closing sweeps check the priority again under lock.
- Campaigns retain empty selections, recheck only contacts due and preserve completed recipient counts across concurrent runs.
- Quotas and teams include all matching records. Overlapping quotas count each worker’s share only once in other currencies.
- Reports limit rows after suppression and conversion and refuse more than 20,000 intermediate cells. Reports and attribution include exact monetary text.

### Upgrade

- Apply migration `20261225000000_ticket_terms_and_campaign_audience.sql` before starting 0.7.2. Existing tickets without stored terms extend their deadlines by elapsed waiting time. Campaign selections are recovered from deliveries and audited starts (CRM-T450).

## [0.7.1] — 2026-12-25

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

- A business calendar's working window may end at `24:00`, the end of its day (CRM-T442). An earlier version cannot read a calendar that has one, and counts its policies' targets round the clock.

## [0.6.3] — 2026-12-24

### Added

- `PUT /api/sla-policies/{pid}` changes a policy's targets, wait limit and automatic closing, and `DELETE` removes it. Since 0.6.0 refused a second policy for a priority, a wrong one could not be corrected (CRM-T438).
- `POST /api/operations/jobs/{pid}/release` (admin) runs again a job that waits for review after losing its worker, and `/clear` gives it up. Both are audited. `GET /api/operations/jobs/waiting` names the campaign a send is for (CRM-T384), and lists campaign sends that failed as well as those that lost their worker (CRM-T437).

## [0.6.2] — 2026-12-23

### Fixed

- Two people changing one record's tags no longer undo each other's change: `PUT /api/{contacts|accounts|leads|deals}/{pid}/tags` takes an optional `from`, the names the caller saw, and applies only the difference. Without it the set is replaced whole, as before (CRM-T434).

### Changed

- axa 0.27.1, tokio 1.55.0 and other patch releases (CRM-T435).

## [0.6.1] — 2026-12-23

### Security

- **High:** with Mailgun, a complaint or bounce that met a database failure or an outage of more than five minutes could be refused when Mailgun sent it again, so the address was not suppressed and the consent not withdrawn. Mailgun does not say whether it signs a retry again; if it does, nothing was lost. A callback is now used up only once its event is stored, and one up to nine hours old is accepted (CRM-T431). Affects 0.6.0 and earlier, only with Mailgun. [GHSA-pc73-wq9h-cm9p](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-pc73-wq9h-cm9p)

## [0.6.0] — 2026-12-23

### Security

Found by this project's own audit of 0.5.0. The severities are the project's own ([SECURITY.md](../SECURITY.md)); CVEs were requested on 2026-12-23.

- **High:** a web form, or a staff request to confirm, about a purpose the person had withdrawn set it to `pending`. Under a looser regime than opt-in (not the default) marketing could then be sent with nobody having confirmed. A withdrawal now stays in force until the person confirms, and a form nobody confirmed is no evidence of consent (CRM-T426). Affects 0.2.0 to 0.5.0. [GHSA-hfp4-56vw-mwg7](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-hfp4-56vw-mwg7)
- **High:** after the retention sweep deleted the row of a merged contact, erasing or exporting the contact it was merged into missed the files, custom values, tags and form submissions left on it, and the erasure still reported success. Run `cargo run -- task repair_erasures` after upgrading (CRM-T427). Affects 0.2.0 to 0.5.0. [GHSA-9w4g-qqgr-69r2](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-9w4g-qqgr-69r2)
- **High:** enrolling a contact in a nurture sequence did not check the caller's access to that contact (CRM-T426). Affects 0.5.0 and earlier. [GHSA-m8vv-mjw7-8mm4](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-m8vv-mjw7-8mm4)
- **High:** a withdrawal recorded by staff while the contact was being merged could be lost, leaving the remaining contact granted (CRM-T426). Affects 0.1.2 to 0.5.0. [GHSA-jx2c-2fp9-77hx](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-jx2c-2fp9-77hx)
- **High:** a complaint or bounce for a message whose sending was interrupted after the hand-off to the provider was dropped, so the address was not suppressed (CRM-T426). Affects 0.5.0 and earlier. [GHSA-4pqm-m845-cc5g](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-4pqm-m845-cc5g)
- **Medium:** merging a contact dropped the pause on marketing to a current employee (CRM-T426, CRM-T428). Affects 0.2.0 to 0.5.0. [GHSA-w3rv-p5j5-mvw4](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-w3rv-p5j5-mvw4)
- **Medium:** answers kept for `Idempotency-Key` retries were stored in plain text for 24 hours, webhook signing secrets and preference links among them. They are sealed with the field keys (CRM-T427). Affects 0.2.0 to 0.5.0. [GHSA-w3m3-jxhq-g247](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-w3m3-jxhq-g247)
- **Medium:** the web form's confirmation mail repeated the name typed into the form, so a stranger could have short text of their own mailed to any address. It no longer does, in any language or in its `To` header (CRM-T425). Affects 0.2.0 to 0.5.0. [GHSA-x47r-c6w8-h9jq](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-x47r-c6w8-h9jq)
- **Low:** the webhook address check accepted some IPv6 forms of private addresses. An IPv6 address must now be global unicast; an existing subscription that resolves to an address now refused stops being delivered to (CRM-T425). Affects 0.2.0 to 0.5.0. [GHSA-5vvp-ph43-7xjq](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-5vvp-ph43-7xjq)

### Added

- Migrations `20261222042600` (spends confirmation links older than a withdrawal), `20261222042601` (`email_deliveries.past_message_ids`) and `20261222042602` (one active enrolment per contact and sequence; duplicates end as `exited`) (CRM-T426).
- The MCP tools for contacts, accounts, leads, deals, tickets, activities and articles take `limit` and `cursor` and give the next cursor (CRM-T427).
- `merged_contacts_past_horizon` in `GET /api/retention` and `merged_contacts_scrubbed` in `POST /api/retention/sweep` (CRM-T427).
- Migrations `20261222042701` (one live SLA policy per priority; the oldest is kept, the others soft-deleted) and `20261222042801` (nine lookup indexes) (CRM-T427).

### Changed

- `POST /api/contacts/{pid}/consent/request` on a `withdrawn` purpose answers `state: "withdrawn"` and leaves it withdrawn until the person confirms; it is audited as `consent_confirmation_requested`. A web form does the same (CRM-T426).
- `POST /api/nurture-sequences/{pid}/enrollments` answers `422` when the contact is already active in the sequence, and `403` when the caller may not write the contact (CRM-T426).
- `POST /api/nurture-sequences` refuses a `delay_hours` over 8,760 (`422`) (CRM-T426).
- `POST /api/nurture/advance` answers `200` with an enrolment it could not advance counted in `held`; it failed the whole sweep before (CRM-T426).
- The employment check also asks about the `person:` references of contacts merged into a live one (CRM-T426).
- The retention sweep deletes every delivery of a completed or cancelled campaign past the mail horizon, whatever its state (CRM-T426).
- `POST /api/sla-policies` answers `422` for a priority that already has a policy (CRM-T427).
- For MCP `2025-06-18` and `2025-11-25`, a list's `structuredContent` is `{"items", "next_cursor"}`; it was an array, which those versions do not allow (CRM-T427).
- The retention sweep scrubs a merged contact and keeps its row while the contact it was merged into has one (CRM-T427).
- A lead's conversion refuses a deal `POST /api/deals` would refuse, and audits the contact and the deal it makes (CRM-T427).
- An import undone while it runs stops, and answers with its record as `undone` (CRM-T427).
- `GET /api/break-glass` lists the grants still to review first and counts all of them (CRM-T427).
- A worker process and a task refuse to run with a setting out of range, as a server does (CRM-T427).
- **After upgrading, run `cargo run -- task repair_erasures`** in this directory, or `/app/crm-service task repair_erasures` in the image, with the server's settings. It lists what earlier erasures left; adding `apply:yes` scrubs it and cannot be undone. In production apply the migrations first (`db migrate`); in development the command applies them itself (CRM-T427).

### Fixed

- When a mail provider's answer is lost after it was sent a message, the outcome is recorded as unknown: a `do_not_resend` campaign or a nurture step does not send a second copy (CRM-T426).
- A person service that is down or answers an error no longer makes a campaign's contacts `no_address` and lets it complete; the deliveries are tried again (CRM-T426).
- An error answer from an upstream service is no longer read as a display name ("Not Found") (CRM-T426).
- A retryable delivery no longer waits behind a batch of deliveries with no address (CRM-T426).
- A nurture step already sent to a contact adds no second touch, event or count when they are enrolled again (CRM-T426).
- Attribution names a nurture step by its sequence, not "(deleted campaign)" (CRM-T426).
- Two reorders in one board column no longer deadlock into a `500` (CRM-T427).
- Two overlapping quotas, or two splits of a deal, set at once no longer both stand (CRM-T427).
- The wait-limit and auto-close sweeps leave alone a ticket that changed while they ran (CRM-T427).
- The SLA register no longer reports a first response already made as late (CRM-T427).
- Forecast trends show the newest 200 snapshots, not the oldest (CRM-T427).
- A territory past the 500th can be set, and its revenue is counted (CRM-T427).
- A rename that fails in the database answers the failure, not "already exists" (CRM-T427).
- A team imported from WPM whose name contains "a plan" keeps it (CRM-T427).
- A ticket deadline no longer skips a working window that starts or ends in the hour lost to a clock change (CRM-T425).
- A valid attachment with a name over 120 characters is accepted and its name shortened, instead of refused as the wrong kind (CRM-T425).
- A message with no recipient name is addressed by the bare address (CRM-T425).
- An employment event for a person whose merged contact a retention sweep has scrubbed still applies to the surviving contact (CRM-T428).
- `contact-relationship-management-matcher` 0.2.4: names in Indic, Thai, Japanese and other scripts keep their vowel signs, `+44 (0)20` is read as `+44 20`, and `Mr Smith` gives a family name, so some duplicate scores change (CRM-T425, CRM-T429).
- `rusty_paseto` 0.10.2, for RUSTSEC-2026-0714; the service does not use the part at fault (CRM-T422).

### Domain crate

- **Breaking:** `public_text::confirmation_mail` no longer takes a name, and `Text::mail_body` has no `{name}` (CRM-T425).
- A working window that starts or ends in an hour the clocks skip counts the part of it that happens, instead of being dropped that day (CRM-T425).
- `attachments::clean_name` cuts a long name before an accepted extension, and `check` reads the kind from the whole name (CRM-T425).
- `webhooks::is_public_ip` accepts an IPv6 address only when it is global unicast, and judges one that carries an IPv4 address by it (CRM-T425).

## [0.5.0] — 2026-12-20

### Added

- `cargo run -- task stream_audit` sends the audit trail to a SIEM as JSON lines over HTTPS, from where the receiver last accepted (`CONTACT_RELATIONSHIP_MANAGEMENT_AUDIT_STREAM_URL`, `CONTACT_RELATIONSHIP_MANAGEMENT_AUDIT_STREAM_TOKEN`; schema `crm.audit.v1` in `spec/audit.md`). Off until it is set and run. Migration `20261218000000_audit_stream.sql` (CRM-T281).
- `campaigns.unknown_outcome` (`resend` or `do_not_resend`), given on `POST /api/campaigns` and returned with every campaign: whether a delivery handed to the provider by a run that was then lost is sent again. `do_not_resend` settles it as failed, counted as `unknown_not_resent` in the run's `campaign_run` audit row. New campaigns default to `do_not_resend`; the migration keeps existing ones on `resend` (CRM-T380).
- `PUT /api/campaigns/{pid}/unknown-outcome` changes that rule on a draft, scheduled or running campaign, audited as `campaign_unknown_outcome_changed` with `from` and `to`; a completed or cancelled campaign refuses it (`422`) (CRM-T413).
- `config/prometheus-alerts.example.yml`: example Prometheus alert rules for a change without an audit row, jobs waiting for a person, ready jobs not being run, failed jobs and a process not reading the queue. A unit test holds each metric they name to the registry; they were not loaded into a Prometheus.
- `/metrics.prom` has `writes_without_audit_total`: changes under `/api` that succeeded without an audit row, on a route not listed as making none. Anything but zero is a defect; the log names the route (CRM-T343). With `CONTACT_RELATIONSHIP_MANAGEMENT_WRITE_AUDIT=strict`, which is for tests, such a change is answered `500` after it has committed.
- Twelve reads about one record write an audit row on that record, and answer `500` if it cannot be written: an account's `clv` and `partnerships`, a campaign's `deliveries` and `funnel`, a contact's `consents`, one lead, contact or account import, a deal's quota split and clawbacks, a webhook subscription's `deliveries` and a workflow's `runs` (CRM-R104, CRM-T281).
- Sixteen collection reads write an audit row naming the view, and answer `500` if it cannot be written: `/api/dashboards/sales`, `/sla` and `/activity`, `/api/forecast`, the lead, contact and account import lists, `/api/audits` and `/api/audits/recent`, `/api/break-glass`, `/api/events/recent`, `/api/groups`, `/api/operations/jobs/waiting`, and `/api/quotas`, `/api/quotas/teams` and `/api/quotas/territories` (CRM-R104, CRM-T281). Each now costs one more write; a page that asks for a dashboard often adds that many rows to the trail.
- Seven reads write an audit row, and are refused if it cannot be written: a record's file list, custom-field values, tags and outside links, a contact's merge history, a working group's roster, and a segment preview (CRM-R104, CRM-T281). Each of these reads now costs one more write.
- `GET /api/operations/jobs/waiting` (admin) lists the jobs waiting for a person in `needs_review`, oldest first, at most 200, without their arguments. It reads only; nothing releases one (CRM-T384).
- `/metrics.prom` counts the job queue at each scrape in a process that has one: `jobs_needs_review` (a campaign send lost with its worker waits there for a person), `jobs_failed`, `jobs_ready` and `jobs_oldest_ready_seconds`. `job_queue_counts_read` is 0 when they were not read, and they are then zero: alert on `jobs_needs_review > 0` only where it is 1 (CRM-T384).
- Quotas, standings, team roll-ups and territory revenue give every amount as exact decimal text beside the number: `amount_minor_text`, `quota_minor_text`, `revenue_minor_text`, `remaining_minor_text`, `commission_minor_text`, `other_currencies_text` (CRM-T398). The numeric fields are unchanged. A commission band's amounts have no text form yet.

### Fixed

- **Security:** totals of deals leave out deals the caller may not read, whose amount could be read from a total with no other deal in it: `GET /api/accounts/{pid}/clv`, `/api/attribution`, `/api/campaigns/{pid}/funnel`, `/api/dashboards/sales`, `/api/forecast`, `/api/insights/executive` and `/api/quotas/territory-attainment`, and the counts of deals beside them. Figures change only for a caller whose policy denies, not masks, a deal (CRM-T321). Reports, stored forecast snapshots and quota credit still include them.
- **Security:** the answer to a write on a contact, deal or lead no longer names it to a caller who may write it but not read it; the name is `•••`, and that placeholder is refused as a name (`422`) (CRM-T278).
- **Security:** `PUT /api/{contacts,accounts,leads,deals}/{pid}/custom-fields` answered with every custom field unmasked, so a caller whose reads are masked was shown personal and sensitive values by changing any field. The answer is now masked as the caller's read is (CRM-T278).
- `GET /api/contacts/{pid}/duplicates` asks the person service for its candidates' addresses together, so a slow person service delays the answer by about 6 s at most, not about a minute (CRM-T331).
- Lead and contact import previews look through 50,000 contacts and 50,000 leads for likely duplicates, not 5,000 and 2,000, and compare those sharing most words of the name first; an account import compares every account, not the oldest 5,000, so its `duplicates_partial` is now always `false` (CRM-T331).
- `GET /api/contacts/{pid}/duplicates` also compares contacts past its first 5,000 whose name or person reference is like the one asked about; it found none of them before (CRM-T331).
- Duplicate advice in the lead and contact imports and their previews leaves out leads the caller may not read; it named them (CRM-T278).
- `GET /api/workflows/{pid}/runs` and the sample in `POST /api/workflows/{pid}/dry-run` leave out records the caller may not read; they named them by id to an administrator denied them (CRM-T278). The dry run's counts still include them.
- `GET /api/dashboards/activity` and the executive pack's `activities_logged` count only activities on records the caller may read, as the activity feed lists; before, they counted every activity (CRM-T321).
- `GET /api/insights/executive` showed `tickets_resolved` and `campaigns_started` as 0 whatever had happened: it looked for audit actions that are never written. Both are counted now, resolved tickets without those the caller may not read. A campaign started by `POST /api/campaigns/{pid}/run` writes a `campaign_started` audit row, which it did not before; campaigns started that way earlier are still not counted (CRM-T417, CRM-T321).
- A campaign send gives its database connection back before it calls the mail provider; it held it through the call, so slow sends could use up the pool (CRM-T414).
- A campaign delivery late in a slow batch could be taken up by a second worker after ten minutes while the first still held it, and both could send and settle it. A claim now carries the row's attempt number: a run hands a message to the provider, settles the row or releases it only while it holds the latest attempt, and the ten-minute clock restarts at the hand-off. A run also claims each delivery at its turn rather than a batch at once, so a slow or lost run holds one and another run can send the rest (CRM-T395). A send that itself takes more than ten minutes, or a worker lost after the provider accepted, has an unknown outcome: it is sent again only by a campaign set to `resend` (CRM-T380).
- `POST /api/contacts/{pid}/preferences-link` commits the link and its audit row together, and the audit row marks the request's idempotency key, so a retry whose response was lost does not issue a second link (CRM-T343). Before, the row was written as a read, after the link.
- A campaign cancelled while its send job was working could go on sending the batch it had claimed, and could then be marked `running` or `completed` over the cancellation. The job now starts a campaign only from `scheduled`, completes it only from `running`, and reads the live status before each message; claims it did not send go back to `pending` (CRM-T394). A message already being handed to the provider when the cancellation commits can still go. **A campaign cancelled during a real send before this release may have mailed more people than its status suggests: compare its `email_deliveries` with the time of the cancellation in the audit trail.**
- A real send stopped at the first batch that sent nothing, so with contacts that had no address at the front of the queue it left deliverable contacts unsent and the campaign `running`. It now goes on while contacts it has not tried remain (CRM-T396).
- A campaign batch records its audience with one statement in place of one per contact (CRM-T399).
- The erasure statement that clears a contact's declared preference and role fields is now a checked query, read by the query-cache check and the soft-delete census like the others (CRM-T406).
- `GET /api/attribution?model=time_decay` now has a request test covering won deals of `134_217_728` and
  `9_007_199_254_740_993` minor units (`time_decay_attribution_handles_deals_above_the_128_bit_weight_product_limit`),
  closing the remaining verification gap of `CRM-T397`.
- `GET /api/attribution?model=time_decay` no longer fails with `422` for the whole report when one won deal holds 134,217,728 minor units or more (USD 1,342,177.28): the amount times a touch's weight passed `i128`. Shares are now exact for every amount (CRM-T397).
- `GET /api/contacts/{pid}` and `GET /api/accounts/{pid}` now serialize and mask `amount_minor_text` alongside `amount_minor` via `ExactDeal` so masked deals and amounts above `2^53 - 1` minor units remain exact on contact and account detail views (CRM-T392).
- Public unsubscribe, confirmation, preference, and email-webhook handlers now resolve a merged contact through to the surviving live record instead of reporting success without changing consent or failing lookup (CRM-T385).
- Nurture email open and click webhooks now check the nurture sequence's consent purpose via `consents::purpose_of_message` instead of falling back to `marketing` (CRM-T386).
- Merging contacts that both hold deliveries for the same campaign or nurture step no longer fails: both historical rows and message IDs move to the survivor with one active send slot (`sent` > `sending` > other) so reruns never mail twice, and unmerging restores each contact's original row. Run the migrations (`merged_email_deliveries`) (CRM-T388).
- Held nurture enrolments (employment pauses or retryable missing-address holds) no longer starve later due recipients: `POST /api/nurture/advance` now scans behind a persisted wrapping cursor (`nurture_sweep`). Run the migrations (`nurture_sweep_cursor`) (CRM-T389).
- A `POST` retried with the same `Idempotency-Key` after the service stopped between a change and its answer made the change again. It now gets `409` without `Retry-After`: check what was changed, then use a new key. Run the migrations (CRM-T343).
- `GET /api/audits?owner=&since=` no longer answers an empty or short list when other owners have newer entries: it took the newest 2,000 rows of everyone and then filtered (CRM-T371). **An incident review that relied on an empty answer should be run again.**
- A subject-access export of a contact now includes the custom values, files and tags left on contacts merged into it through another merge (A into B into C); they were missing (CRM-T376). **An export sent before this for such a contact was incomplete.**
- The subject-access export also covers what erasure deletes and the export missed: the records, enrolments, employments, working groups, mail suppressions, notifications, workflow runs and web form submissions of the contact and the contacts merged into it, and lead activities and lead custom values (CRM-T382). New members: `merged_contacts`, `form_submissions`, `working_groups`, `email_suppressions`, `notifications`, `workflow_runs`; a lead's custom value says `from_lead`. **Earlier exports were incomplete.**
- **Run `task restore_suppressions` once after upgrading.** It restores the mailbox suppressions that earlier merges left on the merged contact, so mail to the surviving contact stops again (CRM-T378). It writes no audit rows; run again, it restores one a person has since lifted. **Mail may already have been sent to a bounced or complaining mailbox between the merge and the upgrade.**
- An attachment file that could not be removed (after an erasure or a deletion) was only logged; it is now queued in the same transaction and retried every hour, and a missing storage volume no longer counts as a removed file. New table `attachment_removals`: run the migrations (CRM-T325).
- Lead, contact and account import previews compared a file with only the first 5,000 contacts and accounts and 2,000 leads, and did not say so; they now answer `duplicates_partial` and the page warns (CRM-T331). The warning's translations are machine-written and unreviewed.
- A webhook relay run that took longer than its five-minute claim could record a failure over another run's successful delivery, or send a delivery again; it now does neither (CRM-T343).
- New audit-chain hashes read `sha256:<hex>`, and new unsubscribe links name their format and key (CRM-T358). Earlier rows and links still verify. **A release before this one reports a chain break at the first new row, and refuses new links**, so check both after any rollback.
- `CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET_PREVIOUS` lets you replace the unsubscribe secret without breaking links already sent. Without it listed, they still break.
- `curve25519-dalek` 5.0.0 (tests), `sha2` and `pin-project-lite` are updated. RUSTSEC-2026-0620 stays reported against `curve25519-dalek` 4.1.3, which verifies sign-in tokens; the faulty AVX-512 code is only built by a nightly compiler, so a build of yours with one would include it (CRM-T361).
- **Run `cargo run -- task repair_erasures` after upgrading.** An erasure made before CRM-T362 left the name and person reference on a contact merged into the erased one through another merge. The task lists them and changes nothing; `cargo run -- task repair_erasures apply:yes` scrubs them, which **cannot be undone** (CRM-T377). **A person may have been told their data was erased when part of it was not.**
- The erasure audit row counts everything the erasure touched (CRM-R20): soft-deleted and lead-linked activities, and merged duplicates' leads, working-group seats and external links were scrubbed but not counted. It now also carries `email_suppressions_deleted` and `workflow_runs_deleted`. **Earlier audit rows under-count.**
- A nurture step whose sweep stopped part-way no longer stays `sending` for ever (CRM-R9). Stopped before the hand-off, it is sent on a later sweep; stopped at or after it, it is recorded failed, not sent again, and the enrolment moves on. Rows already stuck before this release count as the second kind.
- A campaign or nurture message is no longer sent to someone who withdraws consent while their address is being looked up (CRM-R9): eligibility is decided again after the lookup. A campaign send also no longer holds a database connection through the lookup.
- Merging a contact keeps its mailbox suppression: a hard bounce or complaint on the merged contact now stops mail to the survivor, and an unmerge lifts neither (CRM-R24). **Merges made before this release are not repaired.**
- Erasing a contact now reaches the contacts merged into it through an earlier merge (A into B, then B into C). Before, A kept its name, person reference and personal custom values (CRM-R24, CRM-R20). **Erasures made before this release are not repaired.**

### Changed

- Updated dependencies: `axa` 0.27.0, `authentication-verifier` 0.10.0, `axa-test` 0.18.0, `jsonschema` 0.66.1,
  `jiff` 1.1.1, `rustls` 0.23.49, `redis` 1.8.5, `aws-lc-rs` 1.20.0, `serde` 1.0.230, and
  `contact-relationship-management-matcher` 0.2.3 (`CRM-T419`). Removed two unfulfilled
  `#[expect(clippy::result_large_err)]` attributes in `src/mcp/mod.rs` after `http` 1.6.0.
- **Upgrade note:** production refuses to start with a `redis://` address that is not on this machine. Use `rediss://` or, on a network that encrypts its own traffic, set `CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_ALLOW_INSECURE=true` (CRM-T279).
- An account's lifetime value and a campaign funnel converted with `rate_basis=close_day` have `rate_day_zone`: the organization's zone, whose days decided each deal's rate day (CRM-R117, CRM-T383). It is `null` otherwise. No figure changes.
- The quota, team and territory attainment answers, the attribution answer and the knowledge-base deflection answer have `time_zone`: the organization's zone, whose days decide which period a deal closed in or a day's counts belong to (CRM-R117, CRM-T383). No figure changes.
- A `from` or `to` given as a date to `GET /api/insights/executive` and `GET /api/insights/sla-attainment` is that day for the caller: in the zone named in `CRM-Time-Zone`, else the organization's. It was the UTC day (CRM-R117, CRM-T383). An RFC 3339 instant is unchanged, and so is a date while both zones are UTC.
- `GET /api/insights/engagement` counts a touch in the organization's month, not UTC's, and its answer has `time_zone`, the zone the months are counted in (CRM-R117, CRM-T383). With the organization's zone left at UTC nothing changes; otherwise a touch near the start or end of a month can move to the neighbouring month.
- `axa` 0.25.0. Every TLS connection of the service, **the database included**, now uses `aws-lc-rs` and offers the post-quantum hybrid first (CRM-T357). The database server must offer it too. `ring` is still built, through the token libraries.
- A campaign send lost with its worker now waits as `needs_review` in the job queue table instead of being marked failed; run the campaign again to continue. Nothing in the service shows or clears the waiting job (CRM-T384). At start-up the queue adds `safe_to_repeat` on `axa_queue` and creates the append-only `axa_job_acts` table and triggers.
- `/api/workflows` is for admin and service callers only, reads and dry runs included (CRM-R40): a rule can reassign owners and change records without a per-record check. Before, write access could save one and anyone could read the list. **A client that managed workflows with write access now gets `403`.**
- With sign-in required, `POST /mcp` answers a caller with no valid token HTTP `401` before discovery or any tool, and writes no audit row for it (CRM-R30).
- The service's HTTP, SMTP and Redis connections use `rustls` with `aws-lc-rs`, and offer the post-quantum hybrid key exchange `X25519MLKEM768` first (CRM-R112); classical groups stay. The build now compiles `aws-lc-sys`.
- A stored value marked as sealed in a format the service does not know (`enc:v2:…`) is refused, not returned as plain text (CRM-R113).

## [0.4.0] — 2026-11-30

See the repository [CHANGELOG](../CHANGELOG.md#040--2026-11-30).

### Changed

- Erasing a contact scrubs the label (the display name) of stored outbox events about the contact, its merged duplicates and its leads to `[erased]`, counted as `event_labels_scrubbed` (CRM-T325). Events already handed to a broker are not reached.
- A published knowledge-base article's edit keeps the text it replaces (CRM-T313): a new append-only `article_versions` table, listed by `GET /api/articles/{pid}/versions`, oldest first. Old text is kept as long as its article; a shorter period is the owner's to decide.
- `GET /api/insights/sla-attainment?from=&to=` gives first-response and resolution attainment over a window (the trailing 30 days by default): the deadlines due in it, met, missed or not yet decided, the share met of those decided, and the list behind the figures, under each ticket's record-level read decision (CRM-T315).
- `POST /api/articles/{pid}/status` refuses an archive with no `reason` (`422`), and its audit row records the status before and after and the reason (CRM-T314). Before, it took no reason and wrote no snapshot. A client that archives must now send one.
- `GET /api/contacts/{pid}/subject-access` lists the handovers (`ticket_movements`, with their reasons) and the reopenings (`ticket_reopenings`) of the contact's tickets, each naming its ticket (CRM-T317).
- `GET /api/insights/stuck-tickets?days=` lists the open and pending tickets nothing has touched (a change, an activity or a handover) for that many days, longest idle first, under each ticket's record-level read decision (CRM-T317).
- A reopened ticket keeps each resolution it had (CRM-T317): a new append-only `ticket_reopenings` table, listed as `reopenings` with `reopen_count` on the ticket detail.
- `POST /api/tickets/{pid}/assign` hands a ticket to another person, or to no one, with a reason (CRM-T317). Each move, the wait-limit escalation's too, is kept in a new append-only `ticket_movements` table and listed as `movements` on the ticket detail (reasons masked with the title); the audit names the two assignees and the event is `ticket_reassigned`. Erasure scrubs the reasons of the contact's tickets (`ticket_movement_reasons_scrubbed`). Not done: a UI action.
- Start-up refuses a `CONTACT_RELATIONSHIP_MANAGEMENT_WPM_ORGANIZATION_REF` that is not an `organization:` URN, naming it among the unusable settings (RCA-IN-4); before, it counted as unset and the employment check answered `502`.
- Start-up refuses a `CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET` or `CONTACT_RELATIONSHIP_MANAGEMENT_WPM_WEBHOOK_SECRET` shorter than 32 bytes, and a `CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORMS` that is not JSON or holds a form that is not valid, naming each among the unusable settings (RCA-IN-4, the owner's decision of 2026-11-27). Before, the secret was ignored (its endpoint answered `404`), the list gave no forms, and a bad form was left out. A blank value is still unset.
- A ticket title or activity summary edit refuses the masked placeholder (`•••`) with a `422` (CRM-T321), so saving back what a masked read showed cannot overwrite the real text.
- `axa` 0.23.0 → 0.24.1 and `axa-test` 0.14.0 → 0.15.1, inside the publish cooldown at the owner's word. axa's changelog lists nothing a service calls as changed; no code change was needed.
- The executive pack's default window ends at the later of the database's and the service's clocks (CRM-T341): ending it on the database's alone could miss a ticket opened a moment before, whose `opened_at` is the service's.
- The ticket, contact, deal, activity, search and notification lists fill each page from rows the caller may see (CRM-T326), with `axa-cursor-pagination` 0.1.4's `CursorPage::fill`; before, a page could come back short, which said rows were hidden. One request reads at most ten pages' worth. Search now masks the title of a ticket read masked. `axa-cursor-pagination` 0.1.3 → 0.1.4 was taken inside the publish cooldown at the owner's word.
- Ticket counts leave out tickets the caller may not read (CRM-T321, the owner's decision): the SLA dashboard, the SLA register's workload, the member-account insight, and tickets opened in the executive pack and the knowledge-base deflection report. The `tickets_open` metric is unchanged.
- With enforcement on, a customer's emailed reply reopens its pending ticket again, and the SLA sweeps move tickets on their policy alone: the ticket record-level check added above had made the reply answer `401` and could have stopped a sweep part-way.
- `GET /api/insights/executive` refuses a `from` or `to` it cannot read, and a window that ends before it starts, with a `422` naming the field (CRM-T341); before, it answered with the default window or an empty one. With no `to` the window ends at the database's `now()`, the clock that stamped what it counts.
- The deals and tickets bundled in `GET /api/contacts/{pid}` each take their own record-level decision as well as the contact's (CRM-T321): one the caller may not read is left out, one read masked is masked.
- `GET /api/insights/sla` asks each late ticket's record-level read decision (CRM-T321): a denied ticket is left out of the breach list and a masked one shows no title. The workload counts are unchanged.
- `GET /api/activities` follows each activity's subject (CRM-T321): with enforcement on, activities whose subject the caller may not read are left out, and summaries are masked where the subject is read masked. Before, the feed returned every summary in full. `POST /api/activities`, `PUT /api/activities/{pid}` and `PUT /api/activities/{pid}/done` ask the subject's write decision. A masked contact read now masks its tickets' titles; it masked a `description` field that tickets do not have.
- Field-encryption keys that are set but cannot be loaded (an invalid `CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS`, or a `CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS_FILE` that cannot be read) now stop the start. Before, the service logged an error and stored the sealed columns as plaintext unless `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_FIELD_ENCRYPTION` was on. Unit-tested in `hardening`; no boot test runs with bad keys.
- Tickets have record-level access (CRM-T321): the policy can match `resource.owner`, `status`, `priority` and `channel` of a ticket on its detail, list, search, title edit, board reorder, status change and priority change. A denied read is omitted from lists and search; `mask` hides the title and activity summaries. Not done: boards, counts, reports, replies, activity creation and exports.
- Erasing a contact sets the free-text title of its tickets to `[erased]`, and the erasure audit row counts them as `ticket_titles_scrubbed` (CRM-T325). Not verified: ticket text beyond the title, and a backup restore.

## [0.3.0] — 2026-11-24

### Changed

- Licence: `CC-BY-SA-4.0` replaces `CC-BY-NC-SA-4.0` in the SPDX expression of every package, `LICENSE.md` and `LICENSES/` (2026-11-24, at the owner's request). Releases already published keep the expression they were published with.

### Added — outside calls limited to a declared list (CRM-T283)

- `CONTACT_RELATIONSHIP_MANAGEMENT_OUTBOUND_HOSTS` lists the outside hosts the service may call. With it, a start
  whose person, organization, worker or portfolio service, token keys, Keycloak or mail provider names another host
  is refused; a webhook to an undeclared host is refused when registered, and one made before the list is not sent
  (dead, and audited). `GET /api/operations/residency` (admin) shows the region, the list and each configured service.
  Without the setting nothing changes.

### Changed — axa 0.20.1 (CRM-T291)

- axa 0.20.0 → 0.20.1. Its one change is that axa's `mail` feature requires `axa-mail` 0.1.2 and so lettre 0.11.24;
  the service does not turn that feature on and already has lettre 0.11.24 (CRM-T287), so nothing changes in what it
  does. `axa-test` stays at 0.11.0.

### Changed — breaking: every setting is `CONTACT_RELATIONSHIP_MANAGEMENT_*` (CRM-T289)

- Each of the 101 settings named `CRM_<NAME>` is now `CONTACT_RELATIONSHIP_MANAGEMENT_<NAME>`, in the service,
  the UI, the scripts and CI; the rest of each name is unchanged (`CRM_REQUIRE_AUTH` is
  `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH`). **Old names are ignored**, with no fallback and no warning:
  rename every setting before upgrading. Production still refuses to start without authentication and a cursor
  secret, but an optional setting left under its old name (field encryption, mail mode, protected metrics and the
  rest) silently takes its default. Earlier entries in this file were rewritten to the new names.

### Added — a database belongs to one deployment (CRM-T282)

- `CONTACT_RELATIONSHIP_MANAGEMENT_DEPLOYMENT_ID` names the deployment. The first `start` with it writes it to a new one-row
  `deployment` table (migration `20261120000000`), which refuses any change or delete; every later
  `start` compares, and a different name, or none against a database that has one, stops the start.
  With neither, a start outside production goes ahead and logs a warning. **Breaking for operators:** production
  refuses to start without it (CRM-T294); set it before upgrading, and the first start claims the database.

### Changed — send-time consent evidence (CRM-T166)

- Campaign and nurture sends resolve the stored jurisdiction profile immediately before delivery and
  snapshot its code, regime, contributing row and basis (or blocked reason) in
  `email_deliveries.basis`. Simulated nurture touches now have delivery rows too, so the audit evidence
  is present in the demo path as well as a real sender. With no profile, the decision remains strict
  opt-in. Audience widening, profile administration and jurisdiction-specific message content remain
  unfinished and are recorded in `spec/tasks.md`.

## [0.2.0] — 2026-11-18

The first release on axa and sqlx in place of Loco and SeaORM (CRM-D23, CRM-D24), and the first
with the domain rules as their own crate, `contact-relationship-management-domain` 0.2.0, published
with it (CRM-D25). **Breaking for operators** since 0.1.5: the database URL is `DB_URL`; the probes
are `/_health/live`, `/_health/ready` and `/_health/startup`; production needs `CONTACT_RELATIONSHIP_MANAGEMENT_CURSOR_SECRET`;
`JWT_SECRET` and `CONTACT_RELATIONSHIP_MANAGEMENT_TRUST_FORWARDED_FOR` are gone; a Zstd request body is refused. Each entry
below says what it changes.

### Changed — one integration-test binary (CRM-T263)

- `tests/mod.rs` is `tests/main.rs`, and `command_line`, `keycloak_guard`, `outbox`, `rate_limit`,
  `router_order` and `smtp_live` are its modules (`autotests = false`, one `[[test]]` target named
  `main`). Their environment variables go through `tests/support/scoped_env.rs` and the outbox's
  transport through `scoped_auth`, which put them back when the test ends; the Keycloak and
  command-line tests are `#[serial]`. Run one with `cargo test --test main rate_limit -- --ignored`.

### Changed — jiff 1.0.0 (CRM-T265)

- `jiff` 1.0.0 in the service and the domain crate, from 0.2.43; `to_zoned` is `to_zoned_datetime`.
  The build no longer compiles `jiff` 0.2 beside axa's 1.0. No change in behaviour.

### Changed — axa 0.20.0 (CRM-T264)

- axa 0.20.0 and `axa-test` 0.11.0. axa's Zstd support is now its `zstd` feature, which the service
  leaves off: a `Content-Encoding: zstd` request body is a `415` problem
  (`router_order::a_zstd_request_body_is_refused_as_unsupported`), and an `Accept-Encoding` of `zstd`
  alone gets no compression. `zstd`, `zstd-safe` and `zstd-sys` leave the lockfile.

### Changed — axa 0.19.0 (CRM-T261)

- axa 0.19.0, `axa-test` 0.10.0 and `axa-postgres-job-queue` 0.6.0, with `jiff` 1.0.0 and
  `jiff-sqlx` 1.0.0 for the job queue. axa no longer turns on sqlx's `chrono` feature and its queue
  takes `jiff` times, so the service's release build has no `chrono`; it is in the tests only,
  through `axum-test`. `deny.toml`'s reason for ignoring RUSTSEC-2026-0543 says so. No code change
  and no change in behaviour: the service calls none of the queue's time APIs and does not use
  `axa-http-client`, whose certificates now come from the system's trust store (0.18).

### Changed — the domain crate (CRM-T260)

- `src/rules/`, `src/time.rs` and `src/time/` move to `contact-relationship-management-domain/`, a
  crate in this workspace, with `benches/rules.rs`; `search_docs::UNSPACED` and `is_unspaced` move to
  `rules::search`, and `search_docs` re-exports them. The service re-exports `rules` and `time`, so
  paths are unchanged. The sqlx encoding of `Timestamp` and `Date` is the domain crate's `postgres`
  feature. The host-clock census reads both crates.

### Changed — mutation testing (CRM-T259)

- The `mutants` profile builds without debug information. `retry_delay_seconds` drops an index cap
  that could never apply, and `is_local_name` the `localhost` case the no-dot rule already covered.
  New tests: every range `is_public_ip` refuses has its edges tested from both sides, including NAT64;
  a public IPv6 literal, the longest address, and a user name or password alone in `check_target`;
  exactly `MAX_PATTERNS` patterns, and digits and underscores in a pattern; the longest email a form
  takes.

### Changed — dates and times on jiff (CRM-T258)

- `chrono` and `chrono-tz` are replaced by `jiff` 0.2.43, with its time-zone database built in, as the
  image has none. `src/time.rs` holds `Timestamp` and `Date`, which read and write Postgres's
  `timestamptz` and `date` themselves (sqlx has no `jiff` support), and `sqlx.toml` maps those
  columns to them. They serialize as `chrono` did, and `src/time/chrono_text.rs` reads text as
  `chrono` read it, so requests and responses are unchanged; the OpenAPI document is byte-identical.
- Differences: a timestamp a client sends with an offset is held as UTC, so one echoed back before
  it is stored comes back with `Z`; a leap second (`:60`) is read as `:59`; years beyond 9999
  either side are refused; `as_second` rounds toward zero, where `chrono` rounded down, which differs
  only before 1970.
- `RUSTSEC-2026-0543` (chrono unmaintained) is ignored in `deny.toml`: chrono is still built for
  axa's job queue (`croner`) and its sqlx feature. `chrono-tz` is gone from the tree.

### Changed — axa 0.17.0 (CRM-T254)

- axa 0.17.0, `axa-test` 0.8.0, `axa-postgres-job-queue` 0.5.1, `axa-postgres-sqlx` 0.2.1 and
  `axa-request-rate-limit` 0.3.3; `ppp` 2.3.0 comes with axa's PROXY protocol support, which is
  off unless `PROXY_PROTOCOL_FROM` is set.
- A mounted path with a trailing slash, such as `/api/contacts/`, is a `308` to the path without
  it, keeping the query, and runs no handler. It was a `404`. A path with nothing mounted is still
  a `404`.
- `contact-relationship-management health [--ready] [--port PORT]` asks the server on this
  machine for `/_health/live`, or `/_health/ready`, and exits non-zero unless it answers `2xx` in
  five seconds. It connects to no database.
- The Postgres job queue listens for new jobs (`LISTEN`/`NOTIFY`, a trigger added when the service
  starts), so an idle worker starts a job at once; retries are spread at random over the upper half
  of their backoff; a job whose heartbeat fails stops before another worker may take it; and a job
  still running at the shutdown time limit is stopped.

### Fixed — a close on the database's clock (CRM-T248)

- A stage move's `stage_moved_at` and a close's `closed_at` are the database's `now()`, the clock
  that stamps sends, provider events and leads, where they were the service's estimate of it. A
  click a few milliseconds before a close could be counted after it, and so not credited.

### Changed — axa 0.15.0 (CRM-T247)

- axa 0.15.0, `axa-test` 0.6.0 and `axa-postgres-job-queue` 0.4.0. The job queue's tables gain a
  `unique_key` column, an index and a `cron` column, added when the service starts. No change in
  behaviour.

### Changed — axa 0.14.0 (CRM-T244)

- axa 0.14.0, `axa-test` 0.5.0, `axa-postgres-job-queue` 0.3.0 and `axa-cursor-pagination` 0.1.2.
  The job queue's table gains a nullable `tenant` column, added when the service starts. No change
  in behaviour.

### Fixed — segment evaluation in four queries (CRM-T243)

- A segment preview or a campaign's audience read each contact's account tier, tags, employment
  and consent with a query per contact. They are now read in one query each for all contacts. With
  about 1,300 contacts a preview went from 0.35–0.44 s to 6 ms, and at 20 previews a second none
  is refused (88% were `503` when the pool ran out). No change in which contacts match.

### Added — benchmarks of the rules (CRM-T242)

- `benches/rules.rs` (criterion 0.8.2, a dev dependency): scoring, segments, the forecast, the
  audit chain, imports, attribution, currency conversion, reports and search. `cargo bench --bench
  rules`; results in `BENCHMARKS.md`. Nothing in the service changed.

### Changed — matcher 0.2.1 (CRM-T241)

- The service depends on `contact-relationship-management-matcher` 0.2.1, which declares Rust 1.98, so
  the service builds on its own declared minimum. No change in behaviour.

### Changed — axa 0.13.0 (CRM-T237)

- axa 0.13.0, `axa-test` 0.4.0, `axa-postgres-sqlx` 0.2.0 and `axa-redis-cache` 0.2.0.
- **Behaviour from axa:** a write a browser sends from another site is `403`
  (`cross_site_write_refused`, or `origin_mismatch` when an `Origin` is not the request's host
  and there is no `Sec-Fetch-Site`), unless its origin is in `CORS_ALLOWED_ORIGINS`. The service
  leaves `/mcp` and each configured web form (`/forms/{slug}`) to their own origin lists, read
  when it starts. A post to a slug that is not a form, from another site, is now that `403`
  rather than `404`.
- Also from axa: a compressed request body is decoded before the handler; a rejected JSON
  body's `422` names a JSON Pointer; connections carry `application_name`; `DB_URL` may come
  from `DB_URL_FILE`, and setting both stops the boot.

### Changed — axa 0.12.1 (CRM-T235)

- axa 0.12.1 and `axa-test` 0.3.0. axa's database feature is now `postgres-sqlx`, the new name
  for `sqlx`, and `axa-sqlx` is `axa-postgres-sqlx` at the same version (0.1.3). Nothing a
  caller sees changes.

### Removed — SeaORM (CRM-T232, CRM-D24)

- axa's feature is `sqlx` in place of `sea-orm`, so `AppContext::db` is the `PgPool`; `db::pool`
  returns it.
- Removed: the `sea-orm` and `sea-query-sqlx` dependencies, and the `migration` crate with the
  59 `SeaORM` migrations the baseline stands for. `search_docs` moved into the service.
- `sqlx` names its TLS backend (`tls-rustls-ring-webpki`, the one in use), which `SeaORM` used to
  turn on.
- A database the `SeaORM` migrations built is still recognised by its `seaql_migrations` table and
  takes the baseline as applied.

### Fixed — the image listens on 1241

- `Containerfile` set `PORT=5150` and `EXPOSE 5150`, left over from the move to 1241. The image
  now listens on 1241, so `podman compose up` answers at `http://localhost:1241` again.

### Changed — the entities as plain structs (CRM-T231, CRM-D24)

- `models/_entities/` holds plain row structs; `DeriveEntityModel`, the relations, the
  `ActiveModelBehavior` impls and the `Entity` prelude are removed.
- Removed: `models::live` (`find_live`) and `EncryptedText`'s `SeaORM` impls.

### Changed — the database tests' SQL on sqlx (CRM-T230, CRM-D24)

- 39 request-test files send their set-up and check SQL through `sqlx` on `db::pool` in place of
  `SeaORM`'s `ConnectionTrait`. No assertion changes.

### Changed — sqlx migrator and one baseline (CRM-T229, CRM-D24)

- `migrations/20261110000000_baseline.sql` and `src/schema.rs` (`migrate`, `reset`, `status`)
  replace `migration::Migrator` at start-up, in `db migrate`, `db reset`, `db status` and the
  test boot. A `seaql_migrations` listing all 59 adopts the baseline through `Migrator::skip`.
- `db down` is refused; `db truncate` empties the same tables without `truncate_table`.
- `_sqlx_migrations` replaces `seaql_migrations` in the personal-data inventory.

### Changed — last helpers on sqlx; `db::Bridge` removed (CRM-T216, CRM-D24)

- `employments`, the tag, attachment and custom-field helpers, templates, `put_team`,
  `subject_attrs`, `rates_involving`, `audit_logs`, `event_outbox`, the insight-audit middleware,
  the MCP audit and `task seed` on `sqlx`.
- Removed: `db::Bridge`, `Audit::record`, `Audit::record_read`, `streaming::emit_on`,
  `Page::apply` and the `records::find_*` finders.
- The seed runs in one transaction; `seed.rs` joins the sealed-writer census.

### Changed — workflow engine and consents on sqlx (CRM-T215, CRM-D24)

- `workflows`, `consents`, `consent_profiles`, `nurture::enrol_in`, the organization's readers
  and `quotas::standings` on `sqlx`; the engine takes a `PgConnection`, the readers any executor.
- The attainment read binds the organization's zone.

### Changed — sales and workflow rules on sqlx (CRM-T214, CRM-D24)

- `controllers::sales` and `controllers::workflows` on `query!`; `capture_lead` and
  `closed_counts` take `sqlx` handles.
- `sales.rs` seals a converted lead's contact channel; the census lists it.

### Changed — merge, unmerge and privacy on sqlx (CRM-T213, CRM-D24)

- `controllers::merge`, `unmerge` and `privacy` in `sqlx` transactions. The moves, the filled
  fields and the retention loops stay built from their constant lists, reviewed by hand.
- Erasure binds the pid in its thirteen statements and locks the contact first.
- Found: the subject-access export omits `email_deliveries.basis` (not in the `Model`).

### Changed — relationships and engagement on sqlx (CRM-T212, CRM-D24)

- `controllers::relationships` and `engagement` on `query!`; edits re-read the row `FOR UPDATE`.
- Engagement writes and their audit rows share one transaction.
- `relationships.rs` seals a contact's channel and an activity's summary; the census lists it.

### Changed — marketing on sqlx (CRM-T211, CRM-D24)

- `controllers::marketing::{consent, segment, campaign, nurture}`, `models::deliveries` and
  `link_tokens` on `query!`; `apply_consent_in` takes a `PgConnection`.
- A run's closing update writes the engagement counters only from the simulated sender.
- Campaign and nurture touch activities seal their summary; the census lists both files.

### Changed — imports and bridges on sqlx (CRM-T210, CRM-D24)

- `controllers::lead_imports`, `record_imports` and `bridges` in `sqlx` transactions; lead capture,
  the employment helpers and `put_team` run in them through `db::Bridge`.
- A record import's undo is one checked statement per table.
- `record_imports.rs` seals an imported contact's channel; the census lists it.

### Changed — web forms and public consent pages on sqlx (CRM-T209, CRM-D24)

- `controllers::forms` and `marketing::public` in `sqlx` transactions; the shared consent,
  token, delivery, lead and nurture helpers run in them through `db::Bridge`.
- `workflows::fire` and `run_one` take any `ConnectionTrait`; the run's savepoint is SQL.
- `capture_lead`, `apply_consent_in` and `enrol_in` take any `ConnectionTrait`.
- `forms.rs` seals a new contact's channel through `EncryptedText`; the census lists it.

### Changed — support, board and external links on sqlx (CRM-T208, CRM-D24)

- `controllers::support`, `board` and `external_links` on `query!`/`query_as!`; `calendars::load`
  and `exists` take any executor. `models::rows` gains by-pid, column and locked finders.
- Status, priority, article and activity changes re-read the row `FOR UPDATE` in their transaction.
- `models::DateTimeWithTimeZone`, so `sqlx` code names no `SeaORM` type.
- `board.rs` writes `activities.summary` through `EncryptedText`; the sealed-writer census lists it.
- `.sqlx/` gains 50 entries.

### Changed — axa 0.11.0 (CRM-T228, CRM-D23)

- axa 0.11.0 and `axa-test` 0.2.0. **Breaking:** the database URL is read from `DB_URL`; the
  probes are `/_health/live`, `/_health/ready` and `/_health/startup`, and the old three are gone
  (`401` with sign-in on, `404` without). All three probes are public and exempt from the abuse guard (`auth::HEALTH_PATHS`).
- The MCP endpoint's inner router takes axum's `DefaultBodyLimit`, as `body_limit` now wraps one
  route.
- Nothing under `/api/` is compressed any more: axa skips `no-store` responses, and
  `middleware::no_store` marks every one, errors included.
- `scripts/ci-check.sh test-db` sets `DB_URL` and `DATABASE_URL`, which sqlx's macros read.
- From axa: an unavailable database answers `503` with `Retry-After`; responses carry
  `cross-origin-opener-policy`, `cross-origin-resource-policy` and `permissions-policy`.

### Changed — insights, dashboards, attribution and kb on sqlx (CRM-T207, CRM-D24)

- `models::rows`: sixteen `query_as!` finders into the entities' `Model`s, soft-deleted rows left
  out. The insight rollups, dashboards, attribution and the knowledge base run on `query!`; the
  organization's zone is bound by name, and the visit counter is one statement per count.
  `Audit::record_read_on` takes the pool.
- Fixed: `GET /api/attribution` named a soft-deleted campaign; it is `(deleted campaign)`.
- `.sqlx/` gains 39 entries.

### Changed — `cargo audit` ignores RUSTSEC-2026-0459 (CRM-T227, CRM-T34)

- New `.cargo/audit.toml` ignores the advisory against `libsqlite3-sys` 0.37.0, locked through
  `sqlx-sqlite` 0.9.0 and not built. Remove it when sqlx raises its cap below 0.38.

### Changed — axa 0.10.0 (CRM-T226, CRM-D23)

- `axa` 0.10.0, taking in 0.8.0 to 0.9.1. The `testing` feature became the `axa-test` 0.1.0
  dev-dependency: tests use `axa_test::prelude` and `axa_test::TestServer`. The renamed axa crates
  keep every feature and `axa::` path, so no source outside the tests changes. The job queue
  (`axa-postgres-job-queue` 0.2.0) adds `axa_job_acts`, which `Queue::connect` creates.

### Changed — the hand-written SQL on sqlx (CRM-T206, CRM-D24)

- `quotas`, `custom_fields`, `attachments`, `break_glass`, `webhooks` and `notifications` (routes,
  relay and sweep), `rotate_field_keys` and the `app.rs` sweeps run on `sqlx::query!` in `sqlx`
  transactions. `webhooks::run`, `notifications::sweep`, `rotate_field_keys::rotate` and
  `break_glass::refresh` take the `PgPool`. `PUT /api/{records}/{pid}/custom-fields` reads its
  answer inside the transaction, so a failure there rolls the write and its audit row back.
  `.sqlx/` gains 66 entries.

### Changed — minimum Rust 1.97 (CRM-T225)

- `rust-version` is 1.97 here and in `migration`. The published matcher 0.2.0 still declares
  1.99, so a 1.97 build of the service waits on its next release.

### Changed — nine controllers on sqlx (CRM-T205, CRM-D24)

- The routes of `views`, `reports`, `templates`, `calendars`, `teams`, `territories`, `fx_rates`,
  `tags` and `search` run on `sqlx::query!` in `sqlx` transactions, auditing through
  `Audit::record_on`. Helpers other modules call in `SeaORM` transactions stay on
  `ConnectionTrait`; `PUT /api/quotas/teams` reaches `put_team` through `db::Bridge`. `.sqlx/`
  gains 49 entries.

### Added — lockout by client address (CRM-T224)

- `LOCKOUT_CLIENT_ADDRESS_AFTER_COUNT=N` layers `axa::ratelimit::lock_out_failures` outside the
  abuse guard: after N `401`s from one address within `CONTACT_RELATIONSHIP_MANAGEMENT_AUTH_FAIL_WINDOW_SECS`, the address
  answers `429` with `Retry-After` until the window ends, signed in or not. Unset or `0` is off; a
  value that is not a whole number stops the start. It counts by address and per process, unlike
  `CONTACT_RELATIONSHIP_MANAGEMENT_AUTH_FAIL_LIMIT`.

### Fixed — one clock for records (CRM-T221)

- Record times follow the database's clock. `clock::now()` is the host's clock moved by the gap
  to the database's, measured at start and every minute, in the server and the worker; a gap over
  a second is logged. Before, the service stamped with the host's clock while the database stamped
  `created_at` and compared with `now()` on its own, so a gap between them moved reminders and
  deadlines.
- Signed webhook and bridge timestamps are still checked against the host's clock. A census test
  in `clock.rs` holds the list.

### Changed — signed list cursors (CRM-T223, CRM-D23)

- **Breaking for operators:** production refuses to start without `CONTACT_RELATIONSHIP_MANAGEMENT_CURSOR_SECRET`, 32 bytes
  or more and the same on every replica.
- A list's `cursor` is `axa::cursor_pagination`'s, signed over its position, path and filters. A
  made-up, edited or moved cursor, and every cursor handed out before this change, is `422`.
- A `limit` that is not a number or is given twice is `422`, not `400`.
- `PageParams` and `Page::window` are gone; `Page::new` reads the request's URI.

### Changed — axa 0.7.0 (CRM-T222, CRM-D23)

- A write that breaks a check or not-null constraint answers `422`, not `500` (axa 0.6.2).
- axa's stack answers `304` to an `If-None-Match` holding the answer's `ETag`, including a list of
  tags or `*`; with origins listed, CORS exposes `etag`.
- A client that stops reading a response is dropped after `SEND_STALL_TIMEOUT_SECONDS` (60).
- The paging helpers are `axa::offset_pagination` (feature `offset-pagination`).
- A job whose run lost its claim waits in `needs_review`; `Queue::connect` adds the new queue columns
  and `axa_schedule`.

### Changed — axa's extractors, rate limiter and paging helpers (CRM-T219, CRM-D23)

- Handlers take `axa::extract::{Path, Query}`; a refusal is a `400` with a generic `detail`, not
  axum's text, which quoted the value. A census test in `controllers/mod.rs` holds this.
- `json.rs` keeps naming the member, and drops the value serde quoted. An unknown message shape
  becomes "is not valid".
- The abuse guard, web forms and public knowledge base count with `axa::ratelimit::Limiter`, keyed
  as before; Redis is still the shared count. `rules::forms::Counter` and `rate_limit::Window` are
  gone, and `rate_limit::Settable` is a limit whose number is a setting. On a lockout the
  `RateLimit-*` headers describe the lockout's limit.
- `Page::bounds` is `axa::pagination`'s, `db::bound` is gone, and the article searches use
  `escape_like`. The cursor, `Link` and no total stay.

### Changed — axa 0.6.1 (CRM-T218, CRM-D23)

axa 0.6 answers every error itself as a problem with `code` and `detail`, where it sent `error` and
`description`. `problem_mw` now reads both shapes, so a controller's message still reaches the
client, and adds `code` to every document; `error` and `description` stay. Client-visible:

- A violated unique or foreign key constraint answers `409` with a generic `detail`, not `500`.
- A timeout's `408` and a panic's `500` are axa's problem documents, with the request id and the
  security and CORS headers. They carry `code`, not `error`, `description`, `instance` or
  `Cache-Control: no-store`.
- An idle connection is kept for `KEEP_ALIVE_TIMEOUT_SECONDS`, 75 by default, rather than the
  header limit. A load balancer keeping idle connections longer needs a higher value.
- `task seed` is development-only: axa refuses it in production.

### Changed — the shared parts of the sqlx move (CRM-T204, CRM-D24)

`GET` and `PUT /api/settings/organization` run on `sqlx`, with no change to what a client sees.
A moved handler writes audit rows with `Audit::record_on` and events with `streaming::emit_in`, and
binds `EncryptedText` to write `contacts.preferred_channel` or `activities.summary`. `db::Bridge`
lets it call a `SeaORM` helper on its own transaction, unless that helper opens a transaction or a
savepoint. `db.rs` has census tests for `deleted_at` and for who writes a sealed column in SQL.

### Fixed — the middleware order and a forgeable rate-limit key (CRM-T217)

`App::router` now builds the routes, then `after_routes`, then `axa::middleware::apply`. Refusals
from the service's own layers carry the request id, the security headers and CORS, a preflight
reaches the CORS layer before the abuse guard, and `problem_mw` reads plain bodies: with
compression on it used to send gzip as text, under `Content-Encoding: gzip`. A `408` and the `500`
for a panic now come from axa, outside `problem_mw`, so they are not problem documents.

**`CONTACT_RELATIONSHIP_MANAGEMENT_TRUST_FORWARDED_FOR` is gone; behind a proxy, set `TRUSTED_PROXIES`.** The abuse guard, the
web forms and the public knowledge base count by the address axa resolves, walking
`X-Forwarded-For` from the right. A token counts only once verified, by its subject. A start with
the old setting logs a warning.

### Changed — sqlx begins (CRM-T203, CRM-D24)

Idempotency keys are stored through `sqlx::query!`, on SeaORM's pool, with no change to what a
client sees. A build reads `.sqlx/`. After changing a query or the schema, run
`cargo sqlx prepare -- --features keycloak` against a migrated database and commit the result;
`scripts/ci-check.sh test-db` fails if they differ. It needs `sqlx-cli` 0.9.0 with `sqlx-toml`.

### Changed — problem documents through axa-problem (CRM-T202)

`src/problem.rs` builds `axa::problem::Problem`. The documents hold the same members, and the
service keeps its `urn:crm:problem:` types and its `error` and `description` members.

### Changed — axa 0.5 (CRM-T201)

**`db down` is now refused in production**, with `db reset` and `db truncate`, so undo a
migration there by restoring a backup. In development and test the three commands need
`AXA_DESTROY_DATA=true`, and `scripts/migrate-*.sh` set it for their throwaway databases. A
client that connects and sends nothing is now dropped after `HEADER_READ_TIMEOUT_SECONDS`.
The server speaks HTTP/1 only, and holds at most `MAX_CONNECTIONS` connections, 10,000 by
default, so `h2` leaves the lockfile.

### Changed — axa 0.4 (CRM-T200)

**Production now refuses a `DATABASE_URL` that could go in the clear.** Set `sslmode` to
`require`, `verify-ca` or `verify-full`, or `DB_ALLOW_INSECURE=true` on a network that
encrypts its own traffic. A loopback address or a socket is exempt. `DB_CONNECT_TIMEOUT` is
now 5 seconds and `DB_IDLE_TIMEOUT` 10 minutes, up from 500 ms each. A client stalling in its
headers is dropped after `HEADER_READ_TIMEOUT_SECONDS`, 30 by default. `--help` and
`--version` now describe this service, not axa.

### Changed — Loco replaced with axa (CRM-T199, CRM-D23)

`config/*.yaml` is gone: settings come from the environment, with defaults in `src/app.rs`.
`APP_ENV` replaces `LOCO_ENV`. The API does not change. Requests have a 60-second limit in
production, and `db reset` and `db truncate` refuse there.

### Fixed — webhook subscriptions and the application clock (CRM-T198)

`POST /api/webhook-subscriptions` stamps `created_at` from the application, the clock that stamps `occurred_at` on an
event. The relay compares the two, so a database clock ahead of the application's could skip an event sent just after
subscribing. The API does not change.

### Added — the consent-profile tables and columns (CRM-T166 step c, CRM-D21)

Migration `000059`: `consent_jurisdictions` (code, layer, parent, name); `consent_profile_rows` (code, key, JSON value, `effective_from`/`effective_to`, source, `checked_on`, status `read`/`unverified`/`example`, who recorded it; append-only, a trigger refuses an update or a delete; `id` is the recording order); `consent_profile_acknowledgements` (code, `through_id`, who and when; append-only); `consent_purposes` (key, position, names and descriptions per locale, `active`, `soft_opt_in_eligible`), seeded with today's four purposes at the positions signed links already name them by; `channel` on `contact_consents` (now keyed by contact, purpose and channel) and on `consent_events`, every existing row `email`; `consent_jurisdiction` on contacts, campaigns and nurture sequences; `sender_name`, `postal_address` and `contact_link` on `organization_settings`; `basis` on `email_deliveries`. The entities of contacts, campaigns, nurture sequences and consent events carry the new columns (so the OpenAPI document and the UI's `schema.d.ts` do); the consent reads and writes name the `email` channel. The personal-data inventory lists the four new tables. **Not done or verified:** nothing reads the new tables or columns yet: every send still checks only `granted`; the migration's `down` was not run; no request test of the new columns beyond the whole suite passing (223 request tests against a throwaway PostgreSQL database).

### Added — the pure consent-regime core (CRM-T166 step b, CRM-D21)

`rules::consent_regime` (DB-free, clock-free), a copy of the workforce planning service's `rules::jurisdiction` (WPM-D144) adapted to the CRM's keys: jurisdiction codes, layers and chains; the parameter registry (`consent.regime.<channel>`, `consent.soft_opt_in.window_days.<channel>`, `consent.implied.expiry_days.<inquiry|won_deal>`, `message.sender_identification`, `message.postal_address`, `message.advertising_label`) with a combination rule per key (`strictest` for regimes and requirements, `strictest_max` for windows and expiries, `most_specific` for the label); dated, append-only rows with a status; `resolve`; `rules_for` (a channel's regime, window and expiries, where an `example` or `unverified` row loosens only when an acknowledgement covers it, and an unacknowledged row can only tighten); `message_rules`; `basis` (granted, soft opt-in, implied with the evidence and its expiry, opt-out, or the reason it is blocked; `pending` treated as `never` under soft opt-in and implied); the `XA`, `XB` and `XB-01` example profiles. 14 unit tests, including the invariant that with no profile every state's answer equals today's. **Not done:** nothing calls it yet (no table, send path, API or UI); the registry is not checked against the spec's table by a test; no law was read.

### Added — whose each retention default is; the access export names whose right it serves (CRM-T165, CRM-D19)

`rules::privacy::RETENTION_DEFAULTS` (with `DefaultFrom`, the shape of the workforce planning service's `default_from`, WPM-T384): `CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS`, `CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS` and `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS` with their defaults (365, 30, 730), floors (30, 7, 400) and `default_from` (`regime: null`, a `reference`, `status: starting_point`). `GET /api/retention` answers `horizon_basis` (setting, days in force, `set`, default, floor, `default_from`); its `derivation` says no default is any jurisdiction's. The OpenAPI summary of `GET /api/contacts/{pid}/subject-access` names the contact's right of access under the data-protection law that applies to the deployer (GDPR Art. 15 as an example), not "GDPR subject-access export". Tests: two unit tests (the table equals the horizon constants; the served summary, and no summary starting with one law's name) and the privacy request test reading `horizon_basis`. **Not done:** the sweep's answer has no `horizon_basis`; the horizons are still one value per deployment, not per jurisdiction.

### Added — the stalled-deal flag (CRM-T183, CRM-R4, CRM-D20)

The pure `rules::stalled` (`days`, `last_touch`, `is_stalled`). Migration `000058`: `deals.stage_moved_at` (filled from the newest `deal_stage_changed`, `deal_won`, `deal_lost` or `deal_reopened` audit row, else `created_at`, without moving `updated_at`) and `organization_settings.stalled_after_days` (1 to 365, default 14). `POST /api/deals/{pid}/stage` and `/reopen` set `stage_moved_at`. `GET /api/deals` answers `ListedDeal` (the deal plus `stalled` and `last_touched_at`; the last live activity on each deal that has happened, in one grouped query). `GET`/`PUT /api/settings/organization` carry `stalled_after_days` (a `PUT` without it keeps it; audited). Tests: 3 unit, 1 migration unit, request test `a_deal_with_no_move_or_activity_for_n_days_is_stalled`. **Not done or verified:** activities on the deal's contact or account do not count; the contact bundle and the stage-move answer carry no flag; the stale-deals insight still reads the audit log; the seed has no stalled deal; migration `000058` not timed on a large table; not run with the UI against a live service.

### Changed — matcher 0.2.0 (CRM-T87, CRM-T169, CRM-T170)

`contact-relationship-management-matcher` `0.1.2` → `0.2.0` from crates.io; `Cargo.lock` updated (cargo also moved eight Windows-only `windows-sys` dependency lines from 0.59.0 to 0.61.2, both already in the lock). The breaking changes (`#[non_exhaustive]` on `Field`, `Outcome`, `Verdict`, `MatchResult` and `FieldScore`; `ConfigError` an enum) needed no code change: the service compares a `Verdict` with `==` and never matches any of them exhaustively, and never names `ConfigError`. The duplicate check, the import duplicate hints and relationships now use the matcher's per-language words and its phone rules. **Not done or verified:** no release; not run against a live service with the UI.

### Changed — the web form's `422`, `403`, `429` and `503` in the request's language (CRM-T182, CRM-R31)

`rules::public_text::Text` gains `form_invalid_title`, `form_name_invalid`, `form_email_invalid`, `form_refused_title`, `form_refused`, `form_busy_title`, `form_busy`, `form_unavailable_title` and `form_unavailable` (eight languages, machine drafts but English). `controllers::forms` chooses the language before the origin check (`language_of`) and answers every refusal in it through `in_language` and `refusal`, with `Content-Language` and `Vary: Accept-Language`; the `error` codes stay `validation`, `forbidden`, `too_many_requests` and `unavailable`. `problem::Title` lets a response set the problem document's `title`. The preflight's `403` follows `Accept-Language`. OpenAPI's `/forms/{slug}` description updated. Request test `the_form_s_refusals_are_in_the_language_of_the_request`. **Not done or verified:** the translations are unreviewed; a body the JSON reader refuses is answered in English before the form sees it; the `404` of an unknown form has no text; no browser check.

### Fixed — the days deals close on are the organization's (CRM-T181, CRM-R48, CRM-R70, CRM-R83, CRM-R85, CRM-R86)

`rules::periods` gains `day_of` and `local_day`. `deals.closed_at` (a `TIMESTAMPTZ`) was taken as a day by its UTC date (`date_naive()`, `closed_at::date`); its day in the organization's zone now decides the close-day rate in `GET /api/accounts/{pid}/clv`, `GET /api/campaigns/{pid}/funnel`, `GET /api/attribution` and `POST /api/reports/run` (`rate_basis=close_day`), attribution's `from`/`to`, `quotas::credited_deals` (quota and team attainment) and territory attainment's `from`/`to`. Unit test `an_event_s_day_is_the_organization_s`; request test `a_deal_closes_on_the_organization_s_day` (at `Pacific/Kiritimati`). **Not done or verified:** no request test of quota or team attainment in a zone; the win-loss insight's window and the CLV look-ahead's history years are elapsed-time windows and were not changed; `expected_close` is a stored date and is unchanged; not run with the UI against a live service.

### Changed — the web form's confirmation mail and answer in the request's language (CRM-T180, CRM-R29, CRM-R31)

`rules::public_text::Text` gains `mail_subject`, `mail_body` and `form_received` (eight languages, machine drafts but English) and `confirmation_mail`; `controllers::forms` takes an optional `language`, negotiates it with `Accept-Language` (`language_of`), sends the confirmation in that language with `?lang=` on its link, and answers `202` in it with `Content-Language` and `Vary: Accept-Language`. `controllers::marketing::purpose_label` is removed. OpenAPI: `/forms/{slug}` documents `language`. Request test `the_confirmation_mail_is_in_the_language_of_the_request_that_asked_for_it`. **Not done or verified:** the translations are unreviewed; the form's error answers stay English; no preference mail is sent and the unsubscribe links of campaign and nurture mail do not name the template's language; not sent through a real provider.

### Fixed — the remaining "today"s in the organization's or the caller's zone (CRM-T179, CRM-R48, CRM-R94)

`controllers::organization::caller_today` now decides `GET /api/insights/followups`, `pipeline-hygiene` and `memberships`; `middleware::insight_cache::insight_key` takes the `CRM-Time-Zone` header. `organization_today` decides `kb_daily.day` (was `CURRENT_DATE`), the `kb-deflection` window (its ticket count by `opened_at` in the organization's zone, was `opened_at::date`), a campaign funnel's `rate_date` when nothing is converted, a workflow `create_task`'s `due_on`, the employment check's `since` (CRM's own record day; WPM-R208's answer has no date), attribution's unshown placeholder day and the seed's rate day. Request test `the_other_todays_follow_the_organization_or_the_caller`. **Not done or verified:** stored `kb_daily` days are not moved; deal close days (close-day rates, attribution's `from`/`to`) stay UTC dates; no request test of the memberships window or the employment check in a zone; not run with the UI against a live service.

### Added — the organization's calendar: time zone, fiscal year, "today" and report periods (CRM-T171, CRM-R5, CRM-R48)

`rules::periods` (pure); migration `000057_organization_settings`; `controllers::organization` with `GET`/`PUT /api/settings/organization` (the `PUT` admin-only in `auth::policy`, audited), `periods`, `caller_today` (the `CRM-Time-Zone` header, else the organization's zone) and `organization_today`. Attainment (quota, team, territory) and import date checks use the caller's today; the forecast snapshot and `fx_rates::convert_sums` the organization's. `rules::reports::plan_in` resolves `@month`, `@fiscal_quarter` and `@fiscal_year` fields in the organization's zone and fiscal year, adds `*_fiscal_quarter` and `*_fiscal_year` to every kind, and reads `from`/`to` as the zone's days; `ReportResult` carries `time_zone` and `fiscal_year_start_month`. Tests: 7 unit, 1 policy, 1 request test. **Not done:** the KB, attribution, WPM bridge, campaign and workflow "today"s still read UTC; no week groups.

### Changed — the public consent pages in the reader's language; their error pages stay HTML (CRM-T175, CRM-R29)

`rules::public_text` (pure) holds the confirmation, preference and unsubscribe pages' words in the UI's eight languages (machine drafts but English) and `negotiate`, which picks the address's `?lang=`, else the best `Accept-Language` range by `q` weight, else English. Every public page carries `<html lang dir>` (Arabic `rtl`), `Content-Language`, `Vary: Accept-Language`, links to itself in the other seven languages (each named in its own), and forms that keep `?lang=`. `purpose_label` (the web form's answer) is the English words from the same table. **Fixed on the way:** the problem-document middleware turned the public pages' `404`, `422` and `500` HTML into JSON, so a person with an expired link read a problem document; a response marked `problem::PublicPage` (set by `public_page`) now passes through, while every other error, the router's own HTML 404 among them, is still a problem document. Tests: 4 unit tests of `public_text`, and the request test `the_public_pages_are_in_the_reader_s_language` (German by weight, Arabic right to left by `?lang=`, a Chinese answer to the button, English for Korean, Welsh on the unsubscribe page, French preferences keeping `?lang=`). **Not done:** the contact's language is not stored (on purpose; the reasons are in CRM-R29); the confirmation and preference mails and the web form's own answer are still English; languages beyond the eight fall back to English; the drafts are unreviewed.

### Changed — template fallbacks in the template's language; `given_name` never guessed; import columns in eight languages (CRM-T169, CRM-R36, CRM-R38, CRM-R34, CRM-R43)

`rules::templates`: `first_word` is gone and `given_name` fills from the stored given name only; `Token` loses its English `fallback` for `FALLBACKS` (the UI's eight languages), `fallbacks_in`, `built_in_fallback`, `language` (the BCP 47 shape) and `UNNAMED_LANGUAGE` (`en`); `check` takes the template's language and asks for the template's own fallback for each token used when the language has none built in; `Fill` carries the language. Templates take and return `language` (migration `000056_template_language`, `VARCHAR(35) NULL`); `GET /api/email-templates/tokens?language=`. `rules::column_names` holds the import header names per field in eight languages; `rules::imports::suggest` and `rules::record_imports::suggest_*` use it. Tests: 7 unit, 1 new request test, 2 request tests changed (a contact without a given name now gets the fallback). OpenAPI updated. **Not done:** no check of the drafts by speakers; a template has one language, not one per recipient; the language is not checked against a registry of real languages, only its shape.

### Fixed — search in every script (CRM-T170, CRM-R33)

`rules::search::words` keeps combining marks; `terms` makes the overlapping character pairs of a word in a script without spaces (`migration::search_docs::UNSPACED`), all required in the `tsquery` (at most 16); `long_enough` takes one ideograph or kana. Migration `000055` creates the immutable `search_ngrams(text)` and rebuilds the seven full-text indexes over it (`search_docs::ngram_index_statements`); the query (`src/search.rs`) reads the same expression; the trigram indexes are unchanged. `unicode-normalization` 0.1.26 is now a direct dependency (it was already in the lockfile). Tests: 3 unit, 1 in the migration crate, and the request test `search_finds_part_of_a_name_in_a_script_without_spaces`; the whole request suite on a fresh PostgreSQL 18 database; migration `000055` up, down and up on a seeded one. **Not done:** no measurement of the index's size or speed; pairs can match across two Thai words; no transliteration.

### Changed — the seed is in more than one currency, rate base and name shape (CRM-T176)

`tasks::seed` takes its deals from `DEAL_AMOUNTS` (GBP, JPY, KWD, EUR, INR, BRL, each in its own minor unit), inserts the six `RATES` for today from five bases (USD, EUR, INR, KWD, JPY; `ON CONFLICT DO NOTHING`, source "synthetic demo rate"), and names the 15 contacts from `CONTACT_NAMES` in Latin, Han, Arabic, Devanagari, Hangul, Cyrillic and Thai, both orders, with `given_name` and `family_name` stored for some and not others. Three unit tests hold the shapes. Run once with `cargo run -- task seed` on a throwaway PostgreSQL 18 database. **Not done:** the accounts, deals and leads keep their "Demo …" names; the request tests do not run the seed; the names were not checked by a speaker of each language.

### Fixed — conversion by each currency's own exponent; currency codes checked (CRM-T167, CRM-T168, CRM-R50)

`rules::currency` (pure): the ISO 4217 minor-unit table, `exponent`, `stored_exponent` and `check`. `rules::fx::convert` multiplies by ten to the target's exponent less the source's in the same division as the rate, so USD 1.00 at 150 is JPY 150 and it still rounds half to even once. `fx::currency` and the new `Problems::currency` check codes against the table; deals, the deal of a lead conversion (`/deal/currency`, before the transaction), campaigns, quotas, rates and `convert_to` answer `422` for an unknown code. `CampaignPayload::currency` is required: the `GBP` default is gone. OpenAPI examples vary (EUR, JPY, INR). Tests: 7 new unit tests (422 in all), `tests/requests/currencies.rs` (3 request tests), and the campaign request bodies that relied on the default now name a currency. **Not done:** no database check on stored codes, and stored codes outside the table count as exponent 2; the seed is still GBP (CRM-T176); not run against the UI or a live deployment.

### Changed — the teams import's lean worker list (CRM-T163, CRM-R73)

`clients::active_workers` sends `fields=pid,department,person_ref` (`WORKER_FIELDS`); the request tests' stand-in WPM projects `fields` and refuses an unknown name with `422`, and a new test shows a WPM without `fields` fails the import with `502` in one call and keeps the existing teams. Not run against a live WPM.

### Changed — dependency update (maintenance, 2026-10-30)

`cargo update`; minimum versions tokio 1.54, uuid 1.29, entity-ref 0.2.1, redis 1.8.0. The axum-test comment said it was the version loco's testing feature uses; it is not (loco uses 17.x, this crate 21.x), and the comment now says so. axum-test 22 is a release candidate and was not taken. Not run: the image build.

### Changed — CRM users are `person:` references; migration 54 (CRM-T162, CRM-D18)

`rules::user_ref` (pure): `of_subject`, `normalise` and friends. `owner_of` and the inbox give `person:<sub>`; `Problems::{require_user, user_opt}` replace the `Worker` checks; every user-naming body and `owner_ref` filter rewrites `worker:<id>` to `person:<id>` first, workflow actions through `Action::normalise_user_refs`. `PUT /api/quotas/teams` takes `person:` members, so an imported team can be saved again, and its roll-up meets its members' quotas. Migration 54 rewrites stored references (23 columns, workflow actions, hand-set teams), skips teams last set by the import and any rewrite that would collide on a unique key, does not move `updated_at` (it switches the touch trigger off for its own updates), and has a `down`. The seed makes `person:` owners; the request tests' helper is `a_user()`. `scripts/migrate-person-refs.sh` checks the migration against populated data. Not run against a live WPM or with real sign-ins; the `worker:` alias has no end date and no `Deprecation` header.

### Fixed — imported team members are `person:` references (CRM-T161, CRM-R73, CRM-D17)

`rules::teams_import::{group, is_person_ref}` (pure); `clients::UpstreamWorker` gains `person_ref`; `POST /api/bridges/wpm/teams-import` stores members by `person_ref`, never `worker:`, and answers `without_person_ref`; the "not a reference" skip for a worker id is gone. No migration: the next import replaces the members of the teams it names. Not run against a live WPM; an imported team's roll-up matches no `worker:`-owned quota.

### Added — WPM employment check (CRM-T160, CRM-R94)

`POST /api/bridges/wpm/employment-check`; `rules::employment_check` (batches, answer, decision); `clients::overlap_check`; `CONTACT_RELATIONSHIP_MANAGEMENT_WPM_ORGANIZATION_REF`; `models::employments::{last_kind, live_person_refs}`. Tested against a stand-in WPM; not run against a live one.

### Fixed — WPM events ordered (CRM-T159, CRM-R93)

`rules::wpm_events::{Stamp, is_stale}`; migration 000053 (`employment_last_events`); `stale` on `POST /api/bridges/wpm/events`; `422` for a hire or leave without `occurred_at`; `employment_last_events` in the subject-access export, deleted on erasure, pruned by the sweep (`aged`). Not run against a live WPM.

### Added — WPM hire and leave events (CRM-T158, CRM-R92)

`POST /api/bridges/wpm/events` (public to the session check, signed with `CONTACT_RELATIONSHIP_MANAGEMENT_WPM_WEBHOOK_SECRET`); `rules::wpm_events` (signature, parse, decide); `models::employments`; migration 000052 (`wpm_events`, `contact_employments`); the segment facts gain `employee`; a campaign skips and a nurture sweep holds an employee; `employments` on the contact detail and the subject-access export; erasure deletes them; `wpm_events` pruned with the event logs. Not run against a live WPM.

### Added — a delay for clicks (CRM-T157, CRM-R91)

`min_click_seconds` on `GET /api/attribution`, validated, echoed and audited.

### Added — position-model weights (CRM-T156, CRM-R90)

`end_percent`; `rules::attribution::credit_tuned`.

### Added — attribution settings (CRM-T155, CRM-R89)

`half_life_days`, `min_open_seconds`; `rules::attribution::credit_with`.

### Added — inbound reply recognition (CRM-T154, CRM-R88)

`POST /webhooks/inbound-email`; `reference` in `GET /api/tickets/{pid}`; `webhook::signed_request`.

### Added — bridge credentials (CRM-T153, CRM-R87)

`ppm_service_token`, `worker_service_token`; `clients::with_credential`.

### Added — close-day campaign ROI (CRM-T152, CRM-R86)

`rate_basis` on the funnel query and answer; the worker import stops at 51 pages.

### Added — close-day attribution (CRM-T151, CRM-R85)

`rate_basis` on `GET /api/attribution`; `rate_basis` in its answer.

### Added — close-day report conversion (CRM-T149, CRM-R83)

`rate_basis` on the report spec; `MAX_DAY_CELLS`; `rules::fx::convert_rows_dated`. The bridge routes are listed as bodyless in the OpenAPI body test.

### Added — automatic closing (CRM-T148, CRM-R82)

`auto_close_days` on `POST /api/sla-policies`; `new_auto_closed` in the answer of `POST /api/sla/sweep`.

### Added — suggested articles (CRM-T133, CRM-R66)

`rules::suggest` (word overlap, headline words 2, text words 1); `GET /api/tickets/{pid}/suggested-articles`; 3 unit tests and 1 request test.

### Added — log retention (CRM-T140, CRM-R81)

`CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS`, `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS`; `logs_past_horizon` in `GET /api/retention`; `logs_deleted` in the sweep's answer.

### Changed — single-use link tokens (CRM-T146, CRM-R79)

Migration `000050` (`link_tokens`); the `link_tokens` module; the signed confirm and preference tokens are gone from `unsubscribe.rs`.

### Added — small-cell suppression (CRM-T145, CRM-R78)

`CONTACT_RELATIONSHIP_MANAGEMENT_MIN_CELL_SIZE`; `min_cell_size` and `suppressed` in a report's answer and audit entry; `rules::reports::suppress`.

### Added — the inventory test (CRM-T141)

`tests/requests/inventory.rs` fails when a table is not in `spec/compliance/personal-data-inventory.md`, and when the `swept` tables are not those the retention sweep deletes from.

### Added — bridges (CRM-T139, CRM-R72, CRM-R73)

`/api/bridges/ppm/deals/{pid}` and `/api/bridges/wpm/teams-import`, admin only; migration `000049`; `CONTACT_RELATIONSHIP_MANAGEMENT_PPM_SERVICE_URL`, `CONTACT_RELATIONSHIP_MANAGEMENT_WORKER_SERVICE_URL`; `put_team` shared with the team routes.

### Added — clawbacks (CRM-T138, CRM-R71)

`/api/quotas/clawbacks/{pid}`, admin only; migration `000048`; `credited_deals` takes the clawback off and drops a deal clawed back whole.

### Added — `rate_basis=close_day` on the CLV (CRM-T137, CRM-R70)

Each won deal converted at the rate in force on the day it closed; `rate_basis` in the answer, `rate_date` `null`, the distinct rates used and the deals with no rate listed.

### Added — wait-limit actions (CRM-T136, CRM-R69)

`wait_limit_action` and `escalate_to` on `POST /api/sla-policies`; migration `000047`; `new_wait_limit_resolved` and `new_wait_limit_escalated` in the sweep's answer.

### Added — territories of named accounts (CRM-T135, CRM-R68)

`GET`, `PUT` and `DELETE /api/quotas/territories` and `GET /api/quotas/territory-attainment`, admin only; migration `000046`. An account is in at most one territory; revenue is per currency, never converted.

### Added — teams and their quota roll-up (CRM-T134, CRM-R67)

`GET`, `PUT` and `DELETE /api/quotas/teams` and `GET /api/quotas/team-attainment`, admin only; migration `000045`. Currencies are added per currency, never converted.

### Added — deal splits for quotas (CRM-T132, CRM-R65)

Migration `000044` (`deal_splits`); `rules::quota::split`; the three routes; `credited_deals` behind attainment; 1 unit test, 1 request test and the enforcement test extended. Also two clippy fixes in `dashboards.rs`.

### Added — a wait limit on tickets (CRM-T131, CRM-R64)

Migration `000043` (`sla_policies.max_wait_minutes`, `tickets.wait_limit_exceeded_at`); `sweep_waiting`; `new_wait_limits_exceeded` in the sweep answer; the `ticket_wait_limit_exceeded` event; 1 request test.

### Added — customer reply on a ticket (CRM-T130, CRM-R63)

`POST /api/tickets/{pid}/customer-reply`; the status change is now one `transition` shared with `/status`, and the audit entry names `via: customer_reply`; 1 request test.

### Added — CLV margin and look-ahead converted (CRM-T129, CRM-R62)

`margin_converted_minor` and `projection.converted` (`ClvProjectionConverted`) on the CLV read with `convert_to`; 1 request test.

### Added — retention from history on CLV (CRM-T128, CRM-R61)

`retention_from=history` on `GET /api/accounts/{pid}/clv`; `rules::analytics::retention_from_history`; `projection.retention_history_bps`, and `retention_bps` null when read from history; 1 unit test and 1 request test.

### Added — margin and a discounted look-ahead on CLV (CRM-T126, CRM-R60)

`analytics::margin` and `analytics::projected` (integer, half to even); the CLV read takes `margin_bps`, `retention_bps`, `years` and `discount_bps`.

### Added — quotas and commission plans (CRM-T125, CRM-R59)

Migration `000042` (`commission_plans`, `quotas`); `rules::quota` (marginal tiers in whole minor units and basis points, no floating point); `controllers::quotas`; `/api/quotas` and `/api/commission-plans` join the admin-only prefixes.

### Added — opens and clicks as attribution touches (CRM-T124, CRM-R58)

Migration `000041` (`email_events` accepts `opened` and `clicked`); the Brevo, Mailjet, Mailgun, `SendGrid` and SES parsers and `POST /webhooks/email` read them; `apply_event` records them only while consent for the campaign's purpose is granted; `GET /api/attribution` takes `touches` and names it in the answer.

### Added — a public help centre and a deflection report (CRM-T123, CRM-R57)

`CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_KB` and `CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_KB_CLIENT_LIMIT`; `GET /kb/articles`, `GET /kb/articles/{pid}`, `POST /kb/articles/{pid}/feedback` (public paths, `404` while off); migration `000040` (`kb_daily`, counts only); `GET /api/insights/kb-deflection`.

### Added — time-decay and position-based attribution (CRM-T122, CRM-R56)

`rules::attribution::credit` takes the close time and shares by integer weights through one apportioning rule; `model=time_decay` and `model=position` are accepted. `first`, `last` and `linear` are unchanged.

### Added — SLA clocks that stop while a ticket waits (CRM-T121, CRM-R55)

Migration `000039` (`tickets.paused_at` and the two paused-seconds columns); `rules::sla` and `rules::calendar` gain the arithmetic; the status change, the priority change, the list, the sweep, the SLA dashboard and the support insights use it.

### Added — a sweep for money that skips masking (CRM-T120)

`no_read_a_masked_caller_may_make_returns_the_seeded_amount` walks every `GET` path of the OpenAPI document as the service and as a masked reader.

### Fixed — CLV is masked (CRM-T119)

`clv_minor` and `converted_minor` are `null` for a masked caller (the schema marks `clv_minor` nullable); the count of won deals stays.

### Added — converted CLV (CRM-T118, CRM-R54)

`GET /api/accounts/{pid}/clv` takes `convert_to` and `rate_date`; the answer adds `converted_minor`, `rates` and `unconverted` beside the unchanged per-currency CLV.

### Added — converted forecast (CRM-T117, CRM-R53)

`GET /api/forecast` takes `convert_to` and `rate_date`; the answer adds `converted_minor`, `rates` and `unconverted` beside the unchanged per-currency totals.

### Added — converted campaign ROI (CRM-T116, CRM-R52)

`GET /api/campaigns/{pid}/funnel` takes `convert` and `rate_date`; the answer names `rates` and `unconverted`.

### Added — converted attribution (CRM-T115, CRM-R51)

`GET /api/attribution` takes `convert_to` and `rate_date`; the answer names `rates` and `unconverted`. The conversion mapping now lives in `controllers::fx_rates`, shared with reports.

### Added — exchange rates (CRM-T114, CRM-R50)

`fx_rates` (migration `000038`), `GET/PUT /api/fx-rates` and `DELETE /api/fx-rates/{pid}`, audited. `rules::fx` reads rates as integers, picks the latest in force on a day (a pair's own, or the reverse inverted), and converts half to even. A report spec may carry `convert_to` and `rate_date`; the answer names `rates` and `unconverted`.

### Added — multi-touch attribution (CRM-T113, CRM-R49)

`GET /api/attribution?model=&window_days=&from=&to=`: each won deal's amount shared among the campaigns that sent its primary contact an e-mail, brought in a lead of theirs, or are the recorded source. `rules::attribution` does the sharing (shares add up to the amount; leftover minor units to the earliest touches); credit is per campaign and per currency, untouched deals are listed apart, a masked read gets `403`, and asking audits `attribution_run`.

### Changed — dependencies

`Cargo.lock` updated (`tokio` 1.54.1, `redis` 1.8, `uuid` 1.29 and others); `jsonschema` 0.58 to 0.60. Clippy (both feature sets) and the full request suite pass.

### Added — report builder (CRM-T112, CRM-R48)

`reports` (migration `000037`); `POST /api/reports/run` and saved reports under `/api/reports`. `rules::reports` plans the query from a closed vocabulary
with every value bound. A reader may run and save reports (they derive `read`).

### Added — tags (CRM-T111, CRM-R47)

`tags` and `taggings` (migration `000036`); `/api/tags`, `/api/{contacts,accounts,leads,deals}/{pid}/tags`, and `?tag=` on the four lists. A segment filter has `tags`
(any of), so `segment::Filter` and `ContactFacts` gained a field. The subject-access export has `tags`.

### Added — SLA working hours and holidays (CRM-T109, CRM-R45)

`business_calendars` and `sla_policies.calendar_pid` (migration `000035`); `/api/business-calendars` and `PUT /api/sla-policies/{pid}/calendar`.
`rules::calendar` counts working minutes; `sla::deadlines_on` uses it. New direct dependency `chrono-tz` 0.10 (already in the tree through `loco-rs`).

### Added — lead assignment (CRM-T108, CRM-R44)

`leads.owner_ref` and `workflows.assign_cursor` (migration `000034`). Trigger `lead_created`, condition `sources`, action `assign_owner`
(`round_robin` or `least_open`, optional notification). `DryRunSample` now names its subject: `subject_kind` and `subject_pid` replace `contact_pid`.

### Added — contact and account import (CRM-T107, CRM-R43)

`record_imports` (migration `000033`); `/api/contact-imports` and `/api/account-imports` (preview, commit, list, read, undo). `clients::resolve_organization` is the
organization-service counterpart of `resolve_person`. `lead_imports::advise` is now shared.

### Added — file attachments (CRM-T106, CRM-R42)

`attachments` (migration `000032`); `/api/{contacts,accounts,leads,deals}/{pid}/attachments`, `/api/attachments/{pid}/content` and `DELETE /api/attachments/{pid}`.
New settings `CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_DIR` (unset: attachments answer 503), `CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_MAX_BYTES` and `CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_SCAN_COMMAND`. The `tokio` features `fs`, `process` and `time` are now enabled.

### Added — typed custom fields (CRM-T105, CRM-R41)

`custom_field_defs` and `custom_field_values` (migration `000031`); `/api/custom-fields` and `/api/{contacts,accounts,leads,deals}/{pid}/custom-fields`.
Kinds: text, number, date, choice. Sensitivity `business`, `personal` or `sensitive` decides masking, sealing, the subject-access export and erasure.
`rotate_field_keys` re-seals the sensitive values.

### Added — explainable workflow rules (CRM-T104, CRM-R40)

`workflows` and `workflow_runs` (migration `000030`); `/api/workflows` (CRUD, `dry-run`, `runs`, `run-due`). Triggers: contact created or updated, a deal's
stage move, a schedule. Actions: `create_task`, `notify`, `set_field`, `enrol_nurture`, `send_webhook`. A failing action undoes the run; depth and rate
guards cut loops; `enrol_nurture` re-reads consent. Notifications have the new kind `workflow`.

### Added — editing an account (CRM-R39)

`PUT /api/accounts/{pid}` changes `display_name`, `tier`, `owner_ref` and `industry` (only the members sent; `null` clears). The audit row lists
the field names, never the values.

### Added — a contact's given name, and editing a contact (CRM-R38)

`contacts.given_name` (optional, migration `000029`), set on `POST /api/contacts`, filled by a merge, cleared by an unmerge and erased with the
contact. The `given_name` merge token uses it, else the first word of the display name. New `PUT /api/contacts/{pid}` changes the contact's own
fields (only the members sent; `null` clears); the audit row lists the field names, never the values.

### Added — a contact's family name (CRM-R37)

`contacts.family_name` (optional, migration `000028`), set on `POST /api/contacts`, filled by a merge and cleared by an unmerge, erased with the
contact. The new merge token `family_name` fills from it; it is never guessed from the display name.

### Added — email templates with merge tokens (CRM-T103, CRM-R36)

`/api/email-templates` stores templates (name, subject, plain-text body, fallbacks). Merge tokens come from a closed set (`given_name`, `name`,
`account_name`, `rep_name`, `job_title`, `unsubscribe_url`); each but the link has a declared fallback, which a template may override. Values are
HTML-escaped in the HTML form and cleaned of control characters, so a value cannot add a header line. Every body must contain
`{{unsubscribe_url}}` or the save is refused. `POST /api/email-templates/preview` renders a draft for a synthetic contact and lists what would
stop it being saved; a reader may use it. `POST /api/campaigns` and a nurture step accept `template_pid` in place of a subject and body; the
template is read when each message is made. A template in use cannot be deleted (409). Migration `000027`.

### Added — saved views (CRM-T102, CRM-R35)

`/api/views` stores per-user and shared views (a filter, a sort and columns) of the contacts, accounts, deals, leads and tickets lists. A filter
is checked against a closed set of fields and values per list. A view holds no record data and sharing one shares no access: the list it is
applied to is still the caller's own read. Making, changing and deleting your own views is open to readers. Migration `000026`.

### Added — CSV import of leads (CRM-T101, CRM-R34)

`POST /api/lead-imports/preview` reads a CSV (sent as text, up to 500 rows) and reports each row as valid or invalid with the reason, with
likely duplicates from the matcher as advice only. `POST /api/lead-imports` saves the valid rows as `source=import` leads in batches, recording
where the list came from and when it was obtained; no consent is inferred and only the address's domain is kept.
`POST /api/lead-imports/{pid}/undo` removes the leads still new and untouched. New dependency: `csv`. Migration `000025`.

### Added — server-side search (CRM-T100, CRM-R33)

`GET /api/search?q=` finds contacts, accounts, leads, deals, tickets, campaigns and articles by name or title, ignoring accents and
forgiving typos (PostgreSQL full text plus `pg_trgm`), best match first and paged. Records the caller may not read are left out and the
audit row records a count, not the text. Migration `000024` enables the `unaccent` and `pg_trgm` extensions and adds GIN indexes. The UI
search page now uses it.

### Added — tasks with reminders and a notifications inbox (CRM-T99, CRM-R32)

Task activities take an `assignee_ref` and a `remind_at`. A job the server queues every minute (and `POST /api/notifications/sweep`)
makes a notification for each due reminder and each SLA breach on an assigned ticket, once each. A notification is made only if the
assignee may read the record, and is checked again with the caller's own token each time the inbox is read. New routes:
`GET /api/notifications` (`?unread=true`), `GET /api/notifications/unread-count`, `PUT /api/notifications/{pid}/read`,
`POST /api/notifications/read-all`. New tables/columns in migration `000023`. Notifications carry no record text and are deleted on erasure.

### Added — web form lead capture (CRM-T98, CRM-R31)

`POST /forms/{slug}` (public, outside `/api`) turns a website sign-up form into a contact, a `source=web` lead and a `pending`
consent purpose, and mails one confirmation to the visitor; nothing else is sent until they press the button, and a nurture
sequence the form names starts then. Forms are configured in `CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORMS` (JSON: `slug`, `origins`, optional `purpose` and
`sequence`). The request's `Origin` must be on the form's list; each form allows `CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORM_CLIENT_LIMIT` (5) submissions per
client per 10 minutes and `CONTACT_RELATIONSHIP_MANAGEMENT_WEB_FORM_LIMIT` (300) per hour, answering `429`; a filled `website` honeypot creates nothing; every
non-error answer is the same `202`. The address goes to the person service (`POST {CONTACT_RELATIONSHIP_MANAGEMENT_PERSON_SERVICE_URL}/api/persons`) and is not
stored. New table `form_submissions` (migration `000022`), deleted on erasure. Counts are per process.

### Added — an MCP endpoint for AI agents (CRM-T97, CRM-R30)

`POST /mcp` speaks the Model Context Protocol over Streamable HTTP, statelessly: revision 2026-07-28, and 2025-11-25 and
2025-06-18 for clients that open with `initialize`. Tools only. Each tool is one REST operation sent through the service's own
router with the caller's own bearer token, so sign-in, the access policy, masking, rate limits and audit decide it as they decide
the same request from any client. The tools are read-only lookups; a merge or an undo is offered only as a preview that changes
nothing; `add_activity` appears only with `CONTACT_RELATIONSHIP_MANAGEMENT_MCP_WRITES=on`; nothing erases. Every call is audited first with an `agent`
marker (and not refused only if the audit row can be written), results are marked as data, and browser origins must be listed in
`CONTACT_RELATIONSHIP_MANAGEMENT_MCP_ALLOWED_ORIGINS`. Behaviour change in code, not in the API: `tower` is now a regular dependency.

### Added — consent per purpose and double opt-in (CRM-T96, CRM-R29)

Consent is held per purpose: `marketing` (the original, still `contacts.marketing_consent`), `newsletter`, `events` and
`product_updates`, each `granted`, `withdrawn`, `never` or the new `pending`. Only `granted` allows a send, and a
campaign or nurture sequence now names the purpose it is sent under (default `marketing`; set `purpose` when creating
it). `POST /api/contacts/{pid}/consent` takes an optional `purpose`; `GET /api/contacts/{pid}/consents` lists them all.
`POST /api/contacts/{pid}/consent/request` starts a double opt-in and returns a signed link (7 days) whose page confirms on
a button press, never on a plain visit, and never after a withdrawal. `POST /api/contacts/{pid}/preferences-link` returns a
signed page (90 days) where the person starts or stops each purpose. An unsubscribe link withdraws the purpose of its own
message only; a spam complaint withdraws all. Merge, unmerge and erasure apply per purpose. Existing data is the default
purpose, unchanged. Needs migration 000021 (`scripts/migrate-consent-purposes.sh` checks it against populated data).

### Added — outbound webhooks (CRM-T95, CRM-R28)

Admin and service callers register an `https` address and the events it wants (`contact.created`, `deal.*`, `*`) under
`/api/webhook-subscriptions`. `POST /api/webhook-subscriptions/relay` (call it on a schedule) turns new `event_outbox`
rows into deliveries and sends what is due. Deliveries are signed in the Standard Webhooks format (`webhook-id`,
`webhook-timestamp`, `webhook-signature`; two signatures for 24 hours after a secret rotates), carry ids and never contact
values, are retried with growing delays and then dead-lettered, and a `410 Gone` disables the subscription. Addresses
inside a network (private, loopback, link-local, metadata) are refused at registration and again, by resolved address, at
every send. Erasing a contact cancels its queued deliveries. At-least-once: receivers dedupe on `webhook-id`. Needs
migration 000020. New dependency feature: tokio `net`.

### Changed — response members are required in the OpenAPI document (CRM-T93)

Responses are described as the service writes them: an optional member is always present, as `null`. Before, it was
marked possibly absent, which made generated clients treat `null` and missing alike. Requests are unchanged (an
optional member may be left out). `cargo run --example openapi` prints the document.

### Changed — the OpenAPI document is generated from the code (CRM-T83)

- Every schema in `/api-docs/openapi.json` except `Error` now comes from the Rust type that is sent or received (the
  request payloads, the database models, and typed response structs) instead of a hand-written table, and the paths
  and verbs come from the mounted router. The wire format is unchanged. The document changed in these ways only:
  the success response of each operation says `OK` rather than a type name; `GET .../subject-access` now lists the
  `external_links` it always returned; `GET /api/nurture/advance` documents its `held` count; `/api/events/recent`
  documents the four members both transports return; and the segment filter, break-glass grants and masked amounts
  are documented as nullable where the service returns `null`.
- The campaign, ticket, article and partnership-stage status bodies are one shared type (`StatusPayload`).

### Added — tests for the middlewares and the request paths (CRM-T82)

- The six middlewares moved out of `app.rs` into `src/middleware/`, with unit tests for the rate limit, `no-store` and
  idempotency answers, and request tests for contacts, accounts, activities, events (both transports) and the rate limit.

### Changed — GDS API standards (CRM-T49)

- **Unknown request members are refused.** Every JSON request body (the `*Payload` structs) now answers `422` for a
  member it does not know, so a misspelt field is no longer silently dropped. Under `api-lifecycle.md` this narrows what
  an endpoint accepts: a client that sends extra members will now fail. The webhook body and query parameters are not
  strict. The `422` names the problem (`unknown field `x`, expected one of …`): request bodies now go through
  `src/json.rs`, which keeps the parser's message that Loco's own `Json` extractor discards.
- **`Cache-Control: no-store` on every `/api/*` response**, errors included (the bodies hold personal data).
- **`RateLimit-Limit`, `RateLimit-Remaining`, `RateLimit-Reset` headers** on responses when the request limit is on
  (always in production), so a client sees its budget before it gets a `429`; the `429` carries them too.

### Changed — insights are computed in the database (CRM-T80)

- The cadence, engagement, members, stakeholders, pipeline-hygiene, DPO and consent-by-account views no longer load
  every activity or consent event into memory; the database returns one row per subject or group. The answers are
  the same. Pipeline hygiene was quadratic in the number of deals and now is not, and the sales dashboard no longer
  makes a query per open deal.
- `GET /api/contacts/{pid}` returns at most 200 activities, deals and tickets each, newest first, and says which were
  cut in a new `truncated` member. Deals and tickets were unbounded; activities were cut at 200 without saying so.

### Added — validation errors name their member (CRM-T79)

- A `422` validation error now has an `errors` list, `[{ "pointer": "/display_name", "detail": "…" }]`, beside the
  unchanged `error`, `description` and `detail`. `pointer` is a JSON Pointer to the request member and is left out
  when the problem is about the request as a whole. For a body the parser refused, it follows the parser's path
  (`/stages/2/probability_percent`). The OpenAPI `Error` schema documents it.
- Break-glass refusals, lifecycle transitions and partnership transitions are typed errors internally; the messages
  clients read are the same.

### Changed — settings in one place (CRM-T78)

- The `CONTACT_RELATIONSHIP_MANAGEMENT_*` settings that were read lazily from the environment (authentication switches, key and policy sources,
  the event transport, the webhook and Mailgun secrets, the mail batch, the retention horizon, the Redis URL and
  others) are parsed once into `settings::Settings`. Values and defaults are unchanged. The webhook secret, Mailgun
  key, retention days and mail batch were read on every call and are now read once per process.

### Removed — unused JWT configuration (CRM-T85)

- The `auth.jwt` blocks in `config/*.yaml` are gone. Nothing read them (loco's JWT support is not compiled in), and the
  production one made the service refuse to start without `JWT_SECRET`. Once this is released, `JWT_SECRET` is no
  longer needed; releases up to 0.1.5 still need it. The development and test files no longer hold literal secrets.

### Changed — the display-name cache is bounded (CRM-T81)

- Looked-up display names are kept for 10 minutes and at most 10,000 at a time (the oldest goes first). They were
  kept, unbounded, for the life of the process. A rename or erasure upstream now shows within 10 minutes.

### Changed — dependencies (CRM-T84)

- **reqwest 0.13** (was 0.12) for the email-provider and upstream clients. Certificates are now checked against the
  operating system's trust store instead of bundled webpki roots, the same as the token verifier's key fetch already did.
- **Matcher 0.1.2** (was 0.1.1): the `const fn` change only, no behaviour change.
- **Removed** `tracing-subscriber` (unused), and the SQLite driver from the binary (tests still use it).

## [0.1.5] — 2026-10-21

No service code changes. The service image is now built for amd64 and arm64 (each on a native runner)
and published as one multi-arch image (CRM-T74); proven by the pre-release `v0.1.5-rc.1`.

## [0.1.4] — 2026-10-21

### Security — `rustls-webpki` 0.103.16 (RUSTSEC-2026-0382)

A certificate-verification advisory published on 2026-10-20; `Cargo.lock` now pins the fixed version.

### Fixed — a `--worker` container sent campaigns with the simulated sender (2026-10-20)

`mail::init`, the unsubscribe links and the field-encryption check ran only in `after_routes`,
which a process started with `--worker` never reaches. A worker-only container therefore used the
simulated sender: it marked every recipient sent and the campaign delivered, and no mail left.
Found by the new image smoke test against the released v0.1.3 image (24 of 27 checks passed; the
three failures were this). `init_sending` now runs from both `after_routes` and `connect_workers`.
Affects v0.1.3 and earlier when `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE=smtp` runs the sending in a separate `--worker`
container (the arrangement the runbook describes). With `--server-and-worker` in one process, or the
simulated default, nothing changes. A DB-backed test (`a_worker_only_process_sets_up_the_real_sender`) now
calls the worker hook after resetting what `after_routes` set, and fails without the fix.

### Added — `examples/mint_token.rs`

Mints a PASETO `v4.public` token and the matching key set from a fixed, public seed, for trying the
service with authentication on. Used by `scripts/image-smoke.sh`. Never trust that key anywhere real.

## [0.1.3] — 2026-10-20

### Added — links to records in other systems (CRM-R27)

A contact, account, deal or lead can carry up to 50 links to the same record in HubSpot,
Salesforce, Attio, Pipedrive, Dynamics or elsewhere: `GET` and `POST
/api/{contacts,accounts,deals,leads}/{pid}/external-links`, `DELETE
/api/external-links/{pid}`. Only a link: nothing is fetched or synchronised. Addresses must
be `https`, without credentials, and on the named system's own domains. Contact links move
with a merge, come back with an unmerge, appear in the subject-access export and are
deleted by erasure. Migration `m20261020_000019_external_links`.

### Added — `POST /api/contacts/{pid}/unmerge` (CRM-R26)

Also `GET /api/contacts/{pid}/merges`, the contacts merged into this one that can still be undone.
Undoes a merge from its ledger: rows still on the survivor move back (anything since
moved on is left behind and counted), the dropped nurture enrolments and group seats are
restored, filled fields are cleared where the survivor still holds the value it was given,
and the contact is live again. Consent never widens (the returning contact gets the
stricter of its own state and the survivor's). `dry_run` previews. Destructive-classified
(`/unmerge`), audited, emitted. Migration `m20261020_000018_contact_unmerge`: the ledger
gains `before`, `unmerged_at`, `unmerged_actor`, and the unique index on `merged_pid` is
now partial so a contact can be merged again. Merges made before it cannot be undone.

### Fixed — erasing a survivor now scrubs the contacts merged into it

`/erase` left a merged-away duplicate's display name and job title in its soft-deleted
row until the retention sweep, and the merge ledger kept its `person_ref`. Both are
scrubbed with the survivor.

### Changed — `controllers/insights.rs` split into `controllers/insights/` (2026-10-20)

The 1,221-line file is now `mod.rs` (routes, the `live!` macro and the shared query helpers),
`sales.rs`, `support.rs`, `compliance.rs`, `outreach.rs` and `relationships.rs`. No behaviour
change; `controllers::insights::routes` is unchanged.

### Changed — `controllers/marketing.rs` split into `controllers/marketing/` (2026-10-20)

The 1,659-line file is now `mod.rs` (routes and the shared `{pid}` response), `consent.rs`,
`segment.rs`, `campaign.rs`, `nurture.rs` and `public.rs` (unsubscribe and the email
webhooks). No behaviour change; paths such as `controllers::marketing::routes` and
`CampaignSendWorker` are unchanged.

### Changed — `src/auth.rs` split into `src/auth/` (2026-10-20)

The 1,955-line file is now `mod.rs` (the guide and re-exports), `verifier.rs`,
`policy.rs`, `records.rs`, `extract.rs` and `tests.rs`. No behaviour change and every
`crate::auth::...` path is unchanged. Builds and lints clean with and without the
`paseto` and `keycloak` features.

## [0.1.2] — 2026-10-20

Since 0.1.0 (crates.io) and the v0.1.1 images: `GET /api/contacts/{pid}/duplicates`
(below), a dependency on the published `contact-relationship-management-matcher`
0.1.1 (the 0.99 match threshold), the Redis tests now run in CI, the images carry OCI labels and the release
workflow refuses a tag that disagrees with this version, and the UI image builds
on Node 26 (v0.1.0's UI build failed on `corepack`). The release workflow now uses
cosign-installer 4 (cosign 3) and attest-build-provenance 4: `v0.1.2-rc.1` ran it and both images
verify with cosign 3 (cosign 2 clients cannot verify the new signatures).

### Fixed — a write no longer waits on a dead Redis (CRM-R25)

With Redis stopped or frozen, a successful write waited for the Redis pool's own
timeout (over 20 seconds) before answering, because the insight cache's
generation bump after every write had no limit. Every insight-cache call is now
bounded to 750 ms and its failure only skips the cache. Found by the new
`scripts/chaos.sh`.

### Added — `POST /api/contacts/{pid}/merge` (CRM-R24)

Merges the contact in the path into `into_pid`, which survives. One transaction;
`dry_run` does the work and rolls it back, so its counts are exact. Activities,
leads, deals (as primary contact), tickets, email deliveries, consent events,
nurture enrolments and working-group seats move to the survivor (an enrolment or
seat the survivor already has is dropped). The survivor's empty fields are filled
from the merged contact; nothing it holds is overwritten. Consent is the stricter
of the two (`withdrawn`, then `never`, then `granted`) and a consent event
records any change. The merged contact is soft-deleted with `merged_into_pid`; a
new `contact_merges` ledger holds the ids of every row that moved. Refused: the
same contact (422), an erased contact (422), an already-merged one (409), a
missing one (404), a caller who may not do destructive actions (403). Audited
(counts, never values) and emitted as `contacts_merged`. New migration
`m20261019_000017_contact_merges`.

### Added — `GET /api/contacts/{pid}/duplicates` (2026-10-19)

Other contacts that are probably the same person, best first, with the
probability and a per-field breakdown (CRM-R23, CRM-T61). It uses the new
`contact-relationship-management-matcher` crate, published as 0.1.0 for this.
First pass on name, job title, account name and `person_ref`; the best 20 then
have their email addresses fetched from the person service and are rescored.
Record-level access applies and the read is audited as a count. At most 5,000
contacts are compared. It is advice: nothing is merged or deleted.

### Changed — `authentication-verifier` from crates.io (2026-10-18)

The dependency (and its dev-dependency with `test-idp`) is now the published
0.9.1 instead of a pinned git commit, which crates.io would reject. Tests,
clippy (with `--features keycloak`) and `cargo deny` pass. The migrations crate
is now `contact-relationship-management-migration` (still imported as
`migration`, via `[lib] name` and a renamed dependency) and is publishable; the
service refers to it by version `0.1.0` plus its path. `cargo publish
--workspace --dry-run` passes for both crates. Nothing has been published.
The package ships only `src/` and the README (`include` in `Cargo.toml`), so it
carries no `config/*.yaml`, tests or Containerfile.

### Changed — crate renamed (2026-10-18)

The package is now `contact-relationship-management` (was
`contact-relationship-management-service`), so the library is
`contact_relationship_management`. The binary (`[[bin]]`, `default-run`, the
Containerfile) is now `contact-relationship-management` too, and the default
databases are `contact_relationship_management_development` and
`..._test` (were `contact_relationship_management_service_…`); CI uses
`ci_contact_relationship_management`. **Existing local databases must be
renamed** (`ALTER DATABASE contact_relationship_management_service_development
RENAME TO contact_relationship_management_development;`, same for `_test`), or
point `DATABASE_URL` at the old name. The package description was also reworded.

### Fixed — `updated_at` now moves on every edit (CRM-T57, 2026-10-18)

SeaORM updates write only the columns given, so `updated_at` kept its insert
value: an edited deal said it was last changed when it was created. Migration
`m20261018_000016` adds a `BEFORE UPDATE` trigger on the 18 tables that are
edited in place; it sets `now()` unless the statement sets `updated_at` itself.
Append-only tables (audit log, consent events, forecast snapshots, outbox, queue)
are left alone. A lead rename in the database tests checks it.

### Added — board edits and follow-up reschedule (CRM-T55, 2026-10-17)

`PUT /api/deals/{pid}`, `/leads/{pid}`, `/tickets/{pid}` edit a card in place;
`PUT /api/activities/{pid}` changes a follow-up's due day (audited as
`rescheduled`) or summary; `PUT /api/{deals,leads,tickets}/{pid}/position` stores
the card's place in its column (migration `m20261017_000015` adds
`board_position` to leads and tickets; deals already had `kanban_position`).
Last write wins; there is no version check.

### Added — real email send path (CRM-T39, 2026-10-11)

`mail::Sender` (simulated by default, SMTP with `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE=smtp`), an
`email_deliveries` table with one row per campaign and contact (atomic claim,
retry, consent re-read before each send), campaign `subject` and `body`, and
`GET /api/campaigns/{pid}/deliveries`. Production refuses `smtp` mode without
`CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_ALLOW_PRODUCTION=1`. Not built: address-level suppression list,
bounce and complaint webhooks, nurture sends.

### Added — SES, Azure, Mailgun and SendGrid adapters (CRM-T39, 2026-10-13)

`CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE=ses|azure|mailgun|sendgrid` (`src/provider_cloud.rs`,
`src/provider_api.rs`) and `POST /webhooks/email/{ses,azure,mailgun,sendgrid}`.
Migration `m20261013_000014` adds `email_deliveries.provider_id` for Azure,
whose events name the message by the id returned at send. Mailgun callbacks are
verified with `CONTACT_RELATIONSHIP_MANAGEMENT_MAILGUN_SIGNING_KEY`. SNS and SendGrid signatures are not
verified. Not run against live accounts.

### Added — Brevo and Mailjet adapters (CRM-T39, 2026-10-12)

`CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE=brevo` or `mailjet` sends through the vendor's HTTP API
(`src/provider.rs`), tagging each message with our id (Brevo `tags`, Mailjet
`CustomID`) so the vendor's events can be matched. `POST
/webhooks/email/{brevo,mailjet}` reads their callbacks (delivered, bounces,
spam) into the generic outcomes, authenticated by `CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET` as a
bearer token, basic-auth password or `X-CRM-Webhook-Token`. Checked against the
vendors' documentation only; not run against a live account.

### Added — real nurture sends (CRM-T39, 2026-10-12)

Nurture steps carry an optional `subject` and a plain-text `body`
(migration `m20261012_000013_nurture_step_content`). With a real sender,
`POST /api/nurture/advance` mails each due step after the consent and
suppression checks, once per (step, contact), with the unsubscribe link, and
reports `held` for enrolments it will retry. The person record's mailbox is read
from `email` or `emails` (`clients::extract_email`).

### Changed — campaign sends run as a background job (CRM-T39, 2026-10-12)

With a real sender, `run` validates the campaign and enqueues
`CampaignSendWorker`, which sends batch after batch until nothing more can be
sent. It answers `202` until the campaign completes. A pass that sends nothing
stops the job; a later `run` resumes. Simulated mode is unchanged. The worker
is registered in `connect_workers`.

### Added — lifting a suppression (CRM-T39, 2026-10-12)

`GET` and `DELETE /api/contacts/{pid}/email-suppression` read and lift a
mailbox suppression. Both are audited; lifting does not restore consent.

### Added — outcome webhook and suppression list (CRM-T39, 2026-10-11)

`POST /webhooks/email` (HMAC-signed, `CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET`) records provider
outcomes once per message and event. `delivered` counts on the campaign; a hard
bounce or complaint suppresses the contact (`email_suppressions`, skipped by
the send path), and a complaint withdraws consent. Migration
`m20261011_000012_email_events`.

### Added — unsubscribe link and headers (CRM-T39, 2026-10-11)

Every real message ends with a signed unsubscribe link and carries
`List-Unsubscribe` and `List-Unsubscribe-Post` (RFC 8058). `GET
/unsubscribe/{token}` changes nothing; `POST` withdraws marketing consent
through the ordinary audited consent change and is idempotent. Public (no
bearer token), HMAC-SHA256 signed, no expiry. `smtp` mode needs
`CONTACT_RELATIONSHIP_MANAGEMENT_UNSUBSCRIBE_SECRET` and `CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_URL`. A local Stalwart server for
development is in `compose.email.yaml` and `scripts/email-dev.sh`.

### Changed — RFC 9457 error bodies (CRM-T54, 2026-10-11)

Every `4xx`/`5xx` is now `application/problem+json` with `type`, `title`,
`status`, `detail` and `instance`. The earlier `error` and `description`
members are kept, so only the media type changes. A `401` carries
`WWW-Authenticate: Bearer`. The API versioning and deprecation policy is in
`spec/compliance/api-lifecycle.md`.

### Added — response schemas (CRM-T53, 2026-10-11)

The OpenAPI document types the detail reads, forecast, dashboards, insight
views, audit, retention, privacy and break-glass responses; tests validate
real (including masked) responses against them.

### Added — field-level encryption (CRM-T41, 2026-10-10)

AES-256-GCM on `contacts.preferred_channel` and `activities.summary` through
an `EncryptedText` column type, keyring with rotation (`CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS`),
`rotate_field_keys` task, and `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_FIELD_ENCRYPTION` start-up check.

### Added — break-glass access (CRM-T44, 2026-10-10)

Reasoned, time-limited, audited read elevation (`/api/break-glass`) with a
review queue; reference policy lifts the mask for reads while a grant is live.

### Added — abuse resistance (CRM-T43, 2026-10-10)

Per-client request limit and failed-authentication lockout (`429` with
`Retry-After`), on by default in production; probes exempt. The UI signs out
an idle session after 15 minutes.

### Added — access-model completion (CRM-T32, T38, T40, 2026-10-10)

`mask` now covers the forecast, sales dashboard, campaign cost/funnel and the
rows bundled into a contact read. Audit, event and retention reads are
admin/service tier; `CONTACT_RELATIONSHIP_MANAGEMENT_PROTECT_OPERATIONAL=1` also protects metrics and
OpenAPI. Personal-data reads (contacts, leads, tickets, activities) are
audited into the hash chain.

### Added — production-readiness hardening (CRM-T30, T31, T33, T34, T35, 2026-10-10)

Production boot refuses to start with `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH` off
(`CONTACT_RELATIONSHIP_MANAGEMENT_ALLOW_INSECURE=1` overrides). `audit_logs` is now a tamper-evident hash
chain with an append-only trigger and `GET /api/audits/verify`
(migration `m20261010_000008_audit_chain`). `config/production.yaml` adds
security headers, a closed CORS list and no `x-powered-by`, and its SMTP
credentials no longer break parsing when empty. `deny.toml`, a hardened
`Containerfile`, and a CI `supply-chain` stage (audit, deny, SBOM).

### Added — optional Keycloak bearer acceptance; PASETO is now a feature (KC-1, 2026-09-29)

`keycloak` cargo feature (off by default): the blanket guard and the
`AuthUser` / `MaybeAuthUser` extractors also accept an
`Authorization: Bearer <Keycloak access token>`, verified by
`authentication-verifier`'s `keycloak` module and mapped onto the same
`Claims`, so ABAC, masking and audit are unchanged. Configured by
`CONTACT_RELATIONSHIP_MANAGEMENT_KEYCLOAK_URL` / `_REALM` / `_AUDIENCES` / `_ROLE_MAP[_FILE]` /
`_REQUIRE_VERIFIED_EMAIL`; unset URL => off; a malformed configuration logs
an error and leaves Keycloak off (fail-closed, service still boots). A token
beginning `v4.` is a PASETO; anything else is offered to Keycloak. An
unmapped Keycloak role grants nothing. New `auth::request_claims` and
`auth::enforce_request` (async) are what the middleware and extractors use;
the sync `enforce` / `bearer_claims` remain for the PASETO tests.

PASETO verification (`Verifier`, the boot key fetch, the rotation refresh)
moved behind the `paseto` feature, **on by default**, so a default build is
unchanged. `--no-default-features --features keycloak` builds a service with
no PASETO code. New `tests/keycloak_guard.rs` (DB-free) pushes real RS256
Keycloak-shaped tokens, served by a local OIDC provider
(`authentication_verifier::test_idp`), through the real guard: editor may
read/write but not delete/merge, admin may, unmapped roles are read-only,
expired / wrong-audience / garbage / PASETO-shaped-junk are 401. See
`agents/share/runbooks/keycloak-sso.md`.

### Fixed — record-level ABAC wired into the contact/deal handlers (CRM-T24)

`auth::deal_resource_attrs`/`auth::contact_resource_attrs` were defined
and unit-tested but `authorize_record` was called only from
`controllers/privacy.rs` (subject-access/erase) — the deal and contact
read/write handlers ran no record-level check at all. `get_contact` and
`list_contacts` (via a new `readable_contacts` helper, omitting a
denied row per invariant 5) now call `authorize_record` and, on a
`mask` obligation, redact `preferred_channel` through a new
`auth::mask_text_json` (a text-placeholder sibling of the existing
amount-nulling `auth::mask_json`); `repoint_contact` gates its write
the same way. `list_deals` (via a new `readable_deals` helper) and
`deal_stage`/`reopen_deal` do the equivalent for deals, redacting
`amount_minor`. New unit test `mask_text_json_redacts_text_keeps_structure`;
`tests/enforcement.rs` gained an owner-vs-non-owner,
masked-vs-unmasked scenario for one deal and one contact endpoint.
`get_contact`'s bundled activities/deals/tickets rows, and the
forecast/ROI fields CRM-T22 also named, are explicitly left out of
this change (documented, not silent). See spec/tasks.md CRM-T24.

### Added — `require_ref` test coverage for Worker and Organization (CRM-T25)

`src/validation.rs`'s `ref_rules` unit test only ever exercised
`EntityType::Person`, even though `controllers/sales.rs`,
`support.rs`, and `relationships.rs` all call the shared `require_ref`
helper with `EntityType::Worker`/`::Organization` too. New
`ref_rules_wrong_type_worker_and_organization` test pins both the
wrong-type rejection and the matching-type acceptance for each. See
`../spec/tasks.md` CRM-T25.

### Added — declared MSRV (Rust 1.95)

- `Cargo.toml` now declares `rust-version = "1.95"`, the repository's
  **current stable minus three** floor
  (`spec/rust-msrv-n-minus-3/index.md`). Sourced from `ci/msrv.txt` and
  enforced by `scripts/ci-check.sh msrv`, which asserts the declared
  value matches that file and then compiles the crate — `--all-targets`,
  so benches and tests count — against the 1.95 toolchain. Behaviour is
  unchanged; what changes is that the floor is now a checked claim
  rather than an unstated assumption.
  *(Corrected 2026-09-06: `Cargo.toml` now declares `rust-version =
  "1.96"`, matching `ci/msrv.txt` and the repository's current **N-2**
  policy (`spec/rust-msrv-n-minus-2/index.md`) — the policy tightened
  from N-3 to N-2 after this entry was written. No behaviour change;
  `Cargo.toml`, `ci/msrv.txt`, and `scripts/ci-check.sh msrv` already
  agreed on 1.96 before this correction.)*

### Changed — loco-rs 1.0.1 (2026-08-02)

- **loco-rs 0.16 → 1.0.1**: sea-orm 1.1 → 2.0, sea-orm-migration →
  2.0, sea-query → 1.0. No feature-list changes (default feature set).
- **`ColType::PkAuto` now generates a 64-bit primary key.** Of this
  crate's ~23 tables, exactly one (`audit_logs`) goes through loco's
  schema DSL and moves from `i32` to `i64`; the relationships, sales,
  marketing, support, engagement, and `event_outbox` tables are all
  created with raw SQL and stay `i32` — same split as the sibling
  consumer apps.
- A `useless_conversion` in `src/models/event_outbox.rs` and a
  pre-existing `needless_borrows_for_generic_args` in
  `src/controllers/mod.rs`, both surfaced by the same clippy run.
- No behavioural change; verified with the full DB-gated suite (8
  tests, unchanged count) against a freshly migrated Postgres 18.

### Added — engagement / partnerships / confederation (CRM-T20, 2026-07-20)

- Declared stakeholder typing (role + power–interest 1–5 on contacts;
  role on accounts), recorded activity sentiment, the forward-only
  partnership lifecycle, per-account memberships, and working groups
  with derived activity feeds (`controllers/engagement.rs`).
- Nine new derived views (`controllers/insights.rs`): cadence,
  engagement workload, the audit-derived pipeline funnel, member
  health, consent-by-account, the stakeholder register + grid, the
  partnership register, membership renewals; follow-ups gains a
  `kind` filter (renewals convention).

### Added — insight views (CRM-T19, 2026-07-20)

- `controllers/insights.rs`: stale-deal aging (from stage-change
  audits), follow-ups (overdue + 30-day horizon), pipeline-hygiene
  findings, the period executive pack (per-currency won value never
  merged), the stored forecast-trend series (no interpolation), the
  SLA breach register + per-assignee workload, and the DPO view
  (consent coverage + withdrawals + per-source counts +
  duplicate-contact hygiene). All ETag-conditional with `as_of`.

### Added

- 2026-07-18 — CRM-T1–T16 implementation round: full Loco service
  (copy-adapted from the WPM service). 6 migrations / 19 tables,
  pure `rules/` core (lifecycle machines, deterministic lead scoring
  with breakdown, forecast/ROI/CLV/win-rate with per-currency
  honesty, SLA derivation, consent-gated segment evaluation), five
  module controllers (relationships / sales / marketing / support /
  dashboards) + audits/docs/metrics, offline PASETO + ABAC with
  `resource.owner` `$sub` ownership + amount masking,
  ETag-conditional dashboards, idempotent nurture advance + SLA
  sweep, simulated campaign send (consent re-checked at send time),
  seed task. 62 unit + 5 request + 1 enforcement tests green against
  Postgres 18; clippy-pedantic clean; live smoke verified.

- 2026-07-18 — CRM-T0 specification round: cross-cutting spec
  (`../spec/`) with the four-module domain, SDD trio
  (requirements CRM-R1–R17, design CRM-D1–D12, tasks CRM-T*), and
  this edition's doc scaffold. No code yet.
