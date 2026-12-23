# Plan — production readiness for medical and governmental organizations

Assessed 2026-10-10 against the repository as of commit `1d8909b`.
Companion to [tasks.md](tasks.md) (the CRM-T30–T44 rows) and
[regulatory.md](regulatory.md). This is an engineering assessment, not a
legal or accreditation opinion.

## Review, 2026-12-11

Still **not ready**. This review adds to the one of 2026-12-10 below, whose table still holds; it re-assessed only
what changed on branch `prod-readiness-20261210` (32 commits on `a0c1238`, not pushed).

Done, each with its limits in its task:

- **Read audit (CRM-T281).** Every `GET` under `/api` writes an audit row on what it read or is listed with why not:
  a census test over the published routes, a unit test that places each of the 47 reads about one record, and a
  request test that reads the 28 audited in their handlers on real records and counts the rows. Open: the two
  notification reads, the reader's address, the SIEM stream.
- **Write audit (CRM-T343).** A change under `/api` that succeeds without an audit row, on a route not listed with a
  reason, is counted (`writes_without_audit_total`) and, in the database tests, refused. The whole request suite
  passes that way and reaches 128 of the 134 write routes. It found a preferences link audited as a read, now fixed.
  Open: nurture and campaign messages are in the delivery ledger, not the audit trail.
- **Duplicate sends (CRM-T395, part).** Only the latest claim of a campaign delivery can hand it off, settle it or
  release it, and the abandonment clock runs from the hand-off. A delivery whose outcome is unknown (a send longer
  than ten minutes, or a worker lost after the provider accepted) is sent again only by a campaign set to `resend`;
  a new campaign is `do_not_resend` unless it asks (CRM-T380, decided by the owner on 2026-12-13).
- **Operations.** Jobs waiting for review are listed for an administrator in the API and the web UI (CRM-T384);
  answers counted by the organization's days name their zone (CRM-T383); example Prometheus alert rules are shipped
  and held to the metrics that exist.
- **Newcomers.** A tutorial for first calls to the API (CRM-T408), run end to end through `podman compose up --build`;
  three more FAQ answers; the compliance mapping and supplier pack say what the read audit covers.

**Checks run:** five full gate runs (`scripts/ci-services.sh run all`), the last on `41fe0ef`; every stage passed
in it but `supply-chain`, which fails on `lettre` (CRM-T400). The three commits after it had their request,
unit, `fmt`, `clippy` and query-cache checks, not a full gate run. Two browser failures in the third run came from
a second browser run of mine sharing its port, not from the code: the fourth run, with nothing beside it, passed.

**Not verified:** nothing against a real mail provider, identity provider or device; the example alert rules were not
loaded into Prometheus or checked with `promtool`; the tutorial was not run from a fresh clone of the published
repository; the `/jobs` page was not seen against a running service; mutation tests and benchmarks were not run.

What is left, with what each waits on, is [tasks.md, "Remaining work, 2026-12-11"](tasks.md#remaining-work-2026-12-11).

## Review, 2026-12-10

Still **not ready**. This review reads the open rows of [tasks.md](tasks.md) and the audit of 2026-12-03 in
`docs/audits/`; it re-assessed only the rows it closed. The other rows are listed as the task queue states them.

Closed on 2026-12-10, each with its limits in its task: a cancelled campaign stays cancelled and stops at the next
message (CRM-T394); a send goes on while contacts it has not tried remain (CRM-T396); quota amounts travel as exact text
(CRM-T398); the erasure statement that no check read is a checked query (CRM-T406); Woodpecker runs no unpinned installer
(CRM-T401); relative links are checked again (CRM-T405). Part done: one insert per campaign batch (CRM-T399).

| Before | Open work | What it waits on |
|---|---|---|
| Any real mail | Deliveries are claimed one at a time (CRM-T395, done 2026-12-18; not run with two worker processes or a real provider); a `resend` campaign can mail one person twice by design when an outcome is unknown (CRM-T380) | Engineering |
| Any real mail | `lettre` 0.11.26 for five advisories, among them SMTP command and header injection (CRM-T400) | The two-day publish-age window, which ends 2026-12-11, or the owner's override |
| Any real mail | Jobs left `needs_review` are counted and listed but cannot be released (CRM-T384); what erasure does to a suppression (CRM-T379); consent purposes for care messages (CRM-T330) | Engineering for the first (CRM-T380 is decided); the owner's decision for the second; a deployer's legal review for the third |
| Any real mail | A real provider, a processor agreement and the lawful-basis review (CRM-T39, CRM-G2) | A vendor and legal work, not code |
| Any real personal data | Record-level access on tickets (CRM-T321, CRM-T326) and on accounts (CRM-T403) | Tickets: engineering. Accounts: the owner's decision on the attributes |
| Any real personal data | Federated sign-in with MFA (CRM-T277), the persona matrix over every route (CRM-T278), the remaining sealed columns and KMS keys (CRM-T279), the reader's address on audit rows (CRM-T281; the stream to a SIEM is built and not tried with a real one; every `GET` route now writes an audit row or is listed with why not, and the two notification reads are open) | Engineering, then a deployment's own evidence (CRM-G1) |
| Any real personal data on a phone | Android binds server, token and session together (CRM-T387) and guards sign-in discovery (CRM-T390) | Engineering |
| A regulated buyer | Independent penetration test and risk analysis (CRM-T42); manual accessibility audit with assistive technology (CRM-T48); intended-use statement and clinical safety pack (CRM-T338) | People outside the project |

**Decisions needed from the owner:** the account attributes for CRM-T403; when a running campaign admits newly eligible
contacts (CRM-T399); whether to take `lettre` before the window ends (CRM-T400); the review and date of
`AI_STATEMENT.md` (CRM-T407).

**Not verified in this review:** nothing was run against a real mail provider, a real identity provider or a device;
two concurrent send workers were not run; coverage, the browser suites, the mutation tests and the supply-chain stage
were not run on these changes; the Woodpecker pipeline was not run on Codeberg.

## Worldwide readiness review, 2026-11-19

This checkout has automated coverage for the locale catalogues, currency exponents and request
authorization. A deployment still needs to demonstrate who can see real contact data and who may
receive mail. Those two decisions take priority over adding more features.

| Priority | Evidence from this checkout | Action and acceptance |
|---|---|---|
| Before using real contact data or sending mail | CRM-G1 and CRM-G2 still require evidence from the actual deployment. The UI translation register still lists machine drafts. CRM-T48 is open for keyboard, screen reader and zoom testing. | Exercise the deployment's persona matrix, obtain the consent and retention review for its recipients, and record speaker and assistive-technology findings for the languages offered. Use the existing gates and CRM-T48. |
| Correct financial input | The deal editor stripped misplaced group separators. The FX form converted decimal text through a JavaScript number before sending it to a service that accepts plain decimals down to one billionth. | CRM-T268 covers locale grouping, digits, and the exact request sent by each form. See [worldwide.md](worldwide.md#entering-amounts-and-rates-crm-r50-crm-r95-crm-d19). |
| Preserve large deal amounts | CRM-T269 adds an exact decimal-string companion to deal reads and edits while retaining the numeric field for compatible clients. Unit, browser and request tests cover the signed 64-bit maximum and a name-only edit. | Publish the contract with the next service and UI release; clients with exact integers should prefer `amount_minor_text`. |
| Match telephone numbers across scripts | CRM-T270 now covers all 770 Unicode 18.0 decimal digits in the matcher. The service manifest still selects the published 0.2.1 release. | Publish the corrected matcher, update the service dependency and lockfile, and verify the service against the released crate before rebuilding its image. |
| Avoid false duplicate advice for national numbers | CRM-T271 preserves leading zeros for two national numbers with no calling code. CRM-T273 shows that an unconfigured national-to-international suffix cannot distinguish same and different lines, and now scores it as partial evidence. | Publish the matcher, update the service dependency, and calibrate with locally reviewed pairs before relying on duplicate advice automatically. |
| Keep test depth from regressing | Executable-line coverage is 95.04% in the merged service census and 98.47% in the matcher. In the UI it is 55.94% of all source lines (CRM-T424); the 95.03% given here before counted only the files a test loaded. | Keep the line floors in CI, and raise the UI's as its pages get unit tests. Continue raising branch/function depth through behavior tests, prioritizing provider failures, nurture scheduling and upstream-client contracts rather than excluding hard-to-reach code (CRM-T273–CRM-T275). |

## Verdict

**Not ready.** The software is honest demo software and says so. Its design
is a good base (consent-first send path, ABAC with record-level checks on the
main handlers, audit-in-transaction, subject access/erasure/retention,
minimal PII, DB-free rule core, `forbid(unsafe_code)`), but major medical
(HIPAA, NHS DSPT / DCB0129, GDPR special-category) and governmental
(FedRAMP / NIST SP 800-53, UK Cyber Essentials Plus / GovAssure, ISO 27001,
WCAG 2.2 AA / Section 508 / EN 301 549) buyers would fail it today on the
gaps below. Most gaps are known and stated in [auth.md](auth.md); several
others were found in this assessment. The schemes named are US, UK, EU and
international ones; a buyer elsewhere would bring its own country's schemes,
which are *not yet read* ([the register by region](regulatory.md#the-register-by-region)).

## What is already strong

| Area | Evidence |
|---|---|
| Authorization model | ABAC personas, record-level `authorize_record` on contact/deal reads and writes, destructive-action classification |
| Authentication | Offline PASETO v4.public, optional Keycloak/OIDC, key rotation, no JWT dependency |
| Privacy by design | URN wrappers, consent history append-only, subject access, erasure, retention sweep |
| Audit | Mutation audit rows commit with the mutation; outbox events |
| Engineering hygiene | No `unsafe`, clippy pedantic, lockfiles, CI on two providers, 100+ tests |

## Gap register

Severity: **B** blocks any non-demo deployment; **H** blocks regulated buyers;
**M** expected by procurement checklists.

| # | Gap | Sev | Task |
|---|---|---|---|
| 1 | `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH` defaults **off**; the service boots wide open in production with no warning | B | T30 |
| 2 | Audit rows are plain inserts: anyone with DB write access can alter or delete history undetected (HIPAA §164.312(b)/(c), NIST AU-9/AU-10) | H | T31 |
| 3 | `mask` obligation not applied to forecast values, campaign ROI/cost, or the activities/deals/tickets bundled in `get_contact` | H | T32 |
| 4 | No security response headers on the service or the UI; production CORS is `enable: true` with no origin list | H | T33 |
| 5 | No dependency-vulnerability, licence, or SBOM gate in CI | H | T34 |
| 6 | No hardened container image (non-root, read-only rootfs, pinned digests) | M | T35 |
| 7 | No control mapping, DPIA template, or operations runbook (backup/restore, key management, encryption at rest, incident response, logging retention) | H | T36 |
| 8 | No accessibility gate (WCAG 2.2 AA / Section 508) | H | T37 |
| 9 | `/api/audits*`, `/api/events/recent`, `/api/retention` are readable by any caller that clears the coarse read gate; `/metrics.prom` and OpenAPI are unauthenticated | H | T38 |
| 10 | Real send path (ESP adapter), processor agreements, bounce/complaint handling absent | B | T39 |
| 11 | Reads of personal data are not audited (spec claims sensitive reads are; only the consent-history read is) | H | T40 |
| 12 | Field-level encryption now covers two columns with local keys; no KMS integration and other columns are plaintext at the field level | M | T41 |
| 13 | No independent penetration test, risk analysis, or accreditation evidence | B | T42 |
| 14 | No rate limiting or lockout; no UI idle-session timeout or re-authentication for destructive actions | M | T43 |
| 15 | Break-glass / emergency access with mandatory reason and after-the-fact review absent | M | T44 |
| 16 | The service is a demo with synthetic data and no clinical or case content; a medical buyer must also decide whether CRM data about patients is PHI in their context | — | scope note below |

## Phases

1. **Fail safe (T30, T31, T33, T34)** — make the unsafe default impossible,
   make the audit trail tamper-evident, add headers and supply-chain gates.
   All code-side; implemented 2026-10-10.
2. **Evidence (T35, T36, T37)** — container hardening, control mapping and
   runbooks, accessibility gate. Implemented 2026-10-10.
3. **Complete the access model (T32, T38, T40, T43, T44)** — masking,
   admin-only operational reads, and read auditing landed 2026-10-10 with
   stated limits (insights unmasked). Rate
   limits and idle sign-out (T43) landed too, without step-up re-auth.
   Break-glass (T44) landed with stated defaults, API and UI.
4. **Real-world exposure (T39, T41, T42)** — ESP integration and contracts,
   field-level encryption with a KMS, independent test and accreditation.
   Open: external parties and legal work, not code.

## Scope note

This CRM stores relationship data, not clinical records. A hospital or health
department that records patients as contacts, or a government body that
records citizens as contacts, takes on the special-category and public-sector
duties for that data. The deployer decides that classification; the plan above
is written to the stricter reading.

---

## Plan — new capabilities and code quality

Researched 2026-10-21 against commit `331478a`. Companion to the CRM-T75 to
CRM-T104 rows in [tasks.md](tasks.md). Nothing here is built yet. Each
capability needs a new requirement (proposed ids CRM-R28 onward) written with
its code and tests, under the three-part rule.

### How this was researched

- **Code quality:** a read-only pass over the service, matcher and UI.
  Clippy at the default level is clean on both crates, including the
  `--no-default-features --features keycloak` build. A pedantic pass gives no
  pedantic-group warnings. With nursery and restriction lints on, there are 146
  warnings. `cargo machete` and `cargo tree -d` were run. In the UI,
  `svelte-check` (0 errors), vitest (107 of 107) and prettier were run.
  **Not run:** the DB-backed tests, Playwright, `cargo audit`/`deny` and
  `cargo outdated`.
- **Capabilities:** compared with the current documentation of Twenty,
  EspoCRM, SuiteCRM, Krayin, HubSpot, Salesforce, Pipedrive, Attio and Folk.
  Sources are cited in each task. Some are third-party guides, and those are
  marked; check them against the vendor's own docs before quoting them in the
  spec.

### Baseline: already good

- **Rust:** no `unwrap`, `panic!`, `todo!` or TODO comments outside tests.
- **UI:** no legacy Svelte (`$:`, `export let`, stores, `on:`, `<slot>`), no
  `any`, no `@ts-ignore`.
- **i18n:** all 8 locales have the same 330 keys, and every key the code uses
  is defined.
- **Dependabot** covers Cargo, npm, both images and the Actions.

### Code quality findings

| # | Finding | Evidence | Size | Task |
|---|---|---|---|---|
| Q1 | No lint configuration, so the code is pedantic-clean by habit, not by gate | service `Cargo.toml` has no `[lints]`; 17 hand-placed `#[allow]`s | S | T75 |
| Q2 | Write-path boilerplate repeated across controllers | 54 `Audit::record`, 46 `ctx.db.begin()`, 79 `DeletedAt.is_null()` filters, 51 `parse_pid` | M | T76 |
| Q3 | Long handlers mix validation, transaction, audit, outbox and metrics | `idempotency_mw` 185 lines, `unmerge` 165, `lead_status` 129, `merge` 113 | L | T77 |
| Q4 | Configuration read from the environment into about 17 global `OnceLock`s | 29 `env::var` calls; tests use 22 `set_var`; enforcement tests need their own process | M/L | T78 |
| Q5 | Errors are `String`s, and the 422 joins problems with `"; "` | 27 `Result<_, String>`; four error shapes reshaped by one middleware (`src/problem.rs`) | M | T79 |
| Q6 | Insight endpoints load whole tables into memory | `live!` macro: 23 unbounded `.all(db)`; contact detail loads all related rows | M | T80 |
| Q7 | Display-name cache never expires and has no size limit | `src/clients.rs:50-80` | S | T81 |
| Q8 | Middlewares and the largest controllers have no unit tests | `app.rs` (760 lines, 6 middlewares) has no tests; `relationships.rs`, `sales.rs`, `campaign.rs` none | M | T82 |
| Q9 | OpenAPI is hand-written and responses are untyped `json!` | `openapi.rs` 520 lines, `openapi_schemas.rs` 741 lines, 129 `json!` in controllers | L | T83 |
| Q10 | Unused and duplicate dependencies; the service tests the published matcher, not the one in the repo | `tracing-subscriber` unused; `sqlx-sqlite` enabled but never used; reqwest 0.12 and 0.13 both present; service pins matcher 0.1.1 while the repo has 0.1.2 | S | T84 |
| Q11 | Dead and stale configuration and references | `auth.jwt` and `JWT_SECRET` with Loco's JWT feature off; `deny.toml` `allow-git` with no git sources; 12 links to a missing `agents/share/` | S | T85 |
| Q12 | Text copied from another project | UI `package.json` description says "ward whiteboards, bed management"; `clients.rs` and `streaming.rs` describe WPM. ("Main X" itself is the family's name, so it is not a mistake.) | S | T86 |
| Q13 | Matcher's public API is not `#[non_exhaustive]`, and CI has no semver check | 0 `non_exhaustive`; `ConfigError(pub String)`; three published versions in two days | S/M | T87 |
| Q14 | Matcher has no benchmarks, no pedantic lints, and no supply-chain gate | no `benches/`; `BENCHMARKS.md` says none exist | S/M | T88 |
| Q15 | The UI ships all 8 locales in one bundle | `i18n.svelte.ts` is 3,320 lines; the chunk is 52 KB gzipped; 19 de-de values identical to English | M | T89 |
| Q16 | Pages fetch in `$effect` instead of `load`, with no cancellation | 28 `$effect`s; 11 `void (async…)()`; 36 copies of the same error idiom; 0 `AbortController` | M | T90 |
| Q17 | The SvelteKit migration is unfinished | `MIGRATION_TASKS.md` has 10 open boxes; `src/env.ts` falls back to `""` silently; `$lib` and `#lib` imports are mixed | S | T91 |
| Q18 | The demo tour was on by default, and every visitor shared one fixed session id and one copy of the data | Closed by CRM-T92: explicit `CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR=on`, random per-visitor sessions and a 200-copy LRU cap | S | T92 |
| Q19 | No component tests; the API client is hand-written | `@testing-library/svelte` installed but unused; `api/crm.ts` 911 lines; a vitest `deps.inline` regex that matches nothing | M | T93 |
| Q20 | CI gates were missing | Closed by CRM-T94: 95% coverage floors, changed-line and weekly mutation tests, browser suites, lint, supply-chain checks, least-privilege workflows and Node 26 now share one entry point | M | T94 |

**Order:** the small gates and cleanups (T75, T84 to T87, T91, T92, T94)
landed first so that later changes cannot regress. Then the service structure
(T76, T78, T79, T82), then the larger rewrites (T77, T80, T83) and the UI
(T89, T90, T93).

### New capability candidates

These are ranked by value and by how much they reuse what already exists.
**Conflict** means the item clashes with [scope.md](scope.md) or with the
boundary between this service and the family's other services.

| # | Capability | Reuses | Size | Value | Task |
|---|---|---|---|---|---|
| C1 | Outbound webhooks, signed (Standard Webhooks), relayed from the event outbox | `event_outbox`, ABAC | M | H | T95 |
| C2 | Consent per purpose, a `pending` state, double opt-in, a preference page | CRM-R6, unsubscribe tokens, merge consent rule | M | H | T96 |
| C3 | MCP server for AI agents, read-only by default, under the caller's own ABAC, audited | OpenAPI, `llms.json`, idempotency, dry runs | M | H | T97 |
| C4 | Public web form that creates a lead, with consent `pending` | C2, rate limiting | M | H | T98 |
| C5 | Tasks with an assignee, reminders, and an in-app notifications inbox | task activities, `bg_pg`, SLA sweep | M | H | T99 |
| C6 | Server-side search (PostgreSQL full-text search plus `pg_trgm`), filtered by ABAC | CRM-R22 | M | H | T100 |
| C7 | CSV import of leads: column mapping, dry run, duplicate advice, undo | matcher, export, merge ledger pattern | M/L | H | T101 |
| C8 | Saved views on the main lists, using the segment filter language | CRM-R7 | S/M | M | T102 |
| C9 | Email templates with a closed set of merge tokens, a preview, and an unsubscribe link that cannot be removed | nurture steps | S/M | M | T103 |
| C10 | Explainable workflow rules (trigger, condition, action) from a closed set of actions, with a run log | C1, C5, nurture scheduler | L | M/H | T104 |

**Later, after the above:** @mentions in notes (needs C5 and a worker
directory); typed custom fields, where each field declares its sensitivity
for masking, encryption, subject access and erasure (L); file attachments,
which need object storage and a malware-scan hook; a live event stream over
server-sent events for the board and inbox; an opt-in AI timeline summary
built from masked input that cites the activity ids it used (rules stay the
basis for next-best-action); A/B tests for campaigns (meaningless while sends
are simulated, so report both arms with no declared winner).

**Out of scope or owned elsewhere:**

- **Conflicts with [scope.md](scope.md):** quotes, products and price books
  (CPQ is out of scope); territories and quotas (already on the
  [roadmap](roadmap.md)).
- **Owned by other services:** SCIM (the authentication and worker
  services); duplicate resolution of people and email or calendar sync (the
  CRM holds no email addresses, and contacts come from the person service).
- **Low value or against the principles:** GraphQL (duplicates the OpenAPI
  REST surface); third-party data enrichment (against consent-first and
  synthetic data); an offline mobile copy (complicates erasure and masking).

**Order:** C1, C2 and C3 first, because they reuse the outbox, ABAC and
consent machinery and none depends on another. C4 needs C2. C10 needs C1 and
C5.

### Limits of this research

The code findings are counts and line references from one read-only pass, not
a review of every function. Sizes are guesses. The capability survey reads
vendors' documentation, not their products, and says nothing about real users
of this CRM. Each task re-checks its finding before work starts.

## Lessons from an independent review, 2026-11-24

Assessment and advice are in [lessons/20261124/index.md](lessons/20261124/index.md); the tasks are CRM-T313 to CRM-T324 in
[tasks.md](tasks.md). The source is anonymous on purpose: name no organization, person, or figure from it anywhere.
**Proposed, nothing built.** Assessed by reading: F1 was re-checked against `update_article` (it overwrites the body and
keeps no earlier text); F2 to F4 and the ticket findings are as the file states, checked on 2026-11-24 at `36bf46c`.

| Order | Work | Why now |
|---|---|---|
| 1 | Fix the four places the specification promises what the code does not (F1 to F4) | A written promise that is not kept is the finding the review turns on; each is small |
| 2 | Ticket movement history and reopen history (idea 2) | History not recorded now cannot be rebuilt later |
| 3 | Outcome and told-on (idea 1), then themes (idea 3) | The core of "answered, not just responded to" |
| 4 | Leadership pack outcomes (idea 6) | Small once 1 to 3 exist |
| 5 | Purpose and scope change, then commitments, ownership, contact load, engagement, networks, account teams | The owner decided on 2026-11-24 that CRM covers partner and public engagement; the specification still describes a commercial model |
| 6 | Record-level access on tickets | Independent of the rest; needed before any sensitive use |

**Decisions needed from the owner** (they gate tasks, not the whole list): whether a ticket carries an outcome the contact
can read; whether ownership periods may be kept and for how long; whether F4 is a fault or the privacy rule working.
Promotion and engagement need separate consent purposes. Not advised: a trust or health score, staff as contacts, a review
register, themes found by a model, measures of individual agents.

## Lessons from a public roadmap-editor repository, 2026-11-29

Assessment is in [lessons/20261129/index.md](lessons/20261129/index.md); the tasks are CRM-T347 to CRM-T352 in
[tasks.md](tasks.md). The source is anonymous on purpose: name no organization, repository or person from it. **CRM-T347 to T352 are done (T352 only counts).** Read from commit messages and eight commit bodies, not line by line.

| Order | Work | Why now |
|---|---|---|
| 1 | Replace fixed test pauses and census them out (T347, done) | A guess about speed flakes on a loaded machine |
| 2 | Route decision census, read-only `GET` proof, uniform rejection (T348 to T350) | Small checks that catch a security regression early |
| 3 | Token validation review (T351), then the raw SQL count (T352) | Review work; each may find nothing |

Decision needed from the owner: none. The tasks only tighten existing guarantees.

## Local-first CI/CD (2026-11-04)

Research and advice are in [local-ci-cd.md](local-ci-cd.md); the tasks are CRM-T184 to CRM-T192 in [tasks.md](tasks.md). CRM already has the entry point (`scripts/ci-check.sh`) and a Woodpecker file that calls it, so its remaining work is a local container helper, a pre-push gate, an attestation and a second remote. Not taken: `act` as the plan, a Forgejo runner, a GitHub self-hosted runner.
