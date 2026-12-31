# Personal-data inventory and retention schedule

What personal data the CRM service holds, where, for how long, and what happens to it when a
contact is erased. It is an engineering record for an adopter's data-protection team (see the
[DPIA](dpia.md) and the [record of processing](record-of-processing.md)); it is **not** a legal
opinion, and the lawful basis and the periods an organization adopts are its own decisions.

**Kept true by a test.** `tests/requests/inventory.rs` reads the first column of the table below
and fails if a table exists in the database that is not listed, if a table is listed that does not
exist, or if the tables marked `swept` are not exactly those the retention sweep deletes from
(`SOFT_DELETED_TABLES`). A new table therefore cannot be added without being described here.

Whose data: the CRM references identities held by other services (`person:` and
`organization:` references; the CRM's own users are `person:` references too, CRM-D18, and `worker:`
appears only in history and in WPM's event subjects) and keeps the relationship record, not the demographics. A contact's
name is held only as a display label; no email address is kept on a contact (a lead holds the
address a web form or import gave it).

## Retention schedule

| Class | What happens | Period |
|---|---|---|
| `swept` | A row is kept while it is live. Once soft-deleted it is **hard-deleted** by `POST /api/retention/sweep` (an operator runs it; `GET /api/retention` shows what it would delete). | `CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS` after the soft-delete: **365 by default, never below 30** (a starting point, no jurisdiction's period) |
| `evidence` | Append-only compliance evidence, kept on purpose and never altered. | Until the deployer's own archive rule |
| `ttl` | Deleted automatically when it is old enough. | 24 hours for `idempotency_keys`; a week after it expires or is spent for `link_tokens`; once its file is gone for `attachment_removals` |
| `manual` | Kept until a person removes it through the API, or until its contact is erased (the last column). Most of these are configuration or hold no personal data. The `attachments`, `taggings`, `external_links` and `custom_field_values` of a contact, account, lead or deal also go when the retention sweep deletes that record. | No automatic period |
| `aged` | A delivery or event log. Rows that are **finished with** are hard-deleted by the same sweep once they are older than their own horizon; a row something may still act on is never touched (see below). | `CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS` for the event outbox, webhook deliveries, the worker service's event ids and the last hire or leave per person (**30 by default, never below 7**); `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS` for email deliveries and events (**730 by default, never below 400**: attribution looks back 365 days) |
| `gap` | Holds personal data or identifiers and **has no deletion path today**. | None: a deployer must archive or delete these by its own means until a task closes the gap |

**What `aged` deletes, and what it never does** (CRM-R81). Email deliveries: any
delivery of a campaign that has completed or been cancelled, since none can be sent any more, and
one of a nurture step that was sent, suppressed or failed for good (five attempts, or a permanent
failure); a delivery of a campaign that may still run, or one a nurture sweep may still send,
stays. Email events: any older than the horizon. The event outbox: only an event that has been
published **and** handed to the webhooks; one still owed stays. Webhook deliveries: any that is no
longer pending. The worker service's event ids (`wpm_events`): any older than the horizon; WPM
stops retrying an event within about two days, so an id is no longer needed by then. The last hire
or leave per person and organization (`employment_last_events`, CRM-R93): a leave older than the
horizon, and a hire older than it whose person no live contact carries, nor one merged into
another; a hire of a live contact stays, since it orders the employment that pauses their marketing. A row is never deleted for being old alone if something may still act on it.

`contact_employments` has no period of its own: a row lives while the worker service says the
person is employed, and goes when WPM sends the leave, or when the contact is erased. It stays with
the record of a contact merged into another, and counts for the one that is left. A row the
employment check made (CRM-R94) goes the same ways; a later check that says "no" does not delete it. If WPM never
sends the leave (a subscription removed, a delivery that gave up), the row stays and the contact
stays out of marketing: the failure is the safe way round, and a person can see it on the contact.

**Gaps.** None are open at the moment: every table that holds personal data has a deletion path or
is kept as evidence on purpose. A new table has to be classed here before it exists (the test).

**What the sweep does not do.** It never erases a contact: a contact whose marketing consent has
been withdrawn past the horizon is only *reported*. Erasing is a separate, gated act
(`POST /api/contacts/{pid}/erase`, refused while there is an open deal, an open ticket or an
active nurture enrolment), and it anonymises rather than deletes, so deals, tickets and consent
history remain under a pid that no longer identifies anyone.

## Inventory

A database the `SeaORM` migrations built before CRM-T229 also keeps their `seaql_migrations` table, which holds no personal data either.

| Table | Personal data held | About | Retention | On erasure of a contact |
|---|---|---|---|---|
| `_sqlx_migrations` | None (schema version) | — | `manual` | Not applicable |
| `accounts` | Organization reference, display name, owner reference, stakeholder role | Organizations; a rep (owner) | `swept` | Kept: an organization is not a person |
| `activities` | Free-text summary, actor and assignee references, sentiment | Contacts, reps | `swept` | Summaries about the contact scrubbed; actor and assignee references kept |
| `articles` | None (authored help text) | — | `swept` | Not applicable |
| `article_versions` | None (the help text a published edit replaced, and who edited; CRM-T313); append-only | Reps | `manual` | Not applicable; the rows go with their article, which the sweep hard-deletes |
| `attachments` | File name, content type, size, hash, uploader reference; the file itself on disk | Contacts, accounts, deals, tickets | `manual` | Files of the contact deleted with the rows |
| `attachment_removals` | None: the random id of a stored file still to be removed, and when it was queued (CRM-T325) | — | `ttl` | Written by the erasure; goes once the file is removed |
| `audit_logs` | Actor, record pid, snapshots of field values at the time | Reps; whoever a changed record was about | `evidence` | Never altered: rows are hash-chained |
| `break_glass_grants` | Subject (a rep) and the reason, reviewer | Reps | `evidence` | Never altered |
| `business_calendars` | None (working hours, holidays) | — | `manual` | Not applicable |
| `campaigns` | Subject and body text; counts only, no recipients named | — | `swept` | Not applicable |
| `account_team_members` | Account pid, member `person:` reference, role, who added it, when (CRM-T324) | Reps | `manual` | Not applicable: a rep on an account, not a contact |
| `commission_plans` | None (tiers) | — | `manual` | Not applicable |
| `consent_events` | Contact pid, purpose, channel, action, source, time: the consent history | Contacts | `evidence` | Kept as evidence, keyed to a pid that no longer identifies anyone |
| `consent_jurisdictions` | None (the jurisdiction codes the organization keeps, each with a layer, a parent and a name, and who set it; CRM-T166) | Administrators | `manual` | Not applicable |
| `consent_profile_acknowledgements` | The administrator who acknowledged a code's example or unverified rows, and when (CRM-T166) | Administrators | `evidence` | Not applicable |
| `consent_profile_rows` | None about contacts (a code's dated parameter values, their source and status, and who recorded them; CRM-T166) | Administrators | `evidence` | Not applicable |
| `consent_purposes` | None (the purposes' keys, names and descriptions per locale, and flags; CRM-T166) | Administrators | `manual` | Not applicable |
| `contact_consents` | Contact pid, purpose, channel, state | Contacts | `manual` | Every purpose withdrawn; rows kept |
| `contact_employments` | Contact pid, person reference, employer's organization reference, first day (or the day of the employment check), the WPM event id or `overlap:<check id>` (CRM-R92, CRM-R94) | Contacts who are employees | `manual` | Rows of the contact deleted |
| `contact_merges` | Surviving and merged contact pids, the merged person reference, actor | Contacts, reps | `manual` | The merged person reference is replaced by a tombstone; until then it is kept past the retention horizon, because the erasure finds the merged person's employment order by it |
| `contacts` | Person reference, display, given and family name, job title, owner, preferred channel, marketing consent, consent jurisdiction code, stakeholder role | Contacts | `swept` | Identity fields scrubbed to a tombstone and the row soft-deleted. The sweep scrubs a merged contact the same way and keeps its row while the contact it was merged into has one (CRM-R26) |
| `custom_field_defs` | Labels the deployer chose; may be set to sensitive | — | `manual` | Not applicable |
| `custom_field_values` | Whatever the deployer's fields hold, by subject | Contacts, accounts | `manual` | Values of the contact deleted |
| `deal_clawbacks` | The seller's `person:` reference (CRM-D18), amount, reason, who set it | Reps | `manual` | Not applicable: a rep, not a contact |
| `deal_deliveries` | Deal pid, the idea's id in PPM, who opened it | Reps | `manual` | Not applicable |
| `deal_splits` | The sellers' `person:` references (CRM-D18) and shares | Reps | `manual` | Not applicable |
| `deals` | Name (may name a customer), amount, owner reference, primary contact pid, lost reason (free text) | Contacts, reps | `swept` | Kept: revenue records, keyed to a pid that no longer identifies anyone |
| `deployment` | None: the deployment's name (`CONTACT_RELATIONSHIP_MANAGEMENT_DEPLOYMENT_ID`) and when it was first written (CRM-R105) | — | `evidence` | Not applicable; the row cannot be changed or deleted, only a database owner's `TRUNCATE` removes it |
| `do_not_contact_fingerprints` | A keyed one-way fingerprint of an erased person's reference, and the day (CRM-T379). Empty unless `CONTACT_RELATIONSHIP_MANAGEMENT_DO_NOT_CONTACT_KEY` is set. Whoever holds the key can test a reference against it, so treat it as personal data | People erased after withdrawing marketing consent or complaining | `manual` | Written by the erasure; removed when a user lifts it |
| `duplicate_deferrals` | Canonical pair of contact pids, reviewer reason (free text), optional review date, who deferred it, when (CRM-T328) | Contacts, reviewers | `manual` | Rows involving the contact or its merged duplicates deleted (`duplicate_deferrals_deleted`) |
| `email_deliveries` | Contact pid, message id and those of earlier copies, provider id, send state and error text, the basis the message was sent on (CRM-T166) | Contacts | `aged` | Kept |
| `email_events` | Message id and the provider event (delivered, bounced, opened, clicked) | Contacts, through the message id | `aged` | Kept |
| `email_suppressions` | Contact pid and the reason a mailbox is suppressed | Contacts | `manual` | Rows of the contact deleted. That the person had asked not to be contacted is kept only in `do_not_contact_fingerprints`, and only with a key set (CRM-T379) |
| `email_templates` | None (template text) | — | `manual` | Not applicable |
| `employment_last_events` | Person reference, employer's organization reference, whether the last event was a hire or a leave, when WPM recorded it, the day it took effect, the WPM event id (CRM-R93) | Contacts who are or were employees | `aged` | Rows of the contact's person references deleted |
| `engagement_exercise_participants` | Exercise pid, contact pid, participation outcome, invited/responded dates (CRM-T324) | Contacts | `manual` | Rows of the contact and its merged duplicates deleted (`engagement_exercise_participants_deleted`) |
| `engagement_exercises` | None about contacts (exercise title, consent purpose key, status, dates, summary; CRM-T324) | — | `manual` | Not applicable |
| `event_outbox` | Event payloads: record pids, actor, a label (a contact's or lead's display name, a deal, campaign or article name; none for tickets), field values the event carries | Contacts, reps | `aged` | Labels of events about the contact, its merged duplicates and its leads scrubbed (`event_labels_scrubbed`); rows kept |
| `exit_export_requests` | Requester and approver ids, the written reason, times (CRM-R109) | Administrators | `evidence` | Kept as audit evidence |
| `external_links` | URL, external id, label, who created it, by subject | Contacts, accounts, deals | `manual` | Links of the contact deleted |
| `forecast_snapshots` | None (totals per day) | — | `swept` | Not applicable |
| `form_submissions` | Contact pid, lead pid, form, purpose, confirmation times | Contacts | `manual` | Submissions of the contact deleted |
| `fx_rates` | None (exchange rates, who set them) | Reps | `manual` | Not applicable |
| `organization_settings` | None (the organization's time zone and fiscal year start, the days after which a deal is stalled, the sender name, postal address and contact link carried in commercial messages, who set them; CRM-T171, CRM-T183, CRM-T166) | Administrators | `manual` | Not applicable |
| `idempotency_keys` | A digest of the request and the answer's body, which can hold anything the request did; the body is sealed with the field keys when one is set (CRM-T427) | Whoever the request concerned | `ttl` | Expires after 24 hours |
| `kb_daily` | None (daily article counts) | — | `manual` | Not applicable |
| `lead_imports` | Who imported, source note, the pids created | Reps; leads | `manual` | Not applicable |
| `leads` | Display name, email address and its domain, source, score, owner | Leads | `swept` | Name and address scrubbed for a contact's lead |
| `link_tokens` | A hash of each mailed confirmation or preference link (never the token), the contact pid it names, its purpose index and times | Contacts | `ttl` | Deleted with the contact; the rest a week after they expire or are spent |
| `memberships` | Account pid and dates | Organizations | `swept` | Not applicable |
| `notifications` | Recipient reference, the kind and the record it points at | Reps; contacts, through the record | `manual` | Notifications about the contact deleted |
| `nurture_enrollments` | Sequence and contact pid, step and next due time | Contacts | `swept` | Kept |
| `nurture_sequences` | None (sequence name and purpose) | — | `swept` | Not applicable |
| `nurture_steps` | None (message text) | — | `swept` | Not applicable |
| `audit_stream` | None (the id of the last audit row the customer's SIEM accepted, one row; CRM-T281) | — | `manual` | Not applicable |
| `nurture_sweep` | None (singleton scan cursor `scan_after_id` for due nurture enrolments; CRM-T389) | — | `manual` | Not applicable |
| `partnerships` | Account pid, kind, stage, free-text summary | Organizations | `swept` | Not applicable |
| `pipeline_stages` | None | — | `swept` | Not applicable |
| `pipelines` | None | — | `swept` | Not applicable |
| `quotas` | The seller's `person:` reference (CRM-D18), period, amount, plan | Reps | `manual` | Not applicable |
| `record_imports` | Who imported, source note, the pids created | Reps; contacts, leads | `manual` | Not applicable |
| `reports` | Owner reference, name, the report's definition | Reps | `manual` | Not applicable |
| `saved_views` | Owner reference, name, filters | Reps | `manual` | Not applicable |
| `segments` | None (a filter definition) | — | `swept` | Not applicable |
| `sla_policies` | None | — | `swept` | Not applicable |
| `support_grant_record_approvals` | Grant pid, entity kind, record pid, reason, customer approver and time (CRM-T280, CRM-R103) | Administrators, support staff | `evidence` | Kept as audit evidence |
| `support_grants` | Requester id, ticket ref, reason, optional vetting/location claim, customer approver, expiry and revocation details (CRM-T280, CRM-R103) | Administrators, support staff | `evidence` | Kept as audit evidence |
| `taggings` | Tag and subject pids | Contacts, accounts | `manual` | Taggings of the contact deleted |
| `tags` | None (tag names) | — | `manual` | Not applicable |
| `teams` | Team name and its members' `person:` references, set by hand or by the worker service import (CRM-R73, CRM-D17, CRM-D18); a team last set by an import before CRM-T161 may still hold `worker:<WPM worker id>` members until the next import | Reps | `manual` | Not touched: erasing a contact whose `person_ref` is also an imported team's member leaves that reference in the team (a person reference only, no name); the next import rewrites the team from WPM |
| `territories` | Name, owner reference | Reps | `manual` | Not applicable |
| `territory_accounts` | Organization reference | Organizations | `manual` | Not applicable |
| `tickets` | Title (free text), contact pid, assignee reference, owning team, times | Contacts, reps | `swept` | Title scrubbed (`ticket_titles_scrubbed`); row kept keyed to a pid that no longer identifies anyone |
| `ticket_reopenings` | Each resolution a reopen undid: when it was resolved, when reopened, who reopened it (CRM-T317); append-only | Reps | `manual` | No free text; the rows go with their ticket, which the sweep hard-deletes |
| `ticket_movements` | Each handover of a ticket: the assignee before and after, the reason (free text), who moved it, when (CRM-T317); append-only | Reps; the contact, through a reason | `manual` | Reasons scrubbed; the rows go with their ticket, which the sweep hard-deletes |
| `ticket_theme_assignments` | Ticket pid, human-chosen theme key, optional free-text action, closed-on date, who assigned it (CRM-T319) | Contacts (through action text), reps | `manual` | Free-text action scrubbed to `[erased]` (`ticket_theme_actions_scrubbed`); row goes with its ticket |
| `ticket_themes` | None (deployment-defined theme keys, labels and active flags; CRM-T319) | Administrators | `manual` | Not applicable |
| `webhook_deliveries` | Event id and record pid, send state and the receiver's error text | Contacts, through the record | `aged` | Pending ones cancelled; rows kept |
| `webhook_subscriptions` | Receiver URL, signing secrets, who created it | Reps | `manual` | Not applicable |
| `workflow_runs` | Workflow name, the record it ran on, the outcome and steps | Contacts, through the record | `manual` | Kept |
| `workflows` | None (rules) | — | `manual` | Not applicable |
| `working_group_members` | Group and contact pid, optional role, joined-on and left-on dates (CRM-T324) | Contacts | `manual` | Rows of the contact deleted |
| `working_groups` | None (group name and purpose) | — | `swept` | Not applicable |
| `wpm_events` | None: the worker service's event id, kind and what was done (CRM-R92) | — | `aged` | Not applicable |

## Not in the database

- **Attachment files** are on disk outside the database, under a random name; the rows above say
  whose they are. Erasing a contact deletes its files after the transaction commits.
- **Logs and traces** carry the request trace the framework writes: method, URI **including its
  query string** (so a query that names someone is logged), user agent, status, latency and request
  id. The service writes no request body to them. Where they go and how long they stay is the
  deployer's (see the runbook).
- **Email in transit** is composed from a contact's address held by the person service, sent
  through the configured provider, and not stored here beyond the delivery rows above.
