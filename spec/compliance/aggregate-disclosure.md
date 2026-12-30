# Aggregate and export disclosure inventory (CRM-T332, CRM-R78)

This inventory lists every aggregate, dashboard, insight, and export endpoint in the service, its
breakdown dimensions, whether record-level ABAC scoping and `CRM-R78` small-group suppression
(`CONTACT_RELATIONSHIP_MANAGEMENT_MIN_CELL_SIZE`, default 5) apply, and the differencing risks a
deployer's privacy lead must review before using fixed dashboards with sensitive or health-related
populations.

## Small-group suppression (`CRM-R78`) and cross-view limits

Small-group suppression hides any non-empty group with fewer records than `min_cell_size` (default
5) and reports how many groups were omitted (`suppressed`). Suppression is enforced on:

- `POST /api/reports/run` and `GET /api/reports/{pid}/run`
- `GET /api/insights/ticket-themes`
- `GET /api/insights/leadership-outcomes` (`themes_returned`)

**Known limits (deployer review required):**

- **Overlapping filters and differencing:** Running two reports with overlapping windows or filters
  that differ by one person can still reveal a small group by subtraction unless breakdowns are
  restricted by role or audited.
- **Fixed operational dashboards and registers:** Operational lists and fixed dashboards (SLA
  register, executive pack, DPO overview, contact load, stuck tickets) are designed for operational
  staff who already hold read permission on the underlying records; they omit records the caller's
  ABAC policy denies (`CRM-T321`, `CRM-T326`, `CRM-T443`, `CRM-T444`) rather than applying
  `min_cell_size`. A deployment handling sensitive populations must review which roles can reach
  each fixed view alongside the report builder.

## Endpoint inventory

| Endpoint | Breakdown dimensions | Record-level ABAC scoping | Small-group suppression (`CRM-R78`) | Masking / export notes |
| --- | --- | --- | --- | --- |
| `POST /api/reports/run`, `GET /api/reports/{pid}/run` | One closed field per entity (`contact`, `account`, `lead`, `deal`, `ticket`), optional date/tag/status filters | Yes — omits unreadable records before grouping (`CRM-T443`, `CRM-T444`, `CRM-T326`) | **Yes** (`min_cell_size`, reports `suppressed`) | Refuses `sum_amount` and `tag` grouping for masked callers |
| `GET /api/insights/ticket-themes` | Deployment-defined human-chosen `theme_key` + explicit `no_theme` | Yes — per-ticket read decision (`CRM-T321`, `CRM-T326`) | **Yes** (`min_cell_size`, reports `suppressed`) | Counts only; no ticket titles |
| `GET /api/insights/leadership-outcomes` | `breached`, `reopened`, `stuck`, `oldest_open` lists; `themes_returned` (count >= 2) | Yes — per-ticket read decision; titles masked under `mask` | **Yes on `themes_returned`** (`min_cell_size`); operational ticket lists are record-scoped | No combined health figure |
| `GET /api/dashboards/sales` | Pipeline, stage, currency | Yes — omits unreadable deals | No (fixed operational dashboard) | Amounts nulled under `mask` |
| `GET /api/dashboards/sla` | Ticket priority, breach state | Yes — omits unreadable tickets | No (fixed operational dashboard) | Counts only |
| `GET /api/dashboards/activity` | Activity kind | Yes — omits activities on unreadable subjects | No (fixed operational dashboard) | Counts only |
| `GET /api/forecast` | Close period, owner, currency | Yes — omits unreadable deals | No (fixed operational dashboard) | Totals nulled under `mask` |
| `GET /api/insights/forecast-trends` | Stored snapshot date, currency | Refused (`403`) if caller cannot read every deal (`CRM-T446`) | No | Totals nulled under `mask` |
| `GET /api/insights/executive` | Window counts (deals won/lost, lost reasons, leads, tickets opened/resolved, activities, withdrawals) | Yes — omits unreadable deals, leads, tickets, activities, withdrawals | No (fixed operational dashboard) | Won values nulled under `mask` |
| `GET /api/insights/sla` | Late ticket register + per-assignee open/breached/at-risk counts | Yes — omits unreadable tickets; masks titles | No (operational register) | Titles masked under `mask` |
| `GET /api/insights/sla-attainment` | First-response / resolution met, missed, undecided + deadline list | Yes — omits unreadable tickets; masks titles | No (operational register) | Titles masked under `mask` |
| `GET /api/insights/stuck-tickets` | Untouched open/pending tickets by idle days | Yes — omits unreadable tickets; masks titles | No (operational register) | Lists tickets only, never ranks staff |
| `GET /api/insights/stale-deals` | Open deals by days in stage | Yes — omits unreadable deals | No (operational register) | Amounts nulled under `mask` |
| `GET /api/insights/pipeline-hygiene` | Hygiene rules over deals and leads | Yes — omits unreadable deals and leads | No (operational register) | Read-audited |
| `GET /api/insights/followups` | Open dated activities by kind and due date | Yes — omits activities on unreadable subjects | No (operational register) | Summaries masked under `mask` |
| `GET /api/insights/dpo` | Consent state, withdrawals, per-source counts, shared `person_ref` rows | Yes — omits unreadable contacts and withdrawals | No (DPO compliance view) | Duplicate list omitted under `mask` |
| `GET /api/insights/consent-by-account` | Account consent coverage and withdrawals | Yes — omits unreadable accounts/contacts/withdrawals | No (DPO compliance view) | Read-audited |
| `GET /api/insights/cadence` | Untouched contacts and accounts | Yes — omits unreadable contacts and accounts | No (operational register) | Read-audited |
| `GET /api/insights/contact-load` | Per-contact activities, sent emails, opened tickets | Yes — omits unreadable contacts and tickets (`CRM-T326`) | No (operational register) | Read-audited |
| `GET /api/insights/engagement` | Activities by actor, month, kind, recorded sentiment | Yes — omits activities on unreadable subjects | No (operational dashboard) | Read-audited |
| `GET /api/insights/funnel` | Deals entered per pipeline stage | Yes — omits unreadable deals | No (operational dashboard) | Read-audited |
| `GET /api/insights/members` | Account membership health and open tickets | Yes — omits unreadable accounts and tickets | No (operational register) | Read-audited |
| `GET /api/insights/stakeholders` | Declared stakeholder role and power-interest grid | Yes — omits unreadable contacts | No (operational register) | Undeclared stays undeclared |
| `GET /api/insights/partnerships` | Partnership register by stage | Yes — omits unreadable accounts | No (operational register) | Read-audited |
| `GET /api/insights/memberships` | Renewals due and lapsed memberships | Yes — omits unreadable accounts | No (operational register) | Read-audited |
| `GET /api/insights/kb-deflection` | Article views, helpful votes, opened tickets | Yes — omits unreadable tickets | No (operational dashboard) | Read-audited |
| `GET /api/accounts/{pid}/clv` | Per-account won deal revenue by currency | Yes — omits unreadable deals | No (single-account view) | Amounts nulled under `mask`; **commercial only (Hazard H6)** |
| `GET /api/campaigns/{pid}/funnel` | Campaign funnel and ROI | Yes — omits unreadable deals | No (single-campaign view) | Cost/ROI nulled under `mask` |
| `GET /api/attribution` | Revenue attribution by campaign and model | Yes — omits unreadable deals | No (commercial view) | Amounts nulled under `mask` |
| `GET /api/contacts/{pid}/subject-access` | Single-subject data export | Yes — contact read decision; refused (`403`) under `mask` | Not applicable (data subject's own record) | Audited read; names exclusions |
| `GET /api/retention` | Soft-deleted and log counts past retention horizon | Yes — omits rows about unreadable records (`CRM-T447`, `CRM-T326`) | No (retention report) | Read-audited |

## Hazard H6 — commercial scores must not govern access to care

Lead scores (`leads.score`) and customer lifetime value (`GET /api/accounts/{pid}/clv`) are
commercial prioritization figures. They have no clinical validity and **must never be used** to
rank, delay, filter, or decide access to care or public services. Deployments in health or public
service settings should disable or hide commercial scoring views from operational roles via ABAC
policy and UI navigation review.
