// Typed CRM API surface over the BFF proxy (money is formatted by
// `src/lib/money.ts`). Paths mirror the service routes one-to-one — the
// Playwright suite stubs these exact paths, so drift fails loudly.

import { api, apiAll, apiUpload } from "#lib/api/client.js";
import type { components } from "#lib/api/schema.js";

type FetchLike = { fetch?: typeof fetch };

/** One contact wrapper. */
export interface Contact {
  pid: string;
  person_ref: string;
  account_pid: string | null;
  owner_ref: string | null;
  display_name: string;
  given_name: string | null;
  family_name: string | null;
  status: string;
  job_title: string | null;
  preferred_channel: string;
  marketing_consent: string;
  consent_jurisdiction?: string | null;
}

/** One account wrapper. */
export interface Account {
  pid: string;
  organization_ref: string;
  display_name: string;
  tier: string;
  industry: string | null;
}

/** One activity row. */
export interface Activity {
  pid: string;
  subject_kind: string;
  subject_pid: string;
  kind: string;
  occurred_at: string;
  summary: string;
}

/** One lead (score is derived). */
export interface Lead {
  pid: string;
  source: string;
  display_name: string;
  email: string | null;
  score: number;
  status: string;
  /** The worker the lead is assigned to (CRM-R44). */
  owner_ref: string | null;
}

/** One score-breakdown rule. */
export interface RuleScore {
  rule: string;
  points: number;
}

/** The score + explanation. */
export interface ScoreBreakdown {
  score: number;
  label: string;
  rules: RuleScore[];
}

/** One pipeline stage. */
export interface Stage {
  pid: string;
  name: string;
  position: number;
  probability_percent: number;
  is_won: boolean;
  is_lost: boolean;
}

/** One deal (amount may arrive null when masked). */
export interface Deal {
  pid: string;
  name: string;
  pipeline_pid: string;
  stage_pid: string;
  amount_minor: number | null;
  /** Exact base-ten text for values outside JavaScript's safe integer range. */
  amount_minor_text?: string | null;
  currency: string;
  won: boolean;
  closed_at: string | null;
  owner_ref?: string | null;
  expected_close_on?: string | null;
  /** The last stage move or reopen; the deal's creation until the first (CRM-D20). */
  stage_moved_at?: string;
}

/** One deal as the deal list gives it, with the service's stalled flag (CRM-R4, CRM-D20). */
export interface ListedDeal extends Deal {
  /** Open, with no stage move and no activity for the organization's `stalled_after_days`. */
  stalled: boolean;
  /** The later of the last stage move and the last activity on the deal that has happened. */
  last_touched_at: string;
}

/** One campaign with counters. */
export interface Campaign {
  pid: string;
  segment_pid?: string | null;
  name: string;
  status: string;
  /** `null` when the caller's policy masks amounts. */
  cost_minor: number | null;
  currency: string;
  recipients: number;
  delivered: number;
  opened: number;
  clicked: number;
  /** When the campaign was created and last changed (ISO timestamps). */
  created_at?: string;
  updated_at?: string;
  /** The consent purpose it is sent under (CRM-R29). */
  purpose?: string;
  consent_jurisdiction?: string | null;
  /** What a delivery whose outcome is unknown gets (CRM-T380). */
  unknown_outcome?: UnknownOutcome;
}

/** The consent purposes a campaign can be sent under (the service's `tokens::PURPOSES`). */
export const PURPOSES = [
  "marketing",
  "newsletter",
  "events",
  "product_updates",
] as const;
export type Purpose = (typeof PURPOSES)[number];

/**
 * What a campaign does with a message whose outcome is unknown, because sending stopped after it
 * was handed to the mail provider (CRM-T380): send it again, or record it as failed.
 */
export type UnknownOutcome = "resend" | "do_not_resend";

/** One ticket with live breach flags. */
export interface Ticket {
  pid: string;
  title: string;
  priority: string;
  status: string;
  channel?: string;
  first_response_due_at: string | null;
  /** When the ticket began waiting for the customer; its SLA clock is stopped until it leaves `pending` (CRM-R55). */
  paused_at?: string | null;
  /** When the sweep found the ticket waiting longer than its policy allows (CRM-R64). */
  wait_limit_exceeded_at?: string | null;
  live_first_response_breached?: boolean;
  live_resolution_breached?: boolean;
  /** Who holds the ticket, a `person:` URN, or none. */
  assignee_ref?: string | null;
  /** Owning team identifier for team-scoped ABAC policies (CRM-T326). */
  team?: string | null;
}

/** One KB article. */
export interface Article {
  pid: string;
  title: string;
  body: string;
  status: string;
  version: number;
}

/** An honest ratio (null value on a zero denominator). */
export interface Ratio {
  numerator: number;
  denominator: number;
  value: number | null;
}

/** Contacts. */
export function listContacts(
  init?: FetchLike,
  tag?: string,
): Promise<Contact[]> {
  return tag
    ? apiAll(`/contacts?tag=${encodeURIComponent(tag)}`, init)
    : apiAll("/contacts", init);
}

export interface ContactDetailTruncated {
  activities: boolean;
  deals: boolean;
  tickets: boolean;
}

/** One contact + timeline. */
export function getContact(
  pid: string,
  init?: FetchLike,
): Promise<{
  contact: Contact;
  activities: Activity[];
  deals: Deal[];
  tickets: Ticket[];
  truncated?: ContactDetailTruncated;
  /** The organizations the worker service says the contact works for (CRM-R92): marketing paused. */
  employments?: { organization_ref: string; since: string }[];
}> {
  return api(`/contacts/${pid}`, init);
}

/** One field's part in a duplicate verdict; names fields, never values. */
export interface DuplicateField {
  field: string;
  outcome: "agree" | "partial" | "disagree" | "missing";
  similarity: number;
  weight: number;
}

/** A contact that is probably the same person as another (CRM-R23). */
/** A recorded reviewer deferral keeping two ambiguous duplicate candidates apart (CRM-T328). */
export interface DuplicateDeferral {
  reason: string;
  deferred_until: string | null;
  deferred_by: string | null;
  deferred_at: string;
}

export interface Duplicate {
  contact: {
    pid: string;
    display_name: string;
    account_pid: string | null;
    job_title: string | null;
    status: string;
  };
  probability: number;
  verdict: "match" | "review";
  deterministic: boolean;
  email_checked: boolean;
  fields: DuplicateField[];
  deferred?: DuplicateDeferral | null;
}

/** Likely duplicates of one contact, best first. Advice only. */
export function getContactDuplicates(
  pid: string,
  init?: FetchLike,
): Promise<{
  contact_pid: string;
  compared: number;
  truncated: boolean;
  duplicates: Duplicate[];
}> {
  return api(`/contacts/${pid}/duplicates`, init);
}

/** Defer an ambiguous duplicate candidate with a reason (CRM-T328). */
export function deferDuplicate(
  pid: string,
  payload: {
    candidate_pid: string;
    reason: string;
    deferred_until?: string | null;
  },
): Promise<DuplicateDeferral> {
  return api(`/contacts/${pid}/duplicates/defer`, {
    method: "POST",
    body: payload,
  });
}

/** Clear a recorded duplicate deferral (CRM-T328). */
export function clearDuplicateDeferral(
  pid: string,
  candidatePid: string,
): Promise<{ cleared: boolean }> {
  return api(
    `/contacts/${pid}/duplicates/defer?candidate_pid=${encodeURIComponent(candidatePid)}`,
    { method: "DELETE" },
  );
}

/** What a merge moves or drops, by table, and what consent becomes (CRM-R24). */
export interface MergeResult {
  survivor_pid: string;
  merged_pid: string;
  dry_run: boolean;
  moved: Record<string, number>;
  dropped: Record<string, number>;
  filled: string[];
  consent: { survivor: string; merged: string; result: string };
}

/**
 * Merge the contact `pid` into `intoPid`, which survives (CRM-R24).
 * Destructive-classified. With `dryRun` nothing changes and the counts are
 * exact. Consent never widens: the stricter of the two wins.
 */
export function mergeContact(
  pid: string,
  intoPid: string,
  reason: string,
  dryRun: boolean,
): Promise<MergeResult> {
  return api(`/contacts/${pid}/merge`, {
    method: "POST",
    body: { into_pid: intoPid, reason, dry_run: dryRun },
  });
}

/** A merge that can still be looked at, and whether it can be undone. */
export interface MergeEntry {
  merged_pid: string;
  merged_name: string;
  merged_at: string;
  undoable: boolean;
}

/** Contacts merged into this one (CRM-R26). */
export function getContactMerges(
  pid: string,
): Promise<{ merges: MergeEntry[] }> {
  return api(`/contacts/${pid}/merges`);
}

/** What an unmerge restored, or with `dry_run` would restore. */
export interface UnmergeResult {
  survivor_pid: string;
  merged_pid: string;
  dry_run: boolean;
  restored: Record<string, number>;
  left_behind: Record<string, number>;
  dropped_restored: Record<string, number>;
  fields_cleared: string[];
  fields_kept: string[];
  consent: { survivor: string; merged_before: string; merged_result: string };
}

/**
 * Undo the merge of the contact `pid` (CRM-R26). Destructive-classified.
 * Consent never widens: the returning contact gets the stricter of its own
 * state and the survivor's.
 */
export function unmergeContact(
  pid: string,
  reason: string,
  dryRun: boolean,
): Promise<UnmergeResult> {
  return api(`/contacts/${pid}/unmerge`, {
    method: "POST",
    body: { reason, dry_run: dryRun },
  });
}

/** The systems a link can point at (CRM-R27); brand names, so not translated. */
export const LINK_SYSTEMS = [
  "hubspot",
  "salesforce",
  "attio",
  "pipedrive",
  "dynamics",
  "other",
] as const;
export type LinkSystem = (typeof LINK_SYSTEMS)[number];

/** A link from a record to the same record in another system. */
export interface ExternalLink {
  pid: string;
  subject_kind: string;
  subject_pid: string;
  system: LinkSystem;
  url: string;
  external_id: string | null;
  label: string | null;
}

/** The records that can carry links (CRM-R27). */
export type LinkKind = "contacts" | "accounts" | "deals" | "leads";

/** The links on a record. */
export function getLinks(
  kind: LinkKind,
  pid: string,
): Promise<{ links: ExternalLink[] }> {
  return api(`/${kind}/${pid}/external-links`);
}

/**
 * Add a link (CRM-R27). The service accepts only `https` addresses, and for a
 * named system only that system's own domains; it refuses a repeat with 409.
 */
export function addLink(
  kind: LinkKind,
  pid: string,
  link: { system: LinkSystem; url: string; label: string },
): Promise<ExternalLink> {
  return api(`/${kind}/${pid}/external-links`, {
    method: "POST",
    body: {
      system: link.system,
      url: link.url,
      label: link.label.trim() || null,
    },
  });
}

/** Remove a link. */
export function removeLink(linkPid: string): Promise<unknown> {
  return api(`/external-links/${linkPid}`, { method: "DELETE" });
}

/** Record a consent change. */
export function recordConsent(
  pid: string,
  action: "granted" | "withdrawn",
): Promise<unknown> {
  return api(`/contacts/${pid}/consent`, {
    method: "POST",
    body: { action, source: "operator ui" },
  });
}

/** Why a contact is sent no marketing whatever their consent, and since when. */
export interface MarketingStop {
  suppressed: boolean;
  /** `bounce_hard`, `complaint` or `do_not_contact`; `null` when nothing stops it. */
  reason: string | null;
  since: string | null;
}

export function getMarketingStop(pid: string): Promise<MarketingStop> {
  return api(`/contacts/${pid}/email-suppression`);
}

/** Lift the stop. It records no consent. */
export function liftMarketingStop(pid: string): Promise<unknown> {
  return api(`/contacts/${pid}/email-suppression`, { method: "DELETE" });
}

/**
 * Change a contact's own fields (CRM-R38). Only the members sent change;
 * `null` clears an optional one.
 */
export function editContact(
  pid: string,
  fields: {
    display_name?: string;
    given_name?: string | null;
    family_name?: string | null;
    job_title?: string | null;
    consent_jurisdiction?: string | null;
  },
): Promise<Contact> {
  return api(`/contacts/${pid}`, { method: "PUT", body: fields });
}

/** Change an account's own fields (CRM-R39); `null` clears an optional one. */
export function editAccount(
  pid: string,
  fields: {
    display_name?: string;
    tier?: string;
    industry?: string | null;
  },
): Promise<Account> {
  return api(`/accounts/${pid}`, { method: "PUT", body: fields });
}

/**
 * Erase (anonymise) a contact (CRM-R20). Destructive; the service
 * refuses `422` while an open deal, an open ticket, or an active
 * nurture enrolment exists.
 */
export function eraseContact(
  pid: string,
): Promise<{ erased: string; note: string }> {
  return api(`/contacts/${pid}/erase`, { method: "POST" });
}

/** One account with its contacts and deals. */
export function getAccount(
  pid: string,
  init?: FetchLike,
): Promise<{
  account: Account;
  contacts: { pid: string; display_name: string }[];
  deals: Deal[];
}> {
  return api(`/accounts/${pid}`, init);
}

/** Accounts. */
export function listAccounts(
  init?: FetchLike,
  tag?: string,
): Promise<Account[]> {
  return tag
    ? apiAll(`/accounts?tag=${encodeURIComponent(tag)}`, init)
    : apiAll("/accounts", init);
}

/** The score-sorted lead queue. */
export function listLeads(init?: FetchLike, tag?: string): Promise<Lead[]> {
  return tag
    ? apiAll(`/leads?tag=${encodeURIComponent(tag)}`, init)
    : apiAll("/leads", init);
}

/** One lead + live breakdown. */
export function getLead(
  pid: string,
  init?: FetchLike,
): Promise<{ lead: Lead; score: ScoreBreakdown }> {
  return api(`/leads/${pid}`, init);
}

/** Edit a lead in place (its display name). */
export function editLead(
  pid: string,
  fields: { display_name: string },
): Promise<Lead> {
  return api(`/leads/${pid}`, { method: "PUT", body: fields });
}

/** Lead status transition. */
export function leadStatus(pid: string, to: string): Promise<Lead> {
  return api(`/leads/${pid}/status`, { method: "POST", body: { to } });
}

/** Pipelines with stages. */
export function listPipelines(
  init?: FetchLike,
): Promise<{ pipeline: { pid: string; name: string }; stages: Stage[] }[]> {
  return api("/pipelines", init);
}

/** Deals (optionally by pipeline). */
export function listDeals(
  pipeline?: string,
  init?: FetchLike,
): Promise<ListedDeal[]> {
  return apiAll(`/deals${pipeline ? `?pipeline=${pipeline}` : ""}`, init);
}

/** Move a deal to a stage. */
export function moveDeal(
  pid: string,
  stagePid: string,
  lostReason?: string,
): Promise<Deal> {
  return api(`/deals/${pid}/stage`, {
    method: "POST",
    body: {
      stage_pid: stagePid,
      ...(lostReason ? { lost_reason: lostReason } : {}),
    },
  });
}

/** Reopen a closed deal into the pipeline's last open stage; a reason is required. */
export function reopenDeal(pid: string, reason: string): Promise<Deal> {
  return api(`/deals/${pid}/reopen`, { method: "POST", body: { reason } });
}

/** Edit an open deal in place (name, amount, expected close). */
export function editDeal(
  pid: string,
  fields: {
    name?: string;
    amount_minor?: number;
    amount_minor_text?: string;
    expected_close_on?: string;
  },
): Promise<Deal> {
  return api(`/deals/${pid}`, { method: "PUT", body: fields });
}

/** Store a card's place (0-based) among the cards in its column. */
export function placeCard(
  kind: "deals" | "leads" | "tickets",
  pid: string,
  position: number,
): Promise<unknown> {
  return api(`/${kind}/${pid}/position`, { method: "PUT", body: { position } });
}

/** Change a follow-up's due day or summary (a due-day change is audited as a reschedule). */
export function editFollowup(
  pid: string,
  fields: { due_on?: string; summary?: string },
): Promise<unknown> {
  return api(`/activities/${pid}`, { method: "PUT", body: fields });
}

/** A saved view of a list (CRM-R35): a filter, a sort and columns, no record data. */
export interface SavedView {
  pid: string;
  owner_ref: string;
  /** Whether the caller owns it. */
  mine: boolean;
  kind: string;
  name: string;
  filter: Record<string, string[]>;
  sort: { field: string; direction: "asc" | "desc" } | null;
  columns: string[] | null;
  shared: boolean;
}

/** What is sent to save or replace a view. */
export type SavedViewInput = Pick<
  SavedView,
  "kind" | "name" | "filter" | "sort" | "columns" | "shared"
>;

/** The caller's views of one list, and everyone's shared ones. */
export function listViews(
  kind: string,
  init?: FetchLike,
): Promise<SavedView[]> {
  return api(`/views?kind=${encodeURIComponent(kind)}`, init);
}

/** Save a new view. */
export function saveView(view: SavedViewInput): Promise<{ pid: string }> {
  return api("/views", { method: "POST", body: view });
}

/** Replace a view you own. */
export function replaceView(
  pid: string,
  view: SavedViewInput,
): Promise<{ pid: string }> {
  return api(`/views/${pid}`, { method: "PUT", body: view });
}

/** Delete a view you own. */
export function deleteView(pid: string): Promise<{ pid: string }> {
  return api(`/views/${pid}`, { method: "DELETE" });
}

/** An email template with merge tokens (CRM-R36). */
export interface EmailTemplate {
  pid: string;
  name: string;
  subject: string;
  body: string;
  fallbacks: Record<string, string>;
  /** The BCP 47 tag of the language it is written in; null names none (English fallbacks). */
  language?: string | null;
  /** Campaigns and nurture steps that use it. */
  in_use: number;
  updated_at: string;
}

/** What is sent to save or replace a template. */
export type EmailTemplateInput = Pick<
  EmailTemplate,
  "name" | "subject" | "body" | "fallbacks" | "language"
>;

/** One merge token; `unsubscribe_url` is required in every body and has no fallback. */
export interface MergeToken {
  name: string;
  description: string;
  fallback: string | null;
  required: boolean;
}

/** A draft rendered for a made-up contact. */
export interface TemplatePreview {
  subject: string;
  text: string;
  html: string;
  fell_back: string[];
  /** What would stop the draft being saved. */
  problems: string[];
}

/** Email templates. */
export function listTemplates(init?: FetchLike): Promise<EmailTemplate[]> {
  return api("/email-templates", init);
}

/** The merge tokens and their default fallbacks in `language` (none: English) (CRM-T169). */
export function mergeTokens(
  language?: string | null,
  init?: FetchLike,
): Promise<MergeToken[]> {
  const tag = language?.trim();
  return api(
    tag
      ? `/email-templates/tokens?language=${encodeURIComponent(tag)}`
      : "/email-templates/tokens",
    init,
  );
}

/** Save a new template. */
export function saveTemplate(
  template: EmailTemplateInput,
): Promise<{ pid: string }> {
  return api("/email-templates", { method: "POST", body: template });
}

/** Replace a template. */
export function replaceTemplate(
  pid: string,
  template: EmailTemplateInput,
): Promise<{ pid: string }> {
  return api(`/email-templates/${pid}`, { method: "PUT", body: template });
}

/** Delete a template; refused while a campaign or step uses it. */
export function deleteTemplate(pid: string): Promise<{ pid: string }> {
  return api(`/email-templates/${pid}`, { method: "DELETE" });
}

/** Render a draft for a made-up contact; `blank` lists tokens to treat as missing. */
export function previewTemplate(
  draft: Omit<EmailTemplateInput, "name">,
  blank: string[],
): Promise<TemplatePreview> {
  return api("/email-templates/preview", {
    method: "POST",
    body: { ...draft, blank },
  });
}

/** Which CSV column holds what (CRM-R34). */
export interface LeadImportMapping {
  display_name?: string | null;
  email?: string | null;
  company?: string | null;
}

/** One row of an import report: valid or invalid with a reason, and advice about duplicates. */
export interface LeadImportRow {
  row: number;
  status: "valid" | "invalid";
  reason: string | null;
  name: string | null;
  likely_duplicates: {
    kind: string;
    pid: string | null;
    row: number | null;
    name: string;
    probability: number;
    verdict: string;
  }[];
}

/** The answer to a preview: the columns and a suggestion, and the report once mapped. */
export interface LeadImportPreview {
  columns: string[];
  rows: number;
  suggested_mapping: LeadImportMapping;
  report: LeadImportRow[] | null;
  valid: number;
  invalid: number;
  likely_duplicates: number;
  /** The search for duplicates was limited (CRM-T331). */
  duplicates_partial: boolean;
}

/** One import record. */
export interface LeadImport {
  pid: string;
  source_note: string;
  obtained_on: string;
  status: string;
  row_count: number;
  invalid_count: number;
  skipped_count: number;
  created_count: number;
  undone_count: number | null;
}

/** Read a CSV and report each row; saves nothing. */
export function previewLeadImport(
  csv: string,
  mapping?: LeadImportMapping,
): Promise<LeadImportPreview> {
  return api("/lead-imports/preview", {
    method: "POST",
    body: mapping ? { csv, mapping } : { csv },
  });
}

/** Save the valid rows as leads. */
export function commitLeadImport(
  fields: {
    csv: string;
    mapping: LeadImportMapping;
    source_note: string;
    obtained_on: string;
    skip_likely_duplicates: boolean;
  },
  idempotencyKey?: string,
): Promise<LeadImport> {
  return api("/lead-imports", { method: "POST", body: fields, idempotencyKey });
}

/** Take an import back: new, untouched leads are removed, the rest kept. */
export function undoLeadImport(
  pid: string,
): Promise<{ removed: number; kept: number }> {
  return api(`/lead-imports/${pid}/undo`, { method: "POST" });
}

/** One search hit (CRM-R33): a record named, with one plain descriptor. */
export interface SearchHit {
  kind: string;
  pid: string;
  title: string;
  detail: string | null;
}

/** Records whose name or title matches, best first (the service's first page, up to 50). */
export function searchRecords(
  q: string,
  init?: FetchLike,
): Promise<SearchHit[]> {
  return api(`/search?q=${encodeURIComponent(q)}`, init);
}

/** One inbox entry (CRM-R32): which record, why, and whether it was read. No record text. */
export interface Notification {
  pid: string;
  /** `task_reminder` or `sla_breach`. */
  kind: string;
  subject_kind: string;
  subject_pid: string;
  created_at: string;
  read_at: string | null;
}

/** The caller's inbox, newest first, without records they may not read. */
export function notifications(
  unreadOnly = false,
  init?: FetchLike,
): Promise<Notification[]> {
  return api(`/notifications${unreadOnly ? "?unread=true" : ""}`, init);
}

/** How many unread notifications the caller may see. */
export function unreadNotifications(
  init?: FetchLike,
): Promise<{ unread: number; capped: boolean }> {
  return api("/notifications/unread-count", init);
}

/** Mark one notification read. */
export function markNotificationRead(pid: string): Promise<Notification> {
  return api(`/notifications/${pid}/read`, { method: "PUT" });
}

/** Mark the whole inbox read. */
export function markAllNotificationsRead(): Promise<{ marked: number }> {
  return api("/notifications/read-all", { method: "POST" });
}

/** The live forecast; `convertTo` adds one total in a currency at the rate in force (CRM-R53). */
export function forecast(
  options: { convertTo?: string; rateDate?: string } = {},
  init?: FetchLike,
): Promise<{
  as_of: string;
  open_deals: number;
  /** `null` when the caller's policy masks amounts. */
  totals_minor: Record<string, number> | null;
  convert_to: string | null;
  /** Every currency's total converted and added; `null` when not asked for or masked. */
  converted_minor: number | null;
  rate_date: string | null;
  rates: ReportRateUsed[];
  unconverted: ReportUnconverted[];
}> {
  const query = new URLSearchParams();
  if (options.convertTo) {
    query.set("convert_to", options.convertTo);
    if (options.rateDate) query.set("rate_date", options.rateDate);
  }
  const suffix = query.size > 0 ? `?${query}` : "";
  return api(`/forecast${suffix}`, init);
}

/** A saved audience (CRM-R7). */
export interface Segment {
  pid: string;
  name: string;
}

/** The saved audiences a campaign can be sent to. */
export function listSegments(init?: FetchLike): Promise<Segment[]> {
  return api("/segments", init);
}

/** What is sent to make a campaign: a template, or its own subject and body. */
export interface CampaignInput {
  name: string;
  /** ISO 4217; required, never assumed (CRM-T168). */
  currency: string;
  segment_pid?: string;
  template_pid?: string;
  subject?: string;
  body?: string;
  /** `marketing` when absent. */
  purpose?: Purpose;
  consent_jurisdiction?: string | null;
  /** `do_not_resend` when absent. */
  unknown_outcome?: UnknownOutcome;
}

/** Make a campaign (a draft). */
export function createCampaign(input: CampaignInput): Promise<{ pid: string }> {
  return api("/campaigns", { method: "POST", body: input });
}

/** Campaigns. */
export function listCampaigns(init?: FetchLike): Promise<Campaign[]> {
  return api("/campaigns", init);
}

export type CampaignPreview = components["schemas"]["CampaignPreview"];

/** Visible consent counts before the first run. */
export function campaignPreview(
  pid: string,
  init?: FetchLike,
): Promise<CampaignPreview> {
  return api(`/campaigns/${pid}/preview`, init);
}

/** One campaign's funnel + ROI; `convert` counts other currencies at the rate in force (CRM-R52). */
export function campaignFunnel(
  pid: string,
  options: {
    convert?: boolean;
    rateDate?: string;
    /** With `convert`: convert each deal at the rate of the day it closed (CRM-R86). */
    rateBasis?: "close_day";
  } = {},
  init?: FetchLike,
): Promise<{
  campaign: Campaign;
  leads: number;
  won_deals: number;
  /** `null` when the caller's policy masks amounts. */
  won_revenue_minor: number | null;
  roi: Ratio | null;
  /** Won revenue in other currencies: with `convert`, only what had no rate. */
  won_revenue_other_currencies: Record<string, number> | null;
  rate_date: string | null;
  /** `close_day` when each deal was converted at the rate of the day it closed. */
  rate_basis: string | null;
  /** With `rate_basis` `close_day`: the zone each closing day is counted in (CRM-T383). */
  rate_day_zone?: string | null;
  rates: ReportRateUsed[];
  unconverted: ReportUnconverted[];
}> {
  const query = new URLSearchParams();
  if (options.convert) {
    query.set("convert", "true");
    if (options.rateBasis) query.set("rate_basis", options.rateBasis);
    else if (options.rateDate) query.set("rate_date", options.rateDate);
  }
  const suffix = query.size > 0 ? `?${query}` : "";
  return api(`/campaigns/${pid}/funnel${suffix}`, init);
}

/**
 * What a customer's reply puts in its subject, in square brackets, so that the service finds the
 * ticket (CRM-R88): `T-` and the first eight hex digits of the ticket's pid. The same rule as the
 * service's, which also gives it as `reference` on `GET /api/tickets/{pid}`.
 */
export function ticketReference(pid: string): string {
  return `T-${pid.replaceAll("-", "").slice(0, 8).toLowerCase()}`;
}

/** Run (simulated send). */
export function runCampaign(pid: string): Promise<Campaign> {
  return api(`/campaigns/${pid}/run`, { method: "POST" });
}

/** Change what a campaign does with an unknown outcome; audited, refused once it stops sending. */
export function setUnknownOutcome(
  pid: string,
  rule: UnknownOutcome,
): Promise<Campaign> {
  return api(`/campaigns/${pid}/unknown-outcome`, {
    method: "PUT",
    body: { unknown_outcome: rule },
  });
}

/** Campaign status transition. */
export function campaignStatus(pid: string, to: string): Promise<Campaign> {
  return api(`/campaigns/${pid}/status`, { method: "POST", body: { to } });
}

/** Tickets with live breach flags. */
export function listTickets(init?: FetchLike): Promise<Ticket[]> {
  return apiAll("/tickets", init);
}

/** Edit a ticket in place (its title). */
export function editTicket(
  pid: string,
  fields: { title: string },
): Promise<Ticket> {
  return api(`/tickets/${pid}`, { method: "PUT", body: fields });
}

/** Ticket status transition. */
export function ticketStatus(pid: string, to: string): Promise<Ticket> {
  return api(`/tickets/${pid}/status`, { method: "POST", body: { to } });
}

/** A published article that may answer a ticket (CRM-R66). */
export interface SuggestedArticle {
  article_pid: string;
  title: string;
  score: number;
  matched: string[];
}

/** The published articles that share words with the ticket's title, best first. */
export function ticketSuggestions(
  pid: string,
  init?: FetchLike,
): Promise<SuggestedArticle[]> {
  return api(`/tickets/${pid}/suggested-articles`, init);
}

/** The customer answered: a waiting ticket goes back to open and its SLA clock runs again (CRM-R63). */
export function ticketCustomerReply(pid: string): Promise<Ticket> {
  return api(`/tickets/${pid}/customer-reply`, { method: "POST" });
}

/**
 * What the service shows in place of a field the caller may only read masked (CRM-T321). It is
 * not text: saving it back is refused with a `422`, so a client never offers to edit it.
 */
export const MASKED = "•••";

/** One handover of a ticket (CRM-T317): the assignee before and after, and why. */
export interface TicketMovement {
  from_ref: string | null;
  to_ref: string | null;
  /** `person`, or `escalation` when the wait-limit sweep moved it. */
  via: string;
  reason: string;
  actor_ref: string | null;
  created_at: string;
}

/** The theme a person chose for a ticket, what was done, and when it was closed (CRM-T319). */
export interface TicketThemeAssignment {
  theme_key: string;
  theme_label: string;
  action: string | null;
  closed_on: string | null;
}

/** One ticket's handovers, oldest first, and its theme, if it has one. */
export function ticketDetail(
  pid: string,
  init?: FetchLike,
): Promise<{
  movements: TicketMovement[];
  theme: TicketThemeAssignment | null;
}> {
  return api(`/tickets/${pid}`, init);
}

/** The ticket's handovers, oldest first, as its detail lists them. */
export async function ticketMovements(
  pid: string,
  init?: FetchLike,
): Promise<TicketMovement[]> {
  const detail = await api<{ movements: TicketMovement[] }>(
    `/tickets/${pid}`,
    init,
  );
  return detail.movements;
}

/** Hand the ticket to another person and/or team, with a reason (CRM-T317, CRM-T326). */
export function assignTicket(
  pid: string,
  assigneeRef: string | null,
  reason: string,
  team?: string | null,
): Promise<{ pid: string }> {
  const body: Record<string, unknown> = { assignee_ref: assigneeRef, reason };
  if (team !== undefined) body.team = team;
  return api(`/tickets/${pid}/assign`, {
    method: "POST",
    body,
  });
}

/** Articles (searchable). */
export function listArticles(q?: string, init?: FetchLike): Promise<Article[]> {
  return apiAll(`/articles${q ? `?q=${encodeURIComponent(q)}` : ""}`, init);
}

/** One earlier published version of an article, kept when an edit replaced it (CRM-T313). */
export interface ArticleVersion {
  version: number;
  title: string;
  body: string;
  keywords: string | null;
  replaced_at: string;
  replaced_by: string | null;
}

/** The published versions later edits replaced, oldest first. */
export function articleVersions(
  pid: string,
  init?: FetchLike,
): Promise<ArticleVersion[]> {
  return api(`/articles/${pid}/versions`, init);
}

/** Publish / archive an article. */
export function articleStatus(pid: string, to: string): Promise<Article> {
  return api(`/articles/${pid}/status`, { method: "POST", body: { to } });
}

/** The sales dashboard. */
export function salesDashboard(init?: FetchLike): Promise<{
  win_rate: Ratio;
  open_deals: number;
  pipeline_by_stage: Record<string, unknown>;
}> {
  return api("/dashboards/sales", init);
}

/** The SLA dashboard. */
export function slaDashboard(init?: FetchLike): Promise<{
  open_tickets: number;
  by_priority: { priority: string; open: number; breached: number }[];
}> {
  return api("/dashboards/sla", init);
}

// ─── Insight views (read-only derivations; as_of + ETag) ────────────

/** `GET /insights/stale-deals` row. */
export interface StaleDeal {
  pid: string;
  name: string;
  stage: string | null;
  owner_ref: string | null;
  /** Null when the caller's policy masks amounts. */
  amount_minor: number | null;
  currency: string;
  days_in_stage: number;
  stale: boolean;
}

/** One open follow-up (activity with a due date, not done). */
export interface Followup {
  pid: string;
  kind: string;
  summary: string;
  subject_kind: string;
  subject_pid: string;
  actor_ref: string | null;
  due_on: string;
  overdue_days: number | null;
}

/** One rule-disclosed finding. */
export interface Finding {
  rule: string;
  detail: string;
  [key: string]: unknown;
}

/** Stale-deal aging (server derivation disclosed). */
export function staleDeals(
  days?: number,
  init?: FetchLike,
): Promise<{
  as_of: string;
  derivation: string;
  threshold_days: number;
  open_deals: number;
  stale_deals: number;
  deals: StaleDeal[];
}> {
  return api(`/insights/stale-deals${days ? `?days=${days}` : ""}`, init);
}

/** Open follow-ups: overdue + next 30 days (optional kind filter —
 * the renewals convention: due-dated `task` activities). */
export function followups(
  kind?: string,
  init?: FetchLike,
): Promise<{
  as_of: string;
  note: string;
  overdue: Followup[];
  upcoming_30d: Followup[];
  open_by_recorder: Record<string, number>;
}> {
  return api(
    `/insights/followups${kind ? `?kind=${encodeURIComponent(kind)}` : ""}`,
    init,
  );
}

/** Pipeline-hygiene findings. */
export function pipelineHygiene(
  days?: number,
  init?: FetchLike,
): Promise<{ as_of: string; threshold_days: number; findings: Finding[] }> {
  return api(`/insights/pipeline-hygiene${days ? `?days=${days}` : ""}`, init);
}

/** The period sales executive pack. */
export function executivePack(
  window: InsightWindow = {},
  init?: FetchLike,
): Promise<{
  as_of: string;
  window: { from: string; to: string };
  deals_won: number;
  deals_lost: number;
  won_value_by_currency_minor: Record<string, number> | null;
  lost_reasons: Record<string, number>;
  new_leads: number;
  tickets_opened: number;
  tickets_resolved: number;
  campaigns_started: number;
  activities_logged: number;
  consent_withdrawals: number;
  note: string;
}> {
  return api(`/insights/executive${windowQuery(window)}`, init);
}

/** The stored forecast-snapshot series (no interpolation). */
export function forecastTrends(init?: FetchLike): Promise<{
  as_of: string;
  note: string;
  series: Array<{ taken_on: string; totals: Record<string, number> | null }>;
}> {
  return api("/insights/forecast-trends", init);
}

/** A window for a period insight: days (`YYYY-MM-DD`); either end may be left to the service's default. */
export interface InsightWindow {
  from?: string;
  to?: string;
}

/** The `?from=&to=` of a window, or nothing when neither end is given. */
function windowQuery(window: InsightWindow): string {
  const params = new URLSearchParams();
  if (window.from) params.set("from", window.from);
  if (window.to) params.set("to", window.to);
  const query = params.toString();
  return query ? `?${query}` : "";
}

/** One service level measure over a window (CRM-T315). */
export interface AttainmentMeasure {
  met: number;
  missed: number;
  /** Due in the window, but neither done nor past due on the SLA clock yet. */
  undecided: number;
  /** `met / (met + missed)`; no value when nothing was decided. */
  attained: Ratio;
}

/** A deadline counted in the attainment. */
export interface AttainmentDeadline {
  pid: string;
  title: string;
  priority: string;
  status: string;
  measure: "first_response" | "resolution";
  due_at: string;
  outcome: "met" | "missed" | "undecided";
}

/** First-response and resolution attainment over a window, the trailing 30 days by default (CRM-T315). */
export function slaAttainment(
  window: InsightWindow = {},
  init?: FetchLike,
): Promise<{
  as_of: string;
  derivation: string;
  window: { from: string; to: string };
  first_response: AttainmentMeasure;
  resolution: AttainmentMeasure;
  deadlines: AttainmentDeadline[];
}> {
  return api(`/insights/sla-attainment${windowQuery(window)}`, init);
}

/** An open or pending ticket nothing has touched for a while (CRM-T317). */
export interface StuckTicket {
  pid: string;
  title: string;
  priority: string;
  status: string;
  assignee_ref: string | null;
  last_touched_at: string;
  idle_days: number;
}

/** The open and pending tickets untouched (no change, activity or handover) for `days` or more, 1 to 365, longest idle first. */
export function stuckTickets(
  days = 7,
  init?: FetchLike,
): Promise<{
  as_of?: string;
  derivation: string;
  days: number;
  tickets: StuckTicket[];
}> {
  return api(`/insights/stuck-tickets?days=${days}`, init);
}

/** The SLA breach register + per-assignee workload. */
export function slaRegister(init?: FetchLike): Promise<{
  as_of: string;
  derivation: string;
  breaches: Array<{
    pid: string;
    title: string;
    priority: string;
    status: string;
    assignee_ref: string | null;
    breached: string;
    overdue_hours: number;
  }>;
  workload: Array<{
    assignee_ref: string;
    open: number;
    breached: number;
    at_risk_4h: number;
  }>;
}> {
  return api("/insights/sla", init);
}

/** The DPO view: consent coverage + duplicates. */
export function dpo(init?: FetchLike): Promise<{
  as_of: string;
  note: string;
  contacts: number;
  consent_coverage: Record<string, number>;
  window_days: number;
  withdrawals_in_window: number;
  consent_events_by_source: Record<string, number>;
  duplicate_person_refs: Array<{
    person_ref: string;
    contacts: Array<{ pid: string; display_name: string }>;
  }>;
}> {
  return api("/insights/dpo", init);
}

/** Relationship-cadence aging (untouched contacts/accounts). */
export function cadence(
  days?: number,
  init?: FetchLike,
): Promise<{
  as_of: string;
  derivation: string;
  threshold_days: number;
  untouched_contacts: Array<{
    pid: string;
    display_name: string;
    stakeholder_role: string | null;
    days_since_touch: number;
    has_next_touch: boolean;
  }>;
  untouched_accounts: Array<{
    pid: string;
    display_name: string;
    stakeholder_role: string | null;
    days_since_touch: number;
  }>;
  contacts_without_next_touch: number;
}> {
  return api(`/insights/cadence${days ? `?days=${days}` : ""}`, init);
}

/** Engagement workload (touches, kinds, recorded sentiment). */
export function engagementWorkload(
  days?: number,
  init?: FetchLike,
): Promise<{
  as_of: string;
  window_days: number;
  touches: number;
  per_recorder_month: Record<string, number>;
  /** The IANA zone the months above are counted in: the organization's. */
  time_zone?: string;
  per_kind: Record<string, number>;
  sentiment: Record<string, number>;
  note: string;
}> {
  return api(`/insights/engagement${days ? `?days=${days}` : ""}`, init);
}

/** Stage funnel for one pipeline (audit-derived, honest ratios). */
export function funnel(
  pipelinePid: string,
  init?: FetchLike,
): Promise<{
  as_of: string;
  pipeline: { pid: string; name: string };
  derivation: string;
  stages: Array<{
    stage: string;
    position: number;
    is_won: boolean;
    is_lost: boolean;
    entered: number;
    conversion_from_previous: {
      numerator: number;
      denominator: number;
      value: number | null;
    } | null;
  }>;
}> {
  return api(
    `/insights/funnel?pipeline=${encodeURIComponent(pipelinePid)}`,
    init,
  );
}

/** Member-account health (+ silent list). */
export function membersHealth(
  days?: number,
  init?: FetchLike,
): Promise<{
  as_of: string;
  derivation: string;
  threshold_days: number;
  silent_accounts: number;
  accounts: Array<{
    pid: string;
    display_name: string;
    tier: string;
    stakeholder_role: string | null;
    membership: {
      status: string;
      joined_on: string;
      renewal_on: string | null;
    } | null;
    contacts: number;
    days_since_touch: number;
    silent: boolean;
    open_followups: number;
    open_tickets: number;
  }>;
}> {
  return api(`/insights/members${days ? `?days=${days}` : ""}`, init);
}

/** Per-account consent rollup (DPO). */
export function consentByAccount(
  days?: number,
  init?: FetchLike,
): Promise<{
  as_of: string;
  window_days: number;
  note: string;
  accounts: Array<{
    pid: string;
    display_name: string;
    consent_coverage: Record<string, number>;
    withdrawals_in_window: number;
  }>;
}> {
  return api(
    `/insights/consent-by-account${days ? `?days=${days}` : ""}`,
    init,
  );
}

/** The declared-stakeholder register + power–interest grid. */
export function stakeholdersView(init?: FetchLike): Promise<{
  as_of: string;
  note: string;
  by_role: Record<
    string,
    Array<{
      pid: string;
      display_name: string;
      marketing_consent: string;
      influence: number | null;
      interest: number | null;
      days_since_touch: number;
    }>
  >;
  grid: Record<string, number>;
  stakeholders_without_grid_scores: number;
  undeclared_contacts: number;
  account_roles: Array<{ pid: string; display_name: string; role: string }>;
}> {
  return api("/insights/stakeholders", init);
}

/** The innovation-partnership register. */
export function partnershipsRegister(init?: FetchLike): Promise<{
  as_of: string;
  by_kind: Record<string, number>;
  by_stage: Record<string, number>;
  register: Array<{
    pid: string;
    account_pid: string;
    account: string | null;
    kind: string;
    stage: string;
    summary: string;
    started_on: string | null;
  }>;
}> {
  return api("/insights/partnerships", init);
}

/** Membership renewals due + the lapsed list. */
export function membershipsView(
  days?: number,
  init?: FetchLike,
): Promise<{
  as_of: string;
  window_days: number;
  memberships: number;
  renewals_due: Array<{
    pid: string;
    account: string | null;
    status: string;
    joined_on: string;
    renewal_on: string | null;
  }>;
  lapsed: Array<{ pid: string; account: string | null; status: string }>;
}> {
  return api(`/insights/memberships${days ? `?days=${days}` : ""}`, init);
}

/**
 * Take a time-limited emergency read elevation (CRM-T44). The reason is
 * recorded and reviewed later by someone else; the grant lifts masking for
 * reads only.
 */
export function requestBreakGlass(
  reason: string,
  minutes: number,
  idempotencyKey?: string,
): Promise<{ pid: string; expires_at: string; minutes: number }> {
  return api("/break-glass", {
    method: "POST",
    body: { reason, minutes },
    idempotencyKey,
  });
}

/** One break-glass grant as the review list shows it. */
export interface BreakGlassGrant {
  pid: string;
  subject: string;
  reason: string;
  granted_at: string;
  expires_at: string;
  reviewed_at: string | null;
  reviewed_by: string | null;
  review_note: string | null;
}

/** Grants newest first plus the unreviewed count (admin/service tier). */
export function listBreakGlass(
  init?: FetchLike,
): Promise<{ unreviewed: number; grants: BreakGlassGrant[] }> {
  return api("/break-glass", init);
}

/** A background job the queue set aside for a person (CRM-T384). Of its arguments only the campaign is sent. */
export interface WaitingJob {
  id: string;
  /** The worker it is for, such as `CampaignSendWorker`. */
  name: string;
  /** The campaign a send is for; null for another worker's job. */
  campaign_pid: string | null;
  campaign_name: string | null;
  /** `needs_review` when its worker was lost, `failed` when its last try failed. */
  status: string;
  attempts: number;
  reason: string | null;
  queued_at: string;
  waiting_since: string;
}

/** The jobs waiting for a person, oldest first (admin tier). `read` is false with no queue. */
export function listWaitingJobs(init?: FetchLike): Promise<{
  read: boolean;
  jobs: WaitingJob[];
  truncated: boolean;
  note: string;
}> {
  return api("/operations/jobs/waiting", init);
}

/** What an administrator does with a waiting job: run it again, or give it up. */
export type JobAct = "release" | "clear";

/** Run a waiting job again, or clear it so it never runs; `409` when it no longer waits. */
export function actOnWaitingJob(
  id: string,
  act: JobAct,
  idempotencyKey?: string,
): Promise<{ id: string; status: string }> {
  return api(`/operations/jobs/${id}/${act}`, {
    method: "POST",
    idempotencyKey,
  });
}

/** Record the review of one grant; refused for the grantee, once only. */
export function reviewBreakGlass(
  pid: string,
  note: string,
  idempotencyKey?: string,
): Promise<{ pid: string; reviewed_by: string }> {
  return api(`/break-glass/${pid}/review`, {
    method: "POST",
    body: { note },
    idempotencyKey,
  });
}

/** What a workflow looks at: the segment filter language (CRM-R40). */
export interface WorkflowConditions {
  statuses: string[];
  channels: string[];
  account_tiers: string[];
  /** For a lead_created workflow: the lead sources to include. */
  sources: string[];
}

/** One thing a workflow does. The set is closed. */
export type WorkflowAction =
  | {
      type: "create_task";
      summary: string;
      assignee_ref?: string | null;
      due_in_days?: number | null;
    }
  | { type: "notify"; recipient_ref: string }
  | { type: "set_field"; field: string; value: string | null }
  | { type: "enrol_nurture"; sequence_pid: string }
  | { type: "send_webhook"; event: string }
  | {
      type: "assign_owner";
      pool: string[];
      strategy: "round_robin" | "least_open";
      notify: boolean;
    };

/** A workflow rule. */
export interface Workflow {
  pid: string;
  name: string;
  enabled: boolean;
  trigger: string;
  every_minutes: number | null;
  conditions: WorkflowConditions;
  actions: WorkflowAction[];
  updated_at: string;
}

/** What is sent to save or replace a workflow. */
export type WorkflowInput = Omit<Workflow, "pid" | "updated_at">;

/** One action of a run, or of a dry run. */
export interface WorkflowStep {
  action: string;
  result: string;
  detail: string;
}

/** One run: why it fired and what it did. */
export interface WorkflowRun {
  pid: string;
  workflow_pid: string;
  workflow_name: string;
  trigger: string;
  subject_kind: string;
  subject_pid: string;
  depth: number;
  outcome: string;
  reason: string;
  steps: WorkflowStep[];
  created_at: string;
}

/** What a workflow would do to the current data. */
export interface WorkflowDryRun {
  examined: number;
  would_fire: number;
  truncated: boolean;
  samples: {
    subject_kind: string;
    subject_pid: string;
    steps: WorkflowStep[];
  }[];
}

/** The workflow rules. */
export function listWorkflows(init?: FetchLike): Promise<Workflow[]> {
  return api("/workflows", init);
}

/** Make a workflow. */
export function saveWorkflow(input: WorkflowInput): Promise<{ pid: string }> {
  return api("/workflows", { method: "POST", body: input });
}

/** Replace a workflow. */
export function replaceWorkflow(
  pid: string,
  input: WorkflowInput,
): Promise<{ pid: string }> {
  return api(`/workflows/${pid}`, { method: "PUT", body: input });
}

/** Delete a workflow; its run log stays. */
export function deleteWorkflow(pid: string): Promise<{ pid: string }> {
  return api(`/workflows/${pid}`, { method: "DELETE" });
}

/** Try a workflow against the current data; changes and sends nothing. */
export function dryRunWorkflow(pid: string): Promise<WorkflowDryRun> {
  return api(`/workflows/${pid}/dry-run`, { method: "POST" });
}

/** The newest runs of a workflow. */
export function workflowRuns(
  pid: string,
  init?: FetchLike,
): Promise<WorkflowRun[]> {
  return api(`/workflows/${pid}/runs`, init);
}

/** A declared custom field (CRM-R41). */
export interface CustomField {
  pid: string;
  entity: "contact" | "account" | "lead" | "deal";
  key: string;
  label: string;
  kind: "text" | "number" | "date" | "choice";
  choices: string[];
  sensitivity: "business" | "personal" | "sensitive";
  position: number;
}

/** A custom field of one record, with its value. */
export interface CustomFieldValue {
  key: string;
  label: string;
  kind: CustomField["kind"];
  sensitivity: CustomField["sensitivity"];
  choices: string[];
  /** `null` when none is set, or when a masked read hides it. */
  value: string | number | null;
  masked: boolean;
}

/** What is sent to declare a field. */
export type CustomFieldInput = Pick<
  CustomField,
  "entity" | "key" | "label" | "kind" | "choices" | "sensitivity"
>;

/** The declared custom fields. */
export function listCustomFields(init?: FetchLike): Promise<CustomField[]> {
  return api("/custom-fields", init);
}

/** Declare a custom field. */
export function createCustomField(
  input: CustomFieldInput,
): Promise<{ pid: string }> {
  return api("/custom-fields", { method: "POST", body: input });
}

/** Delete a custom field and every value it holds. */
export function deleteCustomField(pid: string): Promise<{ pid: string }> {
  return api(`/custom-fields/${pid}`, { method: "DELETE" });
}

/** The custom fields of a record with their values. */
export function getCustomFieldValues(
  kind: LinkKind,
  pid: string,
  init?: FetchLike,
): Promise<CustomFieldValue[]> {
  return api(`/${kind}/${pid}/custom-fields`, init);
}

/** Set or clear (`null`) values on a record. */
export function setCustomFieldValues(
  kind: LinkKind,
  pid: string,
  values: Record<string, string | number | null>,
): Promise<CustomFieldValue[]> {
  return api(`/${kind}/${pid}/custom-fields`, {
    method: "PUT",
    body: { values },
  });
}

/** A file attached to a record (CRM-R42). */
export interface Attachment {
  pid: string;
  name: string;
  content_type: string;
  size_bytes: number;
  sha256: string;
  uploaded_by: string | null;
  created_at: string;
}

/** The files attached to a record. */
export function listAttachments(
  kind: LinkKind,
  pid: string,
  init?: FetchLike,
): Promise<Attachment[]> {
  return api(`/${kind}/${pid}/attachments`, init);
}

/** Attach a file to a record. */
export function uploadAttachment(
  kind: LinkKind,
  pid: string,
  file: File,
): Promise<Attachment> {
  return apiUpload(
    `/${kind}/${pid}/attachments?name=${encodeURIComponent(file.name)}`,
    file,
  );
}

/** Delete an attached file. */
export function deleteAttachment(pid: string): Promise<{ pid: string }> {
  return api(`/attachments/${pid}`, { method: "DELETE" });
}

/** Where a file is downloaded from (the browser follows it; the service sends it as an attachment). */
export function attachmentUrl(pid: string): string {
  return `/api/proxy/attachments/${pid}/content`;
}

/** Which CSV column holds what for a contact import (CRM-R43). */
export interface ContactImportMapping {
  display_name?: string | null;
  email?: string | null;
  given_name?: string | null;
  family_name?: string | null;
  job_title?: string | null;
  consent_jurisdiction?: string | null;
}

/** Which CSV column holds what for an account import. */
export interface AccountImportMapping {
  display_name?: string | null;
  organization_ref?: string | null;
  tier?: string | null;
  industry?: string | null;
}

/** The kinds of record that can be imported besides leads. */
export type ImportKind = "contacts" | "accounts";

/** The mapping for a kind of import. */
export type RecordImportMapping = ContactImportMapping & AccountImportMapping;

/** The answer to a preview of a contact or account import. */
export interface RecordImportPreview {
  columns: string[];
  rows: number;
  suggested_mapping: RecordImportMapping;
  report: LeadImportRow[] | null;
  valid: number;
  invalid: number;
  likely_duplicates: number;
  duplicates_partial: boolean;
}

/** One contact or account import record. */
export interface RecordImport extends LeadImport {
  kind: "contact" | "account";
  failed_count: number;
}

const importPath = (kind: ImportKind) =>
  kind === "contacts" ? "/contact-imports" : "/account-imports";

/** Read a CSV and report each row; saves nothing. */
export function previewRecordImport(
  kind: ImportKind,
  csv: string,
  mapping?: RecordImportMapping,
): Promise<RecordImportPreview> {
  return api(`${importPath(kind)}/preview`, {
    method: "POST",
    body: mapping ? { csv, mapping } : { csv },
  });
}

/** Save the valid rows as contacts or accounts. */
export function commitRecordImport(
  kind: ImportKind,
  fields: {
    csv: string;
    mapping: RecordImportMapping;
    source_note: string;
    obtained_on: string;
    skip_likely_duplicates: boolean;
  },
  idempotencyKey?: string,
): Promise<RecordImport> {
  return api(importPath(kind), {
    method: "POST",
    body: fields,
    idempotencyKey,
  });
}

/** Take an import back: records nobody has used since are removed, the rest kept. */
export function undoRecordImport(
  kind: ImportKind,
  pid: string,
): Promise<{ removed: number; kept: number }> {
  return api(`${importPath(kind)}/${pid}/undo`, { method: "POST" });
}

/** A tag, with how many records carry it. */
export interface Tag {
  pid: string;
  name: string;
  uses: number;
}

/** The tags. */
export function listTags(init?: FetchLike): Promise<Tag[]> {
  return api("/tags", init);
}

/** The names of the tags on a record (refused for a masked read). */
export function getRecordTags(
  kind: LinkKind,
  pid: string,
  init?: FetchLike,
): Promise<string[]> {
  return api(`/${kind}/${pid}/tags`, init);
}

/**
 * Change a record's tags from the ones shown (`from`) to `tags`; a new name becomes a tag. The service
 * applies only the difference, so a change someone else made since stays (CRM-T434).
 */
export function setRecordTags(
  kind: LinkKind,
  pid: string,
  tags: string[],
  from: string[],
): Promise<string[]> {
  return api(`/${kind}/${pid}/tags`, { method: "PUT", body: { tags, from } });
}

/** What a report asks (CRM-R48). */
export interface ReportSpec {
  kind: "contact" | "account" | "lead" | "deal" | "ticket";
  group_by: string;
  measure: "count" | "sum_amount";
  filter: Record<string, string[]>;
  from?: string | null;
  to?: string | null;
  /** Show a sum of amounts in this currency (CRM-R50). */
  convert_to?: string | null;
  /** The day whose exchange rates are used; today when absent. */
  rate_date?: string | null;
  /** `close_day`: each deal at the rate of the day it closed; closed deals only (CRM-R83). */
  rate_basis?: "close_day" | null;
}

/** An exchange rate a converted report used. */
export interface ReportRateUsed {
  from: string;
  to: string;
  rate: string;
  effective_on: string;
  source: string;
  /** The recorded rate is for the reverse pair, so the amount was divided by it. */
  inverted: boolean;
}

/** Sums in one currency that had no rate and were left out of a converted report. */
export interface ReportUnconverted {
  currency: string;
  groups: number;
  amount_minor_text?: string;
  amount_minor: number;
}

/** One row of a report's answer. */
export interface ReportRow {
  group: string;
  /** For a sum of amounts: sums are never added across currencies. */
  currency: string | null;
  value_text?: string;
  value: number;
}

/** What a report found. */
export interface ReportResult {
  spec: ReportSpec;
  as_of: string;
  rows: ReportRow[];
  truncated: boolean;
  rate_date: string | null;
  rates: ReportRateUsed[];
  unconverted: ReportUnconverted[];
  /** Groups with fewer records than this are left out (CRM-R78); `0` when none are. */
  min_cell_size: number;
  /** How many were left out. */
  suppressed: number;
  note: string;
  /** The IANA zone of its months, fiscal periods and from/to days (CRM-T171). */
  time_zone: string;
  /** The month (1 to 12) the fiscal year starts in. */
  fiscal_year_start_month: number;
}

/** The organization's calendar and public commercial sender details (CRM-T171, CRM-T166). */
export interface OrganizationSettings {
  time_zone: string;
  fiscal_year_start_month: number;
  /** After how many days (1 to 365) an open deal with no stage move or activity is stalled. */
  stalled_after_days: number;
  sender_name: string | null;
  postal_address: string | null;
  contact_link: string | null;
  updated_at: string;
  set_by: string | null;
  /** Today in the organization's zone. */
  today: string;
}

/** The organization's time zone and fiscal year start. */
export function organizationSettings(
  init?: FetchLike,
): Promise<OrganizationSettings> {
  return api("/settings/organization", init);
}

/** Set them (an administrator's). */
export function setOrganizationSettings(input: {
  time_zone: string;
  fiscal_year_start_month: number;
  /** Absent keeps the stored value. */
  stalled_after_days?: number;
  /** For each sender field, omit to keep or send null to clear. */
  sender_name?: string | null;
  postal_address?: string | null;
  contact_link?: string | null;
}): Promise<OrganizationSettings> {
  return api("/settings/organization", { method: "PUT", body: input });
}

/** A saved report. */
export interface Report {
  pid: string;
  owner_ref: string;
  mine: boolean;
  name: string;
  spec: ReportSpec;
  shared: boolean;
  updated_at: string;
}

/** Answer a report specification now; saves nothing. */
export function runReport(spec: ReportSpec): Promise<ReportResult> {
  return api("/reports/run", { method: "POST", body: spec });
}

/** Your saved reports and everyone's shared ones. */
export function listReports(init?: FetchLike): Promise<Report[]> {
  return api("/reports", init);
}

/** Save a report. */
export function saveReport(input: {
  name: string;
  spec: ReportSpec;
  shared: boolean;
}): Promise<{ pid: string }> {
  return api("/reports", { method: "POST", body: input });
}

/** Delete a report you own. */
export function deleteReport(pid: string): Promise<{ pid: string }> {
  return api(`/reports/${pid}`, { method: "DELETE" });
}

/** Run a saved report. */
export function runSavedReport(
  pid: string,
  init?: FetchLike,
): Promise<ReportResult> {
  return api(`/reports/${pid}/run`, init);
}

/** An amount in one currency, in minor units. */
export interface AttributionAmount {
  currency: string;
  amount_minor_text?: string;
  amount_minor: number;
}

/** What one campaign earns of the won revenue. */
export interface AttributionCampaign {
  campaign_pid: string;
  name: string;
  touches: number;
  deals: number;
  /** Per currency: currencies are never added together. */
  credit: AttributionAmount[];
}

/** How the revenue of won deals is shared among the campaigns that touched the buyer. */
export interface Attribution {
  model: string;
  window_days: number;
  /** The e-mail touches counted: sent, opened, clicked (CRM-R58). */
  touches: string[];
  as_of: string;
  deals: number;
  unattributed_deals: number;
  unattributed: AttributionAmount[];
  campaigns: AttributionCampaign[];
  /** The IANA zone the window's days are counted in: the organization's (CRM-T383). */
  time_zone?: string;
  truncated: boolean;
  /** With `convert_to`: the currency every figure is in (CRM-R51). */
  convert_to: string | null;
  rate_date: string | null;
  /** `close_day` when each deal's share was converted at the rate of the day it closed (CRM-R85). */
  rate_basis: string | null;
  /** With `time_decay`: the half-life used, in days (CRM-R89). */
  half_life_days: number | null;
  /** With `position`: the share each of the first and last touches got, in percent (CRM-R90). */
  end_percent: number | null;
  /** The seconds after sending before which an open did not count, when one was asked for. */
  min_open_seconds: number | null;
  /** The seconds after sending before which a click did not count, when one was asked for. */
  min_click_seconds: number | null;
  rates: ReportRateUsed[];
  unconverted: ReportUnconverted[];
  note: string;
}

/** Share the won revenue among campaigns under `model` (CRM-R49). */
export function attribution(
  params: {
    model: "first" | "last" | "linear" | "time_decay" | "position";
    windowDays: number;
    from?: string;
    to?: string;
    convertTo?: string;
    rateDate?: string;
    /** With `convertTo`: convert each deal's share at the rate of the day it closed (CRM-R85). */
    rateBasis?: "close_day";
    /** With `time_decay`: a touch's weight halves every this many days, 4 to 90 (CRM-R89). */
    halfLifeDays?: number;
    /** With `position`: the share of each of the first and last touches, 1 to 49 (CRM-R90). */
    endPercent?: number;
    /** With opens counted: an open sooner than this many seconds after sending is left out. */
    minOpenSeconds?: number;
    /** With clicks counted: a click sooner than this many seconds after sending is left out (CRM-R91). */
    minClickSeconds?: number;
    /** Which e-mail touches count; the service's default is `sent` alone. */
    touches?: ("sent" | "opened" | "clicked")[];
  },
  init?: FetchLike,
): Promise<Attribution> {
  const query = new URLSearchParams({
    model: params.model,
    window_days: String(params.windowDays),
  });
  if (params.touches?.length) query.set("touches", params.touches.join(","));
  if (params.halfLifeDays)
    query.set("half_life_days", String(params.halfLifeDays));
  if (params.endPercent) query.set("end_percent", String(params.endPercent));
  if (params.minOpenSeconds)
    query.set("min_open_seconds", String(params.minOpenSeconds));
  if (params.minClickSeconds)
    query.set("min_click_seconds", String(params.minClickSeconds));
  if (params.from) query.set("from", params.from);
  if (params.to) query.set("to", params.to);
  if (params.convertTo) {
    query.set("convert_to", params.convertTo);
    if (params.rateBasis) query.set("rate_basis", params.rateBasis);
    else if (params.rateDate) query.set("rate_date", params.rateDate);
  }
  return api(`/attribution?${query}`, init);
}

/** A recorded exchange rate (CRM-R50). */
export interface FxRate {
  pid: string;
  from: string;
  to: string;
  /** How many `to` one `from` buys, as a decimal text. */
  rate: string;
  effective_on: string;
  source: string;
  set_by: string;
}

/** The recorded exchange rates, newest first. */
export function listFxRates(init?: FetchLike): Promise<FxRate[]> {
  return apiAll("/fx-rates", init);
}

/** Set the rate of a pair on a day, replacing any already there. */
export function setFxRate(input: {
  from: string;
  to: string;
  rate: string;
  effective_on: string;
  source: string;
}): Promise<FxRate> {
  return api("/fx-rates", { method: "PUT", body: input });
}

/** Remove a recorded rate. */
export function deleteFxRate(pid: string): Promise<{ pid: string }> {
  return api(`/fx-rates/${pid}`, { method: "DELETE" });
}

/** What the sweep does with a ticket that has waited too long for the customer (CRM-R69). */
export type WaitLimitAction = "flag" | "resolve" | "escalate";

/** The times promised to a ticket of one priority (CRM-R11). */
export interface SlaPolicy {
  pid: string;
  priority: string;
  first_response_minutes: number;
  resolution_minutes: number;
  /** The business calendar the targets are counted on; `null` for round the clock. */
  calendar_pid: string | null;
  max_wait_minutes: number | null;
  wait_limit_action: WaitLimitAction;
  escalate_to: string | null;
  auto_close_days: number | null;
}

/** What a person sets on a policy; its calendar has a route of its own. */
export type SlaPolicyInput = Omit<SlaPolicy, "pid" | "calendar_pid">;

/** The policies, at most one for a priority. */
export function listSlaPolicies(init?: FetchLike): Promise<SlaPolicy[]> {
  return api("/sla-policies", init);
}

/** Make the policy of a priority that has none. */
export function createSlaPolicy(
  input: SlaPolicyInput & Pick<SlaPolicy, "calendar_pid">,
): Promise<SlaPolicy> {
  return api("/sla-policies", { method: "POST", body: input });
}

/** Change a policy: only what is sent changes, and `null` clears (CRM-T438). */
export function updateSlaPolicy(
  pid: string,
  change: Partial<Omit<SlaPolicyInput, "priority">>,
): Promise<SlaPolicy> {
  return api(`/sla-policies/${pid}`, { method: "PUT", body: change });
}

/** Remove a policy; tickets already open keep their deadlines. */
export function deleteSlaPolicy(pid: string): Promise<{ pid: string }> {
  return api(`/sla-policies/${pid}`, { method: "DELETE" });
}

/** Count a policy's targets on a business calendar, or round the clock again (`null`). */
export function setSlaPolicyCalendar(
  pid: string,
  calendarPid: string | null,
): Promise<SlaPolicy> {
  return api(`/sla-policies/${pid}/calendar`, {
    method: "PUT",
    body: { calendar_pid: calendarPid },
  });
}

/** One working window, `HH:MM` to a later `HH:MM`. */
export interface WorkingWindow {
  start: string;
  end: string;
}

/** The working windows of each weekday; a day with none is a day off. */
export type WorkingWeek = Record<
  "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun",
  WorkingWindow[]
>;

/** Working hours, a time zone and holidays (CRM-R45). */
export interface BusinessCalendar {
  pid: string;
  name: string;
  timezone: string;
  week: WorkingWeek;
  /** ISO dates. */
  holidays: string[];
  /** How many SLA policies use it. */
  in_use: number;
}

/** What a person sets on a calendar. */
export type BusinessCalendarInput = Omit<BusinessCalendar, "pid" | "in_use">;

/** The business calendars, by name. */
export function listBusinessCalendars(
  init?: FetchLike,
): Promise<BusinessCalendar[]> {
  return api("/business-calendars", init);
}

/** Make a calendar. */
export function createBusinessCalendar(
  input: BusinessCalendarInput,
): Promise<{ pid: string }> {
  return api("/business-calendars", { method: "POST", body: input });
}

/** Replace a calendar; tickets already open keep their deadlines. */
export function replaceBusinessCalendar(
  pid: string,
  input: BusinessCalendarInput,
): Promise<{ pid: string }> {
  return api(`/business-calendars/${pid}`, { method: "PUT", body: input });
}

/** Remove a calendar no policy uses (`409` while one does). */
export function deleteBusinessCalendar(pid: string): Promise<{ pid: string }> {
  return api(`/business-calendars/${pid}`, { method: "DELETE" });
}

/** An article in a public search (CRM-R57). */
export interface KbListing {
  pid: string;
  title: string;
  /** The start of the article's text. */
  snippet: string;
  keywords: string | null;
  version: number;
  updated_at: string;
}

/** A published article as the public reads it: plain text, to be shown as text. */
export interface KbArticle {
  pid: string;
  title: string;
  body: string;
  keywords: string | null;
  version: number;
  updated_at: string;
}

/** Published articles, or those matching `q`. No sign-in needed. */
export function kbSearch(q?: string, init?: FetchLike): Promise<KbListing[]> {
  const query = q?.trim() ? `?q=${encodeURIComponent(q.trim())}` : "";
  return api(`/kb/articles${query}`, init);
}

/** One published article. No sign-in needed. */
export function kbArticle(pid: string, init?: FetchLike): Promise<KbArticle> {
  return api(`/kb/articles/${pid}`, init);
}

/** "This helped" or "this did not" for a published article; anonymous. */
export function kbFeedback(pid: string, helpful: boolean): Promise<unknown> {
  return api(`/kb/articles/${pid}/feedback`, {
    method: "POST",
    body: { helpful },
  });
}

/** One article's counts in the deflection report. */
export interface KbArticleStats {
  pid: string;
  title: string;
  views: number;
  helpful_yes: number;
  helpful_no: number;
}

/** What the public knowledge base did, beside the tickets raised (CRM-R57). */
export interface KbDeflection {
  from: string;
  to: string;
  days: number;
  views: number;
  searches: number;
  searches_without_result: number;
  helpful_yes: number;
  helpful_no: number;
  tickets_opened: number;
  /** `value` is null when there was nothing to compare. */
  deflection: Ratio;
  top_articles: KbArticleStats[];
  note: string;
  /** The IANA zone the period's days are counted in: the organization's (CRM-T383). */
  time_zone?: string;
}

/** The public knowledge base's counts over the last `days` days. */
export function kbDeflection(
  days = 30,
  init?: FetchLike,
): Promise<KbDeflection> {
  return api(`/insights/kb-deflection?days=${days}`, init);
}

/** One tier of a commission plan (CRM-R59). */
export interface CommissionTier {
  /** Where it starts, as a percentage of the quota. */
  from_percent: number;
  /** What it pays on the revenue in its band, in basis points (500 is 5%). */
  rate_bps: number;
}

/** A commission plan. */
export interface CommissionPlan {
  pid: string;
  name: string;
  tiers: CommissionTier[];
  /** How many quotas are paid under it. */
  quotas: number;
  set_by: string;
}

/** A quota: what a worker is to win in a period, in one currency. */
export interface Quota {
  pid: string;
  owner_ref: string;
  period_from: string;
  period_to: string;
  currency: string;
  amount_minor: number;
  /** `amount_minor` as exact decimal text (CRM-T398); absent from a service before it. */
  amount_minor_text?: string;
  plan_pid: string | null;
  set_by: string;
}

/** What one tier of a plan paid. */
export interface CommissionBand {
  from_percent: number;
  to_percent: number | null;
  revenue_minor: number;
  rate_bps: number;
  commission_minor: number;
}

/** A worker's attainment of one quota. */
export interface QuotaAttainment {
  quota_pid: string;
  owner_ref: string;
  period_from: string;
  period_to: string;
  currency: string;
  quota_minor: number;
  revenue_minor: number;
  won_deals: number;
  attainment: Ratio;
  remaining_minor: number;
  /** Won revenue in other currencies, never converted. */
  other_currencies: Record<string, number>;
  plan: string | null;
  commission_minor: number | null;
  /** The amounts as exact decimal text (CRM-T398); absent from a service before it. */
  quota_minor_text?: string;
  revenue_minor_text?: string;
  remaining_minor_text?: string;
  commission_minor_text?: string | null;
  other_currencies_text?: Record<string, string>;
  bands: CommissionBand[];
}

/** The commission plans. Admin only. */
export function listCommissionPlans(
  init?: FetchLike,
): Promise<CommissionPlan[]> {
  return api("/commission-plans", init);
}

/** Set the plan of that name, replacing its tiers. */
export function setCommissionPlan(input: {
  name: string;
  tiers: CommissionTier[];
}): Promise<CommissionPlan> {
  return api("/commission-plans", { method: "PUT", body: input });
}

/** Remove a plan no quota is paid under. */
export function deleteCommissionPlan(pid: string): Promise<{ pid: string }> {
  return api(`/commission-plans/${pid}`, { method: "DELETE" });
}

/** The quotas, latest period first. */
export function listQuotas(init?: FetchLike): Promise<Quota[]> {
  return api("/quotas", init);
}

/** Set a worker's quota for a period in a currency. */
export function setQuota(input: {
  owner_ref: string;
  period_from: string;
  period_to: string;
  currency: string;
  amount_minor: number;
  plan_pid?: string | null;
}): Promise<Quota> {
  return api("/quotas", { method: "PUT", body: input });
}

/** One worker's share of a deal, in basis points (CRM-R65). */
export interface DealShare {
  owner_ref: string;
  share_bps: number;
}

/** Credit a deal to several workers; the shares add up to 10000. */
export function setDealSplit(
  dealPid: string,
  shares: DealShare[],
): Promise<{ deal_pid: string; shares: DealShare[] }> {
  return api(`/quotas/splits/${dealPid}`, { method: "PUT", body: { shares } });
}

/** Credit the deal wholly to its owner again. */
export function deleteDealSplit(dealPid: string): Promise<{ pid: string }> {
  return api(`/quotas/splits/${dealPid}`, { method: "DELETE" });
}

/** What the PPM bridge sent (or, in stub mode, would send) for a won deal (CRM-R72). */
export interface DealDelivery {
  deal_pid: string;
  /** `stub`: nothing was sent. */
  mode: "stub" | "http";
  sent: boolean;
  ppm_idea_pid: string | null;
  already_opened: boolean;
  idea: { title: string; pitch: string; tags: string[] };
}

/** Open a delivery idea in the project portfolio service for a won deal; once per deal. */
export function openDelivery(dealPid: string): Promise<DealDelivery> {
  return api(`/bridges/ppm/deals/${dealPid}`, { method: "POST" });
}

/** What a worker-service import did (CRM-R73); members are `person:` references (CRM-D17). */
export interface TeamImport {
  mode: "stub" | "http";
  teams: Team[];
  skipped: { department: string; reason: string }[];
  without_department: number;
  /** Workers whose `person_ref` was missing or not a `person:` URN; they join no team. */
  without_person_ref: number;
}

/** Set a team per department from the worker service's active workers. */
export function importTeams(): Promise<TeamImport> {
  return api("/bridges/wpm/teams-import", { method: "POST" });
}

/** What an employment check against the worker service did (CRM-R94). */
export interface EmploymentCheck {
  mode: "stub" | "http";
  organization_ref: string | null;
  asked: number;
  batches: number;
  workers: number;
  recorded: number;
  already_paused: number;
  left_by_event: number;
}

/** Ask the worker service which contacts are its workers, and pause their marketing. */
export function checkEmployment(): Promise<EmploymentCheck> {
  return api("/bridges/wpm/employment-check", { method: "POST" });
}

/** Credit taken back from one worker on a won deal (CRM-R71). */
export interface Clawback {
  owner_ref: string;
  amount_minor: number;
  reason: string | null;
  set_by: string;
}

/** Take an amount back from a worker's credit for a won deal; replaces their earlier clawback. */
export function setClawback(
  dealPid: string,
  input: { owner_ref: string; amount_minor: number; reason?: string | null },
): Promise<Clawback[]> {
  return api(`/quotas/clawbacks/${dealPid}`, { method: "PUT", body: input });
}

/** Give the worker their credit back. */
export function deleteClawback(
  dealPid: string,
  ownerRef: string,
): Promise<{ pid: string }> {
  return api(
    `/quotas/clawbacks/${dealPid}?owner_ref=${encodeURIComponent(ownerRef)}`,
    { method: "DELETE" },
  );
}

/** A team of workers (CRM-R67). */
export interface Team {
  pid: string;
  name: string;
  members: string[];
  set_by: string;
}

/** The teams, by name. Admin only. */
export function listTeams(init?: FetchLike): Promise<Team[]> {
  return api("/quotas/teams", init);
}

/** Set the team of that name (any case), replacing its workers. */
export function setTeam(input: {
  name: string;
  members: string[];
}): Promise<Team> {
  return api("/quotas/teams", { method: "PUT", body: input });
}

/** Remove a team; its workers' quotas are untouched. */
export function deleteTeam(pid: string): Promise<{ pid: string }> {
  return api(`/quotas/teams/${pid}`, { method: "DELETE" });
}

/** A team's quotas and revenue in one currency. */
export interface TeamCurrency {
  currency: string;
  quota_minor: number;
  revenue_minor: number;
  won_deals: number;
  attainment: Ratio;
  remaining_minor: number;
  /** The amounts as exact decimal text (CRM-T398); absent from a service before it. */
  quota_minor_text?: string;
  revenue_minor_text?: string;
  remaining_minor_text?: string;
  workers: number;
}

/** One team's roll-up. */
export interface TeamStanding {
  team_pid: string;
  name: string;
  members: string[];
  without_quota: string[];
  currencies: TeamCurrency[];
  /** Won revenue in currencies the team has no quota in, never converted. */
  other_currencies: Record<string, number>;
  other_currencies_text?: Record<string, string>;
}

/** Each team's workers' standings added up per currency. */
export function teamAttainment(
  at?: string,
  init?: FetchLike,
): Promise<{
  as_of: string;
  at: string;
  /** The zone whose days decide the period (CRM-T383). */
  time_zone?: string;
  rows: TeamStanding[];
  note: string;
}> {
  return api(`/quotas/team-attainment${at ? `?at=${at}` : ""}`, init);
}

/** A territory of named accounts (CRM-R68). */
export interface Territory {
  pid: string;
  name: string;
  owner_ref: string | null;
  /** The organizations in it, `organization:<id>`. */
  accounts: string[];
  set_by: string;
}

/** The territories, by name. Admin only. */
export function listTerritories(init?: FetchLike): Promise<Territory[]> {
  return api("/quotas/territories", init);
}

/** Set the territory of that name (any case), replacing its accounts and worker. */
export function setTerritory(input: {
  name: string;
  owner_ref?: string | null;
  accounts: string[];
}): Promise<Territory> {
  return api("/quotas/territories", { method: "PUT", body: input });
}

/** Remove a territory; its accounts are free again. */
export function deleteTerritory(pid: string): Promise<{ pid: string }> {
  return api(`/quotas/territories/${pid}`, { method: "DELETE" });
}

/** Won revenue in one currency. */
export interface TerritoryRevenue {
  currency: string;
  revenue_minor: number;
  /** `revenue_minor` as exact decimal text (CRM-T398); absent from a service before it. */
  revenue_minor_text?: string;
  won_deals: number;
}

/** One territory's won revenue. */
export interface TerritoryStanding {
  territory_pid: string;
  name: string;
  owner_ref: string | null;
  accounts: number;
  currencies: TerritoryRevenue[];
}

/** The revenue won on each territory's accounts; the 90 days to today when no period is given. */
export function territoryAttainment(
  period?: { from?: string; to?: string },
  init?: FetchLike,
): Promise<{
  as_of: string;
  from: string;
  to: string;
  /** The zone whose days decide the period (CRM-T383). */
  time_zone?: string;
  rows: TerritoryStanding[];
  unassigned: TerritoryRevenue[];
  note: string;
}> {
  const query = new URLSearchParams();
  if (period?.from) query.set("from", period.from);
  if (period?.to) query.set("to", period.to);
  const text = query.toString();
  return api(`/quotas/territory-attainment${text ? `?${text}` : ""}`, init);
}

/** Remove a quota. */
export function deleteQuota(pid: string): Promise<{ pid: string }> {
  return api(`/quotas/${pid}`, { method: "DELETE" });
}

/** Each quota whose period contains `at` (today when absent), with the revenue reached. */
export function quotaAttainment(
  at?: string,
  init?: FetchLike,
): Promise<{
  as_of: string;
  at: string;
  /** The zone whose days decide the period (CRM-T383). */
  time_zone?: string;
  rows: QuotaAttainment[];
  note: string;
}> {
  return api(`/quotas/attainment${at ? `?at=${at}` : ""}`, init);
}

/** An account's lifetime value, with the optional margin and look-ahead (CRM-R13, CRM-R60). */
export interface Clv {
  account_pid: string;
  as_of: string;
  won_deals: number;
  clv_minor: Record<string, number> | null;
  margin_minor: Record<string, number> | null;
  projection: {
    retention_bps: number | null;
    retention_history_bps: Record<string, number | null> | null;
    discount_bps: number;
    years: number;
    annual_base_minor: Record<string, number>;
    projected_minor: Record<string, number>;
    total_minor: Record<string, number>;
    converted?: {
      annual_base_minor: number;
      projected_minor: number;
      total_minor: number;
    } | null;
  } | null;
  convert_to?: string | null;
  converted_minor?: number | null;
  /** `close_day` when each deal was converted at the rate of its own closing day (CRM-R70). */
  rate_basis?: string | null;
  /** With `rate_basis` `close_day`: the zone each closing day is counted in (CRM-T383). */
  rate_day_zone?: string | null;
  margin_converted_minor?: number | null;
  unconverted?: Array<{ currency: string; amount_minor: number }>;
}

/** Read an account's CLV; `margin_bps` and `retention_bps` with `years` add the two refinements. */
export function accountClv(
  pid: string,
  params: {
    marginBps?: number;
    retentionBps?: number;
    /** Take each currency's retention from its own won deals (CRM-R61), not `retentionBps`. */
    retentionFromHistory?: boolean;
    years?: number;
    discountBps?: number;
    /** Also add every currency in this one (CRM-R54, CRM-R62). */
    convertTo?: string;
    /** With `convertTo`: convert each won deal at the rate of the day it closed (CRM-R70). */
    rateBasis?: "close_day";
  } = {},
  init?: FetchLike,
): Promise<Clv> {
  const query = new URLSearchParams();
  if (params.marginBps !== undefined)
    query.set("margin_bps", String(params.marginBps));
  if (
    (params.retentionBps !== undefined || params.retentionFromHistory) &&
    params.years !== undefined
  ) {
    if (params.retentionFromHistory) query.set("retention_from", "history");
    else query.set("retention_bps", String(params.retentionBps));
    query.set("years", String(params.years));
    if (params.discountBps)
      query.set("discount_bps", String(params.discountBps));
  }
  if (params.convertTo) query.set("convert_to", params.convertTo);
  if (params.convertTo && params.rateBasis)
    query.set("rate_basis", params.rateBasis);
  const qs = query.toString();
  return api(`/accounts/${pid}/clv${qs ? `?${qs}` : ""}`, init);
}

/** One parameter definition from the consent profile registry (CRM-D21 / CRM-T166). */
export interface ConsentParameterInfo {
  key: string;
  shape: string;
  combine: string;
  meaning: string;
}

/** A registered consent jurisdiction code. */
export interface ConsentJurisdictionRecord {
  code: string;
  layer: string;
  parent: string | null;
}

/** One append-only consent profile row. */
export interface ConsentProfileRowRecord {
  id: number;
  code: string;
  key: string;
  value: unknown;
  effective_from: string;
  effective_to: string | null;
  source: string;
  status: string;
  checked_on: string | null;
  recorded_at: string;
  recorded_by: string | null;
}

/** One append-only consent profile acknowledgement. */
export interface ConsentAcknowledgementRecord {
  id: number;
  code: string;
  through_id: number;
  acknowledged_at: string;
  acknowledged_by: string | null;
}

/** The administrator view of all consent jurisdiction profiles. */
export interface ConsentProfilesResponse {
  registry: ConsentParameterInfo[];
  jurisdictions: ConsentJurisdictionRecord[];
  rows: ConsentProfileRowRecord[];
  acknowledgements: ConsentAcknowledgementRecord[];
}

/** Read all consent jurisdiction codes, append-only rows, acknowledgements, and the registry. */
export function consentProfiles(
  init?: FetchLike,
): Promise<ConsentProfilesResponse> {
  return api("/consent-profiles", init);
}

/** Register or update a consent jurisdiction code. */
export function upsertConsentJurisdiction(payload: {
  code: string;
  layer: string;
  parent?: string | null;
}): Promise<ConsentJurisdictionRecord> {
  return api("/consent-profiles/jurisdictions", {
    method: "PUT",
    body: payload,
  });
}

/** Append a dated consent profile row. */
export function addConsentProfileRow(payload: {
  code: string;
  key: string;
  value: unknown;
  effective_from: string;
  effective_to?: string | null;
  source: string;
  status: string;
  checked_on?: string | null;
}): Promise<ConsentProfileRowRecord> {
  return api("/consent-profiles/rows", {
    method: "POST",
    body: payload,
  });
}

/** Record an append-only acknowledgement for a jurisdiction code through a row id. */
export function acknowledgeConsentProfile(payload: {
  code: string;
  through_id: number;
  note?: string | null;
}): Promise<ConsentAcknowledgementRecord> {
  return api("/consent-profiles/acknowledgements", {
    method: "POST",
    body: payload,
  });
}

/** One administrator-managed consent purpose definition (CRM-D21 / CRM-T166). */
export interface ConsentPurposeDefinition {
  key: string;
  position: number;
  names: Record<string, string>;
  descriptions: Record<string, string>;
  active: boolean;
  soft_opt_in_eligible: boolean;
}

/** List every consent purpose in position order. */
export function consentPurposes(
  init?: FetchLike,
): Promise<ConsentPurposeDefinition[]> {
  return api("/consent-purposes", init);
}

/** Create or update a consent purpose definition. */
export function upsertConsentPurpose(payload: {
  key: string;
  names: Record<string, string>;
  descriptions?: Record<string, string>;
  active?: boolean;
  soft_opt_in_eligible?: boolean;
}): Promise<ConsentPurposeDefinition> {
  return api("/consent-purposes", {
    method: "PUT",
    body: payload,
  });
}

/** One contact's recent touch breakdown in `GET /api/insights/contact-load` (CRM-T324). */
export interface ContactLoadRow {
  pid: string;
  display_name: string;
  activities: number;
  emails_sent: number;
  tickets_opened: number;
  total_touches: number;
  over_threshold: boolean;
}

/** `GET /api/insights/contact-load?days=&threshold=` response (CRM-T324). */
export interface ContactLoadView {
  derivation: string;
  window_days: number;
  threshold: number;
  over_threshold_count: number;
  contacts: ContactLoadRow[];
  as_of?: string | null;
}

/** Contact load across teams over a window (CRM-T324, idea 8). */
export function contactLoad(
  params: { days?: number; threshold?: number } = {},
  init?: FetchLike,
): Promise<ContactLoadView> {
  const q = new URLSearchParams();
  if (params.days !== undefined) q.set("days", String(params.days));
  if (params.threshold !== undefined)
    q.set("threshold", String(params.threshold));
  const qs = q.toString();
  return api(`/insights/contact-load${qs ? `?${qs}` : ""}`, init);
}

/** A structured partner/public engagement exercise (CRM-T324, idea 7). */
export interface EngagementExercise {
  pid: string;
  title: string;
  purpose: string;
  status: string;
  opens_on: string | null;
  closes_on: string | null;
  summary: string | null;
  created_at: string;
}

/** One visible participant in an engagement exercise. */
export interface ExerciseParticipant {
  contact_pid: string;
  display_name: string;
  outcome: string;
  invited_on: string | null;
  responded_on: string | null;
}

/** Detail view of an engagement exercise with visible participants. */
export interface EngagementExerciseDetail {
  exercise: EngagementExercise;
  participants: ExerciseParticipant[];
}

/** List engagement exercises. */
export function engagementExercises(
  init?: FetchLike,
): Promise<EngagementExercise[]> {
  return api("/engagement-exercises", init);
}

/** Create an engagement exercise linked to an active consent purpose. */
export function createEngagementExercise(payload: {
  title: string;
  purpose: string;
  status?: string;
  opens_on?: string | null;
  closes_on?: string | null;
  summary?: string | null;
}): Promise<EngagementExercise> {
  return api("/engagement-exercises", { method: "POST", body: payload });
}

/** Read an engagement exercise and its visible participants. */
export function engagementExercise(
  pid: string,
  init?: FetchLike,
): Promise<EngagementExerciseDetail> {
  return api(`/engagement-exercises/${pid}`, init);
}

/** Add or update a participant on an engagement exercise. */
export function upsertExerciseParticipant(
  pid: string,
  payload: {
    contact_pid: string;
    outcome?: string;
    invited_on?: string | null;
    responded_on?: string | null;
  },
): Promise<ExerciseParticipant> {
  return api(`/engagement-exercises/${pid}/participants`, {
    method: "PUT",
    body: payload,
  });
}

/** One member of an account team (CRM-T324, idea 11). */
export interface AccountTeamMember {
  person_ref: string;
  role: string;
  added_at: string;
  added_by: string | null;
}

/** List an account's team members. */
export function accountTeam(
  pid: string,
  init?: FetchLike,
): Promise<AccountTeamMember[]> {
  return api(`/accounts/${pid}/team`, init);
}

/** Add or update an account team member. */
export function upsertAccountTeamMember(
  pid: string,
  payload: { person_ref: string; role: string },
): Promise<AccountTeamMember> {
  return api(`/accounts/${pid}/team`, { method: "PUT", body: payload });
}

/** Remove a member from an account team. */
export function removeAccountTeamMember(
  pid: string,
  personRef: string,
): Promise<{ removed: boolean }> {
  return api(
    `/accounts/${pid}/team?person_ref=${encodeURIComponent(personRef)}`,
    { method: "DELETE" },
  );
}

/** A deployment-set ticket theme (CRM-T319). */
export interface TicketTheme {
  key: string;
  label: string;
  active: boolean;
}

/** Recurrence counts for ticket themes (CRM-T319). */
export interface TicketThemeRecurrence {
  derivation: string;
  window: { from: string; to: string };
  time_zone: string;
  /** `null` while any group is left out. */
  total: number | null;
  min_cell_size: number;
  suppressed: number;
  no_theme: number | null;
  themes: Array<{
    key: string;
    label: string;
    count: number;
    open: number;
    closed_with_action: number;
  }>;
  as_of?: string | null;
}

/** List deployment-defined ticket themes. */
export function ticketThemes(init?: FetchLike): Promise<TicketTheme[]> {
  return api("/ticket-themes", init);
}

/** Create, rename, or retire a deployment ticket theme. */
export function upsertTicketTheme(payload: {
  key: string;
  label: string;
  active?: boolean;
}): Promise<TicketTheme> {
  return api("/ticket-themes", { method: "PUT", body: payload });
}

/** Assign or clear a ticket's deployment theme (CRM-T319). */
export function setTicketTheme(
  pid: string,
  payload: {
    theme_key: string | null;
    action?: string | null;
    closed_on?: string | null;
  },
): Promise<{ theme: TicketThemeAssignment | null }> {
  return api(`/tickets/${pid}/theme`, { method: "PUT", body: payload });
}

/** Ticket theme recurrence insight (CRM-T319). */
export function ticketThemeRecurrence(
  params: { from?: string; to?: string } = {},
  init?: FetchLike,
): Promise<TicketThemeRecurrence> {
  const q = new URLSearchParams();
  if (params.from) q.set("from", params.from);
  if (params.to) q.set("to", params.to);
  const qs = q.toString();
  return api(`/insights/ticket-themes${qs ? `?${qs}` : ""}`, init);
}

/** Leadership pack operational outcomes (CRM-T320, idea 6). No combined health figure. */
export interface LeadershipOutcomes {
  derivation: string;
  window: { from: string; to: string };
  time_zone: string;
  stuck_days: number;
  limit: number;
  breached_count: number;
  breached: Array<{
    pid: string;
    title: string;
    priority: string;
    status: string;
    assignee_ref: string | null;
    breached: string;
    overdue_hours: number;
  }>;
  reopened_count: number;
  reopened: Array<{
    pid: string;
    title: string;
    priority: string;
    status: string;
    reopen_count: number;
    last_reopened_at: string;
  }>;
  stuck_count: number;
  stuck: Array<{
    pid: string;
    title: string;
    priority: string;
    status: string;
    assignee_ref: string | null;
    last_touched_at: string;
    idle_days: number;
  }>;
  oldest_open_count: number;
  oldest_open: Array<{
    pid: string;
    title: string;
    priority: string;
    status: string;
    opened_at: string;
    age_days: number;
  }>;
  themes_returned: {
    min_cell_size: number;
    suppressed: number;
    no_theme: number | null;
    themes: Array<{
      key: string;
      label: string;
      count: number;
      open: number;
      closed_with_action: number;
    }>;
  };
  as_of?: string | null;
}

/** Leadership pack operational outcomes (CRM-T320). */
export function leadershipOutcomes(
  params: {
    from?: string;
    to?: string;
    stuck_days?: number;
    limit?: number;
  } = {},
  init?: FetchLike,
): Promise<LeadershipOutcomes> {
  const q = new URLSearchParams();
  if (params.from) q.set("from", params.from);
  if (params.to) q.set("to", params.to);
  if (params.stuck_days !== undefined)
    q.set("stuck_days", String(params.stuck_days));
  if (params.limit !== undefined) q.set("limit", String(params.limit));
  const qs = q.toString();
  return api(`/insights/leadership-outcomes${qs ? `?${qs}` : ""}`, init);
}

/** A working group / partner network (CRM-T20, CRM-T324 idea 10). */
export interface WorkingGroup {
  id: number;
  pid: string;
  name: string;
  purpose: string | null;
  created_at: string;
  updated_at: string;
  deleted_at: string | null;
}

/** One member of a working group's roster with optional role and dates (CRM-T324 idea 10). */
export interface GroupRosterMember {
  pid: string;
  display_name: string;
  account_pid: string | null;
  stakeholder_role: string | null;
  role: string | null;
  joined_on: string | null;
  left_on: string | null;
}

/** `GET /api/groups/{pid}` detail. */
export interface GroupDetail {
  group: WorkingGroup;
  roster: GroupRosterMember[];
}

/** List working groups / partner networks. */
export function workingGroups(init?: FetchLike): Promise<WorkingGroup[]> {
  return api("/groups", init);
}

/** Create a working group / partner network. */
export function createWorkingGroup(payload: {
  name: string;
  purpose?: string | null;
}): Promise<WorkingGroup> {
  return api("/groups", { method: "POST", body: payload });
}

/** Read a working group and its roster (with roles and dates). */
export function workingGroup(
  pid: string,
  init?: FetchLike,
): Promise<GroupDetail> {
  return api(`/groups/${pid}`, init);
}

/** Add or update a contact's role and dates in a working group (CRM-T324 idea 10). */
export function upsertGroupMember(
  pid: string,
  payload: {
    contact_pid: string;
    role?: string | null;
    joined_on?: string | null;
    left_on?: string | null;
  },
): Promise<{ group_pid: string; contact_pid: string }> {
  return api(`/groups/${pid}/members`, { method: "PUT", body: payload });
}

/** One per-record second approval on a customer-approved support grant (CRM-T280, CRM-R103). */
export interface SupportGrantRecordApproval {
  grant_pid: string;
  entity: string;
  entity_pid: string;
  reason: string;
  approved_at: string;
  approved_by: string;
}

/** One customer-approved supplier support grant (CRM-T280, CRM-R103). */
export interface SupportGrantRecord {
  pid: string;
  requester: string;
  ticket_ref: string;
  reason: string;
  minutes: number;
  vetting_claim: string | null;
  requested_at: string;
  approved_at: string | null;
  approved_by: string | null;
  expires_at: string | null;
  revoked_at: string | null;
  revoked_by: string | null;
  revoke_reason: string | null;
  status: string;
  record_approvals: SupportGrantRecordApproval[];
}

/** `GET /api/support-grants` response. */
export interface SupportGrantsList {
  pending: number;
  active: number;
  grants: SupportGrantRecord[];
}

/** `GET /api/support-grants/{pid}/export` response. */
export interface SupportGrantExport {
  grant: SupportGrantRecord;
  audit_entries: Array<{
    id: number;
    entity: string;
    entity_pid: string;
    action: string;
    actor: string | null;
    created_at: string;
  }>;
}

/** List supplier support grants (admin/service tier; CRM-T280). */
export function listSupportGrants(
  init?: FetchLike,
): Promise<SupportGrantsList> {
  return api("/support-grants", init);
}

/** Request a supervised, time-limited supplier support grant (CRM-T280). */
export function requestSupportGrant(payload: {
  ticket_ref: string;
  reason: string;
  minutes?: number;
  vetting_claim?: string | null;
}): Promise<SupportGrantRecord> {
  return api("/support-grants", { method: "POST", body: payload });
}

/** Approve a pending supplier support grant (customer admin; CRM-T280). */
export function approveSupportGrant(pid: string): Promise<SupportGrantRecord> {
  return api(`/support-grants/${pid}/approve`, { method: "POST" });
}

/** Revoke a pending or active supplier support grant early (CRM-T280). */
export function revokeSupportGrant(
  pid: string,
  reason?: string | null,
): Promise<SupportGrantRecord> {
  return api(`/support-grants/${pid}/revoke`, {
    method: "POST",
    body: { reason: reason ?? null },
  });
}

/** Export a support grant and the audit trail of actions performed under it (CRM-T280). */
export function exportSupportGrant(
  pid: string,
  init?: FetchLike,
): Promise<SupportGrantExport> {
  return api(`/support-grants/${pid}/export`, init);
}
