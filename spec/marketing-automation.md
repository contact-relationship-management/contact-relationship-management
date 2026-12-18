# Module 2 — Marketing automation

## Consent is the gate

No marketing send — campaign or nurture — without
`marketing_consent = granted` **at send time**. Consent changes are
append-only `ConsentEvent` rows; `unsubscribed` withdraws consent
immediately, exits all active nurture enrolments, and sticks until
an explicit re-grant. Signed recipient links follow merged contacts
through to the surviving live record. Segments implicitly AND `consent = granted`;
a segment cannot be defined that bypasses it.

## Campaigns

`draft → scheduled → running → completed | cancelled` (pure-core
machine). A campaign targets one Segment, carries `cost_minor`, and
in **demo mode simulates delivery**: the send job enumerates the
segment, writes per-contact touch activities, and advances
engagement counters via a deterministic stub (a real ESP adapter is
roadmap — the send goes through `mail::Sender`: simulated by default, SMTP
when `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_MODE=smtp`, with one delivery row per contact so a re-run never
mails twice; see CRM-T39). Engagement feeds lead
scoring (campaign click) and attribution.

A cancelled campaign stays cancelled and stops sending (CRM-T394). The send job
moves a campaign to `running` only from `scheduled` and to `completed` only
from `running`, with the row locked as the status endpoint locks it, and it
reads the live status immediately before each hand-off to the sender. When the
campaign is no longer `running` (cancelled, or deleted) nothing more is handed
off, the one claim the run holds goes back to `pending`, and no completion is
audited or announced. One message whose hand-off had already begun when the
cancellation committed can still go: the status is read before the provider
call, not held through it.

A run goes on while deliveries it has not tried remain (CRM-T396). Deliveries
that failed, had no address or were suppressed wait for a later run, so a run
ends when only those are left, and the campaign completes when none can be
retried. The audience is recorded with one statement per batch, not one per
contact (CRM-T399); it is still evaluated once per batch. Each delivery is
claimed at its turn, so a run that is slow or lost holds one, and another run
can send the rest (CRM-T395).

## Segments

Declarative JSON filters over contact fields (status, account tier,
industry, consent — always granted, activity recency). Evaluated
server-side; a segment preview returns count + sample before
scheduling.

## Lead nurturing (drip)

A NurtureSequence is ordered steps with `delay_hours`. Enrolment
(manual, by segment, or on lead capture) sets `next_due_at`; a
`bg_pg` scheduler job advances due enrolments: simulate the step
send, log the touch activity, emit `nurture_step_sent`, schedule the
next step; after the last step the enrolment completes. Exit rules:
unsubscribe (immediate), lead conversion, manual exit. The scheduler
is idempotent per (enrolment, step) — reruns never double-send.

## Campaign tracking & ROI

Attribution v1 is **source attribution**: a lead or deal carries
`source_campaign_pid`; won-deal revenue rolls up to the campaign.

**Multi-touch attribution** (CRM-R49) shares a won deal's amount among
every campaign that touched its primary contact: an e-mail the campaign
sent (one per campaign and contact), a lead it brought in, and the deal's
recorded source campaign. `GET /api/attribution` applies `first`, `last`
or `linear` (equal shares; leftover minor units to the earliest touches, so
a deal's shares add up exactly) inside a window of 1 to 365 days before the
deal closed (default 90; the recorded source is exempt). Credit is per
campaign and per currency, deals no campaign touched are listed apart, and
the answer is money, so a masked collection read gets `403`. The sharing is
the pure `rules::attribution`. Opens and clicks are campaign counters, not
per-person records, so they are not touches.

`ROI = (attributed_won_revenue_minor − cost_minor) / cost_minor`
— per currency, pure-core, division-by-zero (free campaigns)
reported as `null` with the absolute figures alongside. The
campaign dashboard shows recipients → delivered → opened → clicked →
leads → deals → won revenue as a funnel.
