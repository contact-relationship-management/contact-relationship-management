# Intended-use statement and clinical safety pack (draft)

*Drafted 2026-12-30 (CRM-T338).* Engineering and supplier-pack starting point for an adopter's
procurement and clinical-safety teams. This is **not** a completed DCB0129 Clinical Safety Case
Report, **not** a DCB0160 deployment safety case, **not** regulatory or legal advice, and **has not
been reviewed by a Clinical Safety Officer (CSO), clinician, or patient representative**.

## 1. Intended-use statement (as shipped)

| Element | Statement for the software as shipped |
| --- | --- |
| **Function** | General-purpose contact relationship management: maintaining references to people and organisations (`person:<uuid>`, `organization:<uuid>`), recording consent state and history, tracking accounts, leads, commercial deals, administrative service-request tickets, engagement exercises, and operational analytics. |
| **Intended users** | Trained administrative, commercial, communications, partner-engagement, and operational staff of the deploying organisation, plus customer-approved supplier support engineers operating under time-limited masked grants (`CRM-R103`). |
| **Intended setting** | Administrative, commercial, stakeholder-engagement, and non-clinical operational environments. |
| **Population** | Contacts, stakeholders, partners, suppliers, and prospective or existing customers whose identities live in an upstream person registry. |
| **Decisions supported** | Routine relationship administration: recording consent before outreach, prioritising commercial follow-up, tracking administrative ticket queues, identifying duplicate contact records for human review, and reporting operational counts subject to small-group suppression (`CRM-R78`). |
| **Decisions outside intended use** | Clinical triage, clinical urgency ranking, diagnosis, treatment recommendation, care-plan management, safeguarding escalation, or real-time / near-real-time direct care workflows. No care workflow should depend on this software as shipped. |

### Regulatory and safety-standard boundary

- **As shipped, the software has no medical purpose and is not a medical device.** See
  [risk-management.md](../risk-management.md) and [dtac-supporting.md](../dtac-supporting.md)
  (C1.2.1).
- **England (DCB0129 / DCB0160):** If a buyer intends to use the software in a health or care
  setting — for example holding patients or service users as contacts, carrying care-related
  requests in tickets, or integrating with clinical systems — the buyer and supplier must jointly
  assess before procurement or pilot whether **DCB0129** (manufacturer clinical risk management) and
  **DCB0160** (health organisation clinical risk management) apply, and appoint qualified Clinical
  Safety Officers before any live use.
- **Reassessment trigger (device rules):** Any proposal to add clinical urgency scoring, automated
  triage, symptom capture, care-pathway routing, or treatment recommendations changes the intended
  purpose and **must** trigger a formal reassessment against applicable medical-device rules (for
  Great Britain, MHRA intended-purpose guidance; equivalent national frameworks elsewhere in
  [regulatory.md](../../regulatory.md)) before design or implementation begins.

## 2. Measurement and verification focus (H1, H2, H12)

For deployments reviewing the hazards identified in [risk-management.md](../risk-management.md),
three operational areas require explicit deployer verification in addition to automated tests:

- **H1 — Automated resolution or closure of waiting tickets:** Both `wait_limit_action = resolve`
  (`CRM-R69`) and `auto_close_days` (`CRM-R82`) are **off by default** and audited with their `via`
  source (`tests/requests/ticket_pauses.rs`). **Deployment rule:** keep both disabled for any
  health, care, or safeguarding-adjacent queue; verify in configuration review that every active SLA
  policy leaves automated resolve and auto-close unset.
- **H2 — Paused SLA clock hiding an unanswered concern:** Paused tickets remain visible in the SLA
  dashboard (`GET /api/dashboards/sla`), SLA register (`GET /api/insights/sla`), and leadership
  outcomes (`GET /api/insights/leadership-outcomes`) with explicit `stuck_waiting` lists.
  **Deployment rule:** measure weekly counts of paused/overdue tickets and review every ticket
  exceeding the local wait threshold with a named human owner.
- **H12 — Unavailability or data loss:** Backup, restore, and whole-deployment exit export
  (`POST /api/operations/exit-export` with SHA-256 manifest verification) are documented in
  [operations-runbook.md](../operations-runbook.md) and
  [exit-erasure-certificate.md](../exit-erasure-certificate.md). No clinical availability target
  (RTO/RPO) is asserted by this repository; the hosting supplier and deployer must set, test, and
  evidence recovery drills before live use.

## 3. Clinical hazard log template (H1 to H14)

Seeded from the software controls in [risk-management.md](../risk-management.md). Severity,
likelihood, residual-risk acceptability, clinical owners, and release sign-offs are intentionally
**blank** and must be completed and signed by qualified Clinical Safety Officers if the software is
taken into a care context.

| Hazard | Hazardous situation | Software control and automated test evidence today | Clinical / deployer owner | Initial risk | Residual risk decision | CSO sign-off |
| --- | --- | --- | --- | --- | --- | --- |
| H1 | Ticket resolved or closed by sweep while waiting on reply | Off by default; audited with `via` (`ticket_pauses.rs`). Do not enable for care queues. | *TBD (Deployer)* | *TBD* | *TBD* | *Pending* |
| H2 | SLA clock paused and waiting ticket forgotten | Wait-limit flagging (`CRM-R64`), SLA dashboard/register, and `stuck_waiting` in leadership outcomes (`insights.rs`). | *TBD (Deployer)* | *TBD* | *TBD* | *Pending* |
| H3 | Message sent after consent withdrawn | Consent rechecked at send time (`email_delivery.rs`, nurture enrolment action check). | *TBD (Deployer)* | *TBD* | *TBD* | *Pending* |
| H4 | Message sent to wrong person after bad merge | Transactional merge with audit and reviewer deferral (`duplicates.rs`, `merge.rs`); upstream registry owns identity matching. | *TBD (Deployer)* | *TBD* | *TBD* | *Pending* |
| H5 | Erasure removes data still needed | Refused while deal, ticket, or nurture enrolment is open (`privacy.rs`); anonymised rather than hard-deleted. | *TBD (Deployer)* | *TBD* | *TBD* | *Pending* |
| H6 | Small group in report or dashboard identifies a person | Primary suppression (`CRM-R78`) across reports, ticket themes, and leadership outcomes (`aggregate-disclosure.md`, `insights.rs`); secondary suppression is a recorded gap. | *TBD (Deployer)* | *TBD* | *TBD* | *Pending* |
| H7 | Reader sees more than role allows | ABAC with masking, team/record checks, `supplier_support` denied without approved grant (`persona_matrix.rs`, `enforcement.rs`, `support_grants.rs`). | *TBD (Deployer)* | *TBD* | *TBD* | *Pending* |
| H8 | Non-English screen differs from English | Key/placeholder parity tests; all non-English locales are machine drafts (`spec/translation-register.md`) — native-speaker review is a gap. | *TBD (Deployer)* | *TBD* | *TBD* | *Pending* |
| H9 | Raw service error text misleads or leaks detail | Fixed localised messages by HTTP status (`CRM-R76`), enforced by UI `errors` test. | *TBD (Deployer)* | *TBD* | *TBD* | *Pending* |
| H10 | Monetary figure summed across currencies or converted at the wrong rate | Minor units, per-currency totals, explicit FX rate reporting (`CRM-R50`..`CRM-R54`). | *TBD (Deployer)* | *TBD* | *TBD* | *Pending* |
| H11 | Confirmation or preference link replayed or forwarded | Random hashed one-time expiring tokens (`CRM-R79`); unsubscribe link deliberately reusable. | *TBD (Deployer)* | *TBD* | *TBD* | *Pending* |
| H12 | Service unavailable or data lost | Backup/restore runbook and SHA-256 exit export (`residency.rs`); no clinical RTO/RPO target set by the repository. | *TBD (Supplier & Deployer)* | *TBD* | *TBD* | *Pending* |
| H13 | Software change breaks a safety control unnoticed | CI gates (`scripts/ci-check.sh`), pinned actions/digests, SDD spec+code+test rule; clinical change control is a deployer/supplier duty. | *TBD (Supplier & Deployer)* | *TBD* | *TBD* | *Pending* |
| H14 | Forged inbound email restarts a waiting ticket clock | Matches ticket contact mailbox from person service; never reopens closed/resolved; audited `via: inbound_mail`; SPF/DKIM verdict is upstream/deployer. | *TBD (Deployer)* | *TBD* | *TBD* | *Pending* |

## 4. Not done / not verified

- No Clinical Safety Officer, clinician, patient group, or regulator has reviewed this draft.
- No DCB0129 Clinical Risk Management Plan, Hazard Log sign-off, or Clinical Safety Case Report
  exists in this repository.
- No DCB0160 local deployment safety case or MHRA regulatory determination has been completed.
