# Authentication & authorization

The family stack unchanged
([authentication-sessions](../../agents/share/authentication-sessions.md),
[authorization-attributes](../../agents/share/authorization-attributes.md)):
cookie sessions + BFF for humans, offline PASETO v4.public for
services, blanket guard `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH` (default **off** — the
family activation gate; activate before any real exposure), shared
ABAC engine.

## The UI's calls to the authentication service

The UI's server makes four calls to the authentication service at `AUTH_API_URL`: request a magic link, verify one,
exchange the session for a token (on every proxied API call), and sign out. They are server-to-server, so they send no
`Origin`: they use the platform's `fetch`, not SvelteKit's, which sets `Origin` to the UI on a request to another origin.
A service on axa 0.13 refuses a write whose `Origin` is not its own host when there is no `Sec-Fetch-Site`, so that
header would turn the token exchange and sign-out into `403`s (CRM-T240; the same fault in the API proxy is CRM-T237).

The authentication service gives each session a synchroniser token, in `__Host-mxi_csrf` beside
`__Host-mxi_session`, and answers `403` to a token exchange that does not send it back as `X-CSRF-Token`
(CRM-T540). The UI's server keeps both cookies on its own origin, `HttpOnly`, and sends both on every exchange,
including the one that precedes sign-out, so that signing out revokes the session at the authentication service
and not only in the browser. A session that signed in before the token was kept cannot be exchanged, and its
holder signs in again.

## Signing in by link, federation-only mode, and signing out when idle

Setting `PUBLIC_FEDERATION_ONLY=true` in the Svelte UI disables the magic-link form, hides the demo tour hint and
returns `403` on `POST /signin`, so only federated OIDC sign-in (`/signin/sso`, enabled with
`PUBLIC_OIDC_SIGNIN_ENABLED=true`) is offered (CRM-T277, CRM-R100). `/verify` stays open: the authentication
service ends single sign-on by sending the browser to `/verify?token=…`, and closing it would refuse every
federated sign-in (CRM-T542).

The UI cannot tell a token from single sign-on from one sent by e-mail. A federation-only deployment therefore also
sets `AUTH_MAGIC_LINK_ENABLED=false` on the authentication service, which then issues no e-mailed link to any
application.

Both sign-in switches are read once, at start: `true`, `1`, `yes` or `on` is on; `false`, `0`, `no`, `off`, blank
or unset is off; case and surrounding space are ignored. Any other value stops the UI server from starting, so that
a misspelt switch is never read as off (CRM-T543).

In the Rust service, `CONTACT_RELATIONSHIP_MANAGEMENT_GROUP_PERSONA_MAP` accepts a JSON object mapping exact directory
group names (matched against `claims.attrs["groups"]`) to ABAC persona attributes (for example
`{"entra-crm-managers":{"manager":["true"]}}`). Reserved attribute keys (`groups`, `svc`, `env.*`, `resource.*`) and
malformed JSON are rejected at start-up; unmapped groups grant nothing (CRM-T277, CRM-R100).

With Keycloak, the groups are the token's `groups` claim: add a Group Membership mapper with that claim name to the
client, and write each name in the map exactly as the token carries it (with the mapper's full group path on, that is
`/parent/child`). A token without the claim gets nothing from the map; a claim that is not a list of names is refused
(`401`).

The service's on/off settings (`CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH`, `PROTECT_OPERATIONAL`,
`ALLOW_INSECURE`, `REQUIRE_FIELD_ENCRYPTION`, `REDIS_ALLOW_INSECURE`, `MCP_WRITES`, `PUBLIC_KB`,
`SMTP_ACCEPT_INVALID_CERTS` and `MAIL_ALLOW_PRODUCTION`, all with that prefix) take `1`, `true`, `yes` or `on`, or
`0`, `false`, `no` or `off`, in any case; unset and blank are off. `WRITE_AUDIT` takes `strict` or nothing. Any
other value stops start-up with the setting's name, so that a mistyped switch is not read as off.

Opening the e-mailed link (`/verify?token=…`) shows a page with a **Sign in** button and does nothing else. Pressing it
posts the token to the UI's server, which exchanges it and sets the session cookie. If the authentication service could
not be reached the button stays, because the link has not been used (CRM-T424).

A browser's tabs share one session. The UI signs out after a quiet period (CRM-T43) counted from the last activity in
**any** of its tabs, which tell each other of activity over a `BroadcastChannel`; it carries a time and stores nothing. The
clock decides, not the timer: a computer that slept through the period is signed out at the next input. In a browser
without `BroadcastChannel` each tab counts alone, as before.

## Personas as policy (not code)

One API; four typical policy personas expressed over `attrs`:

| Persona | Typical rules |
|---|---|
| **rep** | own contacts/leads/deals/activities (`resource.owner = $sub` ownership template); read team accounts |
| **sales manager** | team-wide pipeline + forecast + reassign, scoped by `resource.owner` / team attrs |
| **marketing** | campaigns, segments, nurture, consent views; read-only pipeline |
| **support** | tickets, KB, SLA views; read contacts/accounts |

## Record-level attributes

Handlers derive these for the second ABAC pass (`src/auth/records.rs`). `resource.owner` is the bare id of the
owner's `person:` URN, the form a sign-in subject takes, so a `$sub` rule scopes a record to its owner (CRM-D18);
`resource.owner_ref` is the URN as stored. An unowned record has neither.

| Record | Attributes | What `mask` hides |
|---|---|---|
| contact | `owner`, `owner_ref`, `status` | channel details |
| deal | `owner`, `owner_ref`, `status` (`open`, `won`, `lost`) | amounts |
| lead (AG-18) | `owner`, `owner_ref`, `status`, `source` | email address and its domain |
| account (CRM-T403) | `owner`, `owner_ref`, `tier` (`prospect`, `customer`, `partner`, `former`) | personal and sensitive custom field values, and its files |
| ticket (CRM-T321, CRM-T326) | `owner` and `owner_ref` from the assignee, `team`, `status`, `priority`, `channel` | title, activity summaries |

A record bundled in another's detail (a contact's deals and tickets) takes its own decision as well as the
containing record's. A list the policy filters row by row fills each page from rows the caller may see, reading on up to ten pages' worth
a request (CRM-T326), so a short page does not say that rows were hidden. A count of tickets (dashboards and insights, the executive pack's resolved tickets included, and the report builder: CRM-T443) leaves out the tickets the caller may not read; the service's
own `tickets_open` metric does not. A total of deals leaves out the deals the caller may not read, and so does the count beside it (owner's decision,
2026-12-19): account CLV, attribution, the campaign funnel, the sales dashboard with its win rate, the live forecast, the executive pack,
territory revenue and the report builder (CRM-T443). A count of leads or contacts leaves out those the caller may not read (owner's decision, 2026-12-24; CRM-T444): reports, the
executive pack's new leads, the campaign funnel, and consent events and withdrawals wherever they are counted. Quota and team attainment are not totals to shorten: they state what a worker is paid, so they are refused (`403`, error
`hidden_deals`) to a caller they would credit with a deal it may not read (owner's decision, 2026-12-24; CRM-T445). The service's own `deals_open` metric does not; it is counted for each scrape. A count of activities (the activity dashboard and the executive pack) leaves out those on a record the caller may not read. An activity follows its subject: the activity feed leaves out activities whose subject the caller may not read and
masks the summary when the subject is read masked, and logging, editing or ticking an activity asks the subject's write decision.

The answer to a write on a contact, deal or lead hides what the caller's own read of it would. A caller who may write the
record but is denied reading it is not told its name either: the name fields come back as `•••` (owner's decision,
2026-12-19; CRM-T278), and a change that sends that placeholder as a name is refused (`422`). The record's other fields
(its status, owner reference, job title, stage and dates) are still in the answer.

An **account** is decided by its owner and tier (owner's decision, 2026-12-24; CRM-T403) on its own reads and writes, on its
partnerships, membership, tags, custom fields, files, links and activities, and in every list and view that shows accounts: the
list, search, the stakeholder, partnership, membership, member, cadence and consent views, account reports and the import
preview. Its contacts and deals keep their own decisions. A write answered to a caller who may not read the account does
not name it.

Other records (campaigns, articles) are decided on the entity alone; no record-level attribute is derived for them. The `mask` obligation also redacts forecast values and campaign
costs/ROI, while leaving structure (stages, counts, statuses) visible.

Creating a campaign or nurture sequence requires `write`. If the request assigns a
`consent_jurisdiction`, the handler also checks `destructive` on the entity before looking
up the code (CRM-D21, CRM-T166). This lets a writer omit the code or pass `null` without
giving them access to the jurisdiction register. The creation audit records any assigned code.
Every route under `/api/consent-profiles` derives `destructive` (admin or service only), so
ordinary readers and writers cannot read or modify jurisdiction codes, profile parameter rows
or acknowledgements. `PUT /api/consent-purposes` likewise derives `destructive`, while
`GET /api/consent-purposes` is an ordinary `read`. `PUT /api/ticket-themes` derives `destructive`
(admin or service only) and `GET /api/ticket-themes` is an ordinary `read`; `PUT /api/tickets/{pid}/theme`
takes the caller's record-level `write` decision on the ticket, and its free-text `action` is masked
alongside the ticket's title under a `mask` obligation (CRM-T319).
Customer-approved supplier support grants (CRM-T280, CRM-R103) live under `/api/support-grants`:
`POST /api/support-grants` (request, zero privilege until approved) and `POST /api/support-grants/{pid}/revoke`
(requester or admin/service, checked in the handler) derive `read`; `GET /api/support-grants`,
`GET /api/support-grants/{pid}/export`, `POST /api/support-grants/{pid}/approve`, and
`POST /api/support-grants/{pid}/record-approvals` derive `destructive` (customer admin/service only).
While an approved, unrevoked grant is live, `env.support_grant=true` is injected into the ABAC
environment attributes alongside `env.break_glass`; when the target record (`contact`, `deal`, `lead`,
`account`, or `ticket`) also carries a live per-record second approval for that requester,
`env.support_grant_record=true` is injected so the reference policy lifts the `mask` obligation for
reads of that specific record while keeping all other records masked and all writes refused.
`GET /api/support-grants/{pid}/export` anchors its `audit_logs` window to the grant's
`support_grant_approved` and (when revoked) `support_grant_revoked` entries on the database's own
sequence and clock, so clock skew between the service host and PostgreSQL cannot drop entries acted
under the grant.

Campaign consent previews use the segment preview's contact read checks. Masked readers
cannot preview a segment filtered by tags or channels. Only visible contacts contribute to
profile counts, sender requirements and suppression counts. The campaign read is audited
as `campaign_preview_read` (CRM-R8). A preview conveys no authority to send.

Assigning a contact's consent jurisdiction also requires `destructive`. On edit, check
that permission against the existing contact for both assignment and removal. Ordinary
edits omit the field. The contact audit records the field name without its value (CRM-R38).
Mapping the jurisdiction column of a contact import requires the same `destructive`
permission for both preview and commit, before checking codes against the register.
Reading the headers and importing without this mapping keep their existing permissions.

For a public web form (CRM-R31), only the deployer can configure a jurisdiction default.
The service applies it on creation under the `web_form:<slug>` actor. A public request
cannot supply a code or change one on an existing contact. Anyone can submit an address,
so treat the default as the form's policy choice. It proves neither residence nor consent.

## Sensitivity map

| Data | Tier |
|---|---|
| consent history, unsubscribe records | high — compliance evidence, append-only, reads audited |
| deal amounts / forecasts / campaign ROI | high — commercial; masked under `mask` |
| contact channel details & activity content | medium — personal data; masked under `mask` |
| pipelines, stages, SLA policies, published KB | low |

## Subject rights & retention (CRM-R20, the code side of CRM-G2)

`GET /api/contacts/{pid}/subject-access` (one audited export across
every table keyed to the contact, exclusions named in the payload),
`POST /api/contacts/{pid}/erase` (anonymise; refused `422` while the
contact holds an open deal, an open ticket, or an active nurture
enrolment — CRM-D14), and `GET /api/retention` /
`POST /api/retention/sweep` (the floored-horizon report and sweep,
`CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS`, default 365, floor 30). `/erase` and `/sweep`
join [`DESTRUCTIVE_POST_SUFFIXES`](../contact-relationship-management-service-with-rust/src/auth/policy.rs)
(⇒ `access=admin` or `svc=true` under enforcement — no persona below
admin/svc can erase or sweep, including a manager or the record's own
owner). Subject access is refused (`403`) to any caller whose decision
carries the `mask` obligation: a masked export would contradict its
own purpose.

## Activation runbook (CRM-G1)

The shipped default is **wide open** (family posture,
`agents/share/security.md` §4). Activation is a release gate, not a
config tweak:

1. **Mount a policy.** Start from the shipped reference,
   [`config/abac-policy.reference.json`](../contact-relationship-management-service-with-rust/config/abac-policy.reference.json)
   — svc/admin do everything; `resource.owner = $sub` reads and writes
   the caller's own record unmasked (record-level — see the engine
   limit below); `manager=true` writes and reads unmasked (team-wide
   pipeline/forecast oversight); `rep=true` writes (coarse: CRM has no
   ownership-enforcing write handler yet, so this is a plain write
   grant, not a scoped one); `marketing=true` / `support=true` write
   and read **masked**; `supplier_support=true` is denied all access
   unless an approved customer support grant is active
   (`env.support_grant=true`, CRM-R103), in which case it reads
   **masked** only and cannot write; every other authenticated caller
   gets the masked-read fallback. Point `CONTACT_RELATIONSHIP_MANAGEMENT_ABAC_POLICY_FILE` at your copy (it
   hot-reloads on change) or inline it via `CONTACT_RELATIONSHIP_MANAGEMENT_ABAC_POLICY`.
2. **Point at the keys.** `CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS_URL` (boot-fetched +
   refreshed) or `CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS`; set `CONTACT_RELATIONSHIP_MANAGEMENT_TOKEN_ISSUER` /
   `CONTACT_RELATIONSHIP_MANAGEMENT_TOKEN_AUDIENCE` if they differ from the defaults.
3. **Flip the flag.** `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH=1` (read once at boot —
   restart to change).
4. **Verify.** `cargo test --test main enforcement -- --ignored` runs the
   activation matrix against the reference policy shape: public paths
   open; 401 without a token; a reader can GET but not POST; a writer
   (`access=write`) completes a real consent-gated flow end to end.
   Extend it with the persona matrix above (manager unmasked vs
   marketing/support masked, `/erase` and `/sweep` admin/svc-only)
   before relying on it in a real deployment — the shipped suite
   proves the mechanism, not every persona row.

**Limits a deployment must plan around** (rewritten 2026-12-18; the earlier text described the service before
CRM-T24, CRM-T32 and CRM-T321):

- **Ownership rules reach contacts, accounts, deals, leads and tickets**, and what hangs off them, through the record-level
  decisions above. Campaigns and articles are decided by the coarse guard alone (the method and the route), so anyone
  who may write one may write any of them.
- **An account's tier can still be inferred** from a report of contacts grouped by account tier, and from which contacts a
  segment by tier holds; a message made from a template names the contact's account whoever sends it. An account
  reference on a contact, deal or ticket the caller may read is shown, without the account's name.
- **`rep=true` in the reference policy writes any record**, its owner's or not: it is a plain grant with no
  `resource.owner` condition. A deployment that wants reps kept to their own records writes that rule.
- **Counts of what an action would touch leave out records the caller may not read, and the action does not** (CRM-T447):
  how many records carry a tag (a contact, lead or deal read masked is left out too, as its tags are); what a workflow's
  dry run would do; and the retention report, by the record each row is about. Deleting the tag, running the workflow or
  sweeping still acts on them all. In the retention report the rows of the service's own logs (the event outbox, webhook
  deliveries and the worker service's events) and of settings such as campaigns and segments are counted whole: they are
  about no one record the policy decides on. A masked caller is shown no amount in reports, snapshots or the trend.
- **Stored forecasts open only for a caller who may read every deal** (CRM-T446), judged by each deal's owner and status
  now. A snapshot does not record whose deals it added up, so a deal purged since, or moved to another owner, is not
  seen by that check.
- **The persona matrix covers reads and planted-record writes** (CRM-T278): every documented `GET`, MCP read tool, and
  four `POST` reads are asked across every masked persona of the reference policy, an unapproved and an active-grant
  `supplier_support` persona, an outsider denied one owner's records, plus positive unmasked visibility checks for
  `manager` and the record's own `owner`. Every documented write across all eight core families (71 calls across 70
  routes; `WRITES_NOT_ASKED` is empty) is asked across all personas, confirming zero masked leaks on answered writes
  and `403` refusal on delete/destructive/quota routes; client UIs and a deployment's own custom policy are not in it.

## Production start-up check (CRM-T30)

In the `production` environment the service refuses to start unless
`CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH` is on. `CONTACT_RELATIONSHIP_MANAGEMENT_ALLOW_INSECURE=1` overrides it and logs an
error. The default stays off in development and test. The full readiness
assessment, with the remaining access-model gaps (mask coverage, admin-only
audit reads, read auditing, break-glass), is in [plan.md](plan.md).

## Privileged reads (CRM-T38)

`GET` under `/api/audits`, `/api/events`, and `/api/retention` derives the
`destructive` action (the admin/service tier), so an ordinary reader,
manager, marketing, or support caller is refused. A policy must grant
`destructive` to whoever may review audits. `CONTACT_RELATIONSHIP_MANAGEMENT_PROTECT_OPERATIONAL=1`
also requires authentication on `/metrics.prom` and the OpenAPI paths.

## Break-glass (CRM-T44)

`POST /api/break-glass` (reason of 20+ characters, 1 to 60 minutes) gives the
caller `env.break_glass=true` for the grant's life. A policy matches it with
`"when": {"env.break_glass": ["true"]}`; the reference policy lifts the mask
for reads and nothing else. Grants are audited, listed at
`GET /api/break-glass` (up to 200, those still to review first, with the
count of all still to review), and reviewed once, the first review standing, by someone other than the grantee at
`POST /api/break-glass/{pid}/review`. Other replicas honor a grant within 10
seconds.

An elevation is for the customer's own staff. A caller holding `supplier_support=true` (CRM-R103) is refused one
(`403`), and a live grant in their name never sets `env.break_glass` for them, whatever the mounted policy's rules
say. The reference policy also places its `supplier_support` rules directly after the service and administrator rules,
so no ownership, persona or elevation rule below them applies to that persona; a deployment with its own policy file
should do the same. Revoking a support grant ends any live elevation held by its requester.
