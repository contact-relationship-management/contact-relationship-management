# Audit & events

## Audit trail

Family conventions: every mutation writes an audit row (entity
kind, pid, action, actor, snapshot). CRM-specific emphases:

- **Consent** is doubly recorded: the append-only `ConsentEvent`
  history *is* domain data, and each change also writes the normal
  audit row — GDPR accountability evidence from two angles.
- **Stage moves, reasoned actions** (deal reopen, lost reason,
  priority change, nurture exit, article archive) carry their
  reason in the snapshot. An article's status change records the status before and after,
  and an archive refuses to go without a reason (CRM-T314). An owner change records the field name only and an
  escalation records `to` and not `from`; whether that is a fault or the privacy rule is open (CRM-T316).
- **Sensitive reads audited**: consent history views and unmasked
  deal-amount/forecast reads.

## Events

Family envelope (kinds in [domain-model.md](domain-model.md)),
deduped by consumers on `event_id`; transactional outbox under the
`outbox` transport. `sla_breached` is emitted once per breach by
the sweep job (idempotent on the breach fact).

Webhook subscriptions (CRM-R28) audit under the entity `webhook_subscription`:
`webhook_subscription_created` (with the event patterns), `webhook_secret_rotated`,
`webhook_subscription_removed` (with how many queued deliveries were cancelled) and
`webhook_subscription_disabled` (the receiver answered `410 Gone`; no actor). Never the address
or the secret.

A web form submission (CRM-R31) audits as the actor `web_form:<slug>`: the contact's `created` (when new) and
`consent_pending`, the lead's `lead_captured`, and `web_form_submitted` on the lead with the form and purpose. Never the
name or the address. A submission the honeypot caught, one over a limit and one from a refused origin write nothing.

Notifications (CRM-R32) audit under the entity `notification`: `notifications_swept` (counts of created and suppressed, only
when something happened; no actor when the periodic job ran it), `read` (one notification) and `read_all` (with how many).
No record text.

Search (CRM-R33) audits as the entity `search`, action `search`, with how many hits were returned. Never the text searched for.

Lead imports (CRM-R34) audit under the entity `lead_import`: `lead_import_previewed` (counts), `lead_import_committed` (counts,
the source note and the date obtained; `lead_import_stopped` with the same when it was undone while it ran) and `lead_import_undone` (removed and kept), plus the usual `lead_captured` for each lead made and
`import_undone` on each removed. Never a name or an address.

A contact edited with `PUT /api/contacts/{pid}` (CRM-R38) audits as `contact` `updated`, with the names of the fields changed, never their values.

An account edited with `PUT /api/accounts/{pid}` (CRM-R39) audits as `account` `updated`, with the field names only.

Contact and account imports (CRM-R43) audit under the entity `record_import`: `contact_import_previewed` and `account_import_previewed` (counts), `..._committed` (counts, source note, date; `..._stopped` with the same when it was undone while it ran) and `..._undone` (removed, kept). Each record made has its own `created` row carrying the import pid, and an undone one an `import_undone` row.

Attachments (CRM-R42) audit under the entity `attachment`: `uploaded` (subject, type, size, digest; never the name), `downloaded` (an audited disclosure), `deleted` and `refused_infected`. Erasing a contact records how many files went.

Custom fields (CRM-R41) audit under the entity `custom_field` (`created` with entity, key, kind and sensitivity; `updated`; `deleted` with the count of values removed). Setting values audits as the record's own entity with `custom_fields_updated` and the keys, never the values.

Reports (CRM-R48) audit under the entity `report`: `created`, `updated`, `deleted` (with the kind and whether shared), and `report_run` (an audited read: the kind, the grouping, the measure and the number of groups, never the figures).

Exchange rates (CRM-R50) audit under the entity `fx_rate`: `set` (the pair, the rate, the day and the source) and `deleted`. Running a converted report audits as an ordinary `report_run`.

Consent profiles (CRM-R6, CRM-D21) audit under the entities `consent_jurisdiction` (`set`, with the code, layer and parent), `consent_profile_row` (`recorded`, with the row id, code, key, status and effective dates), `consent_profile_acknowledgement` (`acknowledged`, with the acknowledgement id, code and `through_id`) and `consent_purpose` (`set`, with the key, position, `active` and `soft_opt_in_eligible`).

Campaign sends (CRM-R6) audit under the entity `campaign`: `campaign_run` for each batch sent (the counts sent, failed, without an address, suppressed and remaining), `campaign_completed`, and, when the send is handed to the job queue, `campaign_run_requested` (the queued job's id) in the request that asked for it (CRM-T412), and `campaign_unknown_outcome_changed` (`from` and `to`) when the rule for an unknown outcome is changed (CRM-T413).

Attribution (CRM-R49) audits an ask as `attribution_run` under the entity `attribution` (an audited read: the model, the window and the number of deals; no amounts and no campaign names).

Tags (CRM-R47) audit under the entity `tag` (`created`, `renamed`, `deleted` with how many taggings went). Setting a record's tags audits as the record's own entity, `tags_set`, with the count and no names; erasing a contact records how many taggings went.

Business calendars (CRM-R45) audit under the entity `business_calendar` (`created`, `updated`, `deleted`); a policy changing calendar audits as `sla_policy` `calendar_set`.

A lead given an owner by a workflow audits as `lead` `assigned` (CRM-R44), by the actor `workflow:<pid>`, with the chosen owner (a `person:` URN) and the strategy.

The worker service bridges (CRM-R73, CRM-R92–R94) audit with `via: wpm`. A hire or leave event audits on each contact it changes as `contact` `employment_recorded` or `employment_ended`, with no actor, the organization, `effective_on`, `occurred_at` and the event id; an event that is `stale`, `duplicate`, `ignored` or `no_contact` writes no audit row (its outcome is kept in `wpm_events`). The employment check audits each contact it marks as `employment_recorded` with `source: employment_check` and the check's id, by the caller, and the check once as `bridge` `employment_checked` with the organization and counts only, never a reference. The teams import audits each team it sets as `team` `set` with the members and `via: wpm`, as a team set by hand is audited without `via`. Erasing a contact counts the employments and `employment_last_events` rows it deleted in the erasure's own audit row.

Workflows (CRM-R40) audit under the entity `workflow`: `created`, `updated`, `deleted` (trigger and on/off, never the actions' text) and `dry_run` (counts). Each run audits as `workflow_run` with `fired`, `failed` or `blocked`, the workflow, the record and the step count, and the actor `workflow:<pid>` is the actor of every write the run makes.

Email templates (CRM-R36) audit under the entity `email_template`: `created`, `updated`, `deleted`; never the subject or body.

Saved views (CRM-R35) audit under the entity `view`: `created`, `updated`, `deleted`, with the list and whether it is shared; never the
name or the filter.

## Integrity

**A write whose audit row cannot be written is refused.** The audit row is part of the
write, not a side effect of it: if inserting it fails, the transaction rolls back, the caller
gets an error, and nothing changed, so no mutation exists without its audit entry. A handler
never logs an audit failure and carries on. The same holds for a read that is audited because
it discloses personal data (the contact, account, deal-list and insight reads, the consent
history, the subject-access export): when its audit row cannot be written the read is
refused, because an undisclosed disclosure is worse than an error. The failure is a server
error (`500`), never a silent success.

State transitions + audit + outbox share one transaction; lead
conversion (lead → contact + deal) is atomic; the nurture scheduler
is idempotent per (enrolment, step); Kanban reorder races serialize
on an advisory lock of the column.

## Tamper evidence (CRM-T31)

Each audit row stores `prev_hash` and `hash`: SHA-256 over the row's id,
previous hash, entity, pid, action, actor, snapshot, and timestamp. Altering,
deleting, or reordering a row breaks the chain from that row on.
`GET /api/audits/verify` recomputes it and returns `ok`, `rows`,
`legacy_rows` (written before the chain), `head`, and `first_break`. On
PostgreSQL an append-only trigger also refuses `DELETE` and any `UPDATE`
other than filling an empty `hash`. Limits: audited writes are serialized by
a transaction advisory lock; deleting the newest rows leaves a valid shorter
chain, so anchor `head` outside the database
([compliance/operations-runbook.md](compliance/operations-runbook.md)); a
table owner can drop the trigger.

Personal-data reads (CRM-T40): single reads of contacts, leads, and tickets
write `contact_read`, `lead_read`, `ticket_read`; list reads write one summary
row (`*_list_read`, with the returned count). Account reads (single and list) are audited too (CRM-T47). Deal list reads (`deal_list_read`) and
every `GET /api/insights/*` view (`insight_read`, naming the view) are audited
too. The trail grows with read traffic, so size
retention for it.

## Stream to a SIEM

`cargo run -- task stream_audit` (CRM-R104, CRM-T281) sends every audit row the receiver has not yet accepted, then
ends; run it on a schedule, such as every minute. It exits with an error when no address is set, a statement fails or
the receiver does not answer `2xx`.

| Setting | Meaning |
|---|---|
| `CONTACT_RELATIONSHIP_MANAGEMENT_AUDIT_STREAM_URL` | The receiver. `https` only, no name or password in it; a private address is allowed. Checked against `CONTACT_RELATIONSHIP_MANAGEMENT_OUTBOUND_HOSTS` at the service's start and at each run |
| `CONTACT_RELATIONSHIP_MANAGEMENT_AUDIT_STREAM_TOKEN` | Optional; sent as `Authorization: Bearer` |

Each request is a `POST` of at most 500 lines, `application/x-ndjson`, oldest row first. A line:

| Field | Meaning |
|---|---|
| `schema` | `crm.audit.v1` |
| `deployment` | The deployment's name (CRM-R105), or `null` |
| `id` | Rises with each row; not every number is used |
| `at` | When, UTC |
| `entity`, `entity_pid` | The record; an all-zero `entity_pid` is a list or a view |
| `action`, `actor` | What was done, and the caller's sign-in subject or `null` |
| `has_details` | Whether the CRM holds a snapshot for the row. It is not sent: it can hold what a person typed |
| `prev_hash`, `hash` | The chain (above). A receiver can check that each row names the hash before it, but cannot recompute a hash, which covers the snapshot |

Delivery is at least once: the place reached (`audit_stream.last_id`) moves only after a `2xx`, so keep one line per
`id`. The first run sends the whole trail. A database restored from a backup sends again what came after the backup's
place, and rows written after the restore can carry an `id` the receiver already has with another `hash`.

`GET /metrics.prom` exposes `audit_stream_backlog_read` (`1` once the task has run, or when the server has the receiver
set; `0` otherwise),
`audit_stream_backlog_rows` (rows with `id > audit_stream.last_id`), and `audit_stream_lag_seconds` (age of the oldest
unsent row), paired with example alert rule `CrmAuditStreamLagging` in `config/prometheus-alerts.example.yml`.
