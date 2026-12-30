// Compile-time check of the hand-written types in `crm.ts` against the types generated from the
// service's OpenAPI document (`schema.d.ts`, see `pnpm api:types`). Never imported at run time.
//
// The direction that matters: what the service says it sends must be usable as what the UI says
// it reads. A field the UI expects but the service does not send, or sends with a wider type,
// is an error here. Extra fields the service sends are fine.

import type * as ui from "#lib/api/crm.js";
import type { components } from "#lib/api/schema.js";

type Sent = components["schemas"];

/** Compiles only when `Server` can stand in for `Client`. */
type Serves<Client, Server extends Client> = [Client, Server];

export type Checks = [
  Serves<ui.Contact, Sent["Contact"]>,
  Serves<ui.Account, Sent["Account"]>,
  Serves<ui.Activity, Sent["Activity"]>,
  Serves<ui.Lead, Sent["Lead"]>,
  Serves<ui.RuleScore, Sent["RuleScore"]>,
  Serves<ui.ScoreBreakdown, Sent["ScoreBreakdown"]>,
  Serves<ui.Deal, Sent["Deal"]>,
  Serves<ui.Deal, Sent["ExactDeal"]>,
  Serves<ui.ListedDeal, Sent["ListedDeal"]>,
  Serves<ui.ContactDetailTruncated, Sent["ContactDetailTruncated"]>,
  Serves<ui.Campaign, Sent["Campaign"]>,
  Serves<ui.Attribution, Sent["Attribution"]>,
  Serves<ui.FxRate, Sent["FxRate"]>,
  Serves<ui.Ticket, Sent["Ticket"]>,
  Serves<ui.Article, Sent["Article"]>,
  // The service stores `system` as free text it validates on write; the UI narrows it to the
  // systems it offers.
  Serves<Omit<ui.ExternalLink, "system">, Sent["ExternalLink"]>,
  Serves<ui.Followup, Sent["Followup"]>,
  Serves<ui.Stage, Sent["StageRecord"]>,
  Serves<ui.Ratio, Sent["Ratio"]>,
  // `verdict` and `outcome` are closed sets the UI narrows; the document types them as strings.
  // (`fields` is checked on its own line.)
  Serves<
    Omit<ui.Duplicate, "verdict" | "fields">,
    Omit<Sent["ContactDuplicate"], "verdict" | "fields">
  >,
  Serves<
    Omit<ui.DuplicateField, "outcome">,
    Omit<Sent["ContactDuplicateField"], "outcome">
  >,
  Serves<ui.MergeEntry, Sent["ContactMergeEntry"]>,
  Serves<ui.MergeResult, Sent["ContactMerge"]>,
  Serves<ui.UnmergeResult, Sent["ContactUnmerge"]>,
  Serves<ui.StaleDeal, Sent["StaleDeal"]>,
  Serves<ui.BreakGlassGrant, Sent["GrantRecord"]>,
  Serves<ui.EmailTemplate, Sent["EmailTemplate"]>,
  Serves<ui.MergeToken, Sent["MergeToken"]>,
  Serves<ui.LeadImportMapping, Sent["LeadImportMapping"]>,
  // Closed sets the UI narrows; the OpenAPI document types them as strings.
  Serves<
    Omit<ui.LeadImportRow, "status" | "likely_duplicates">,
    Omit<Sent["LeadImportRow"], "status" | "likely_duplicates">
  >,
  Serves<
    Omit<ui.LeadImportPreview, "report">,
    Omit<Sent["LeadImportPreview"], "report">
  >,
  Serves<ui.LeadImport, Sent["LeadImport"]>,
  Serves<ui.SearchHit, Sent["SearchHit"]>,
  Serves<ui.Notification, Sent["Notification"]>,
  Serves<ui.Segment, Sent["Segment"]>,
  Serves<ui.SuggestedArticle, Sent["SuggestedArticle"]>,
  Serves<ui.TicketMovement, Sent["TicketMovement"]>,
  Serves<ui.ArticleVersion, Sent["ArticleVersion"]>,
  Serves<ui.StuckTicket, Sent["StuckTicket"]>,
  Serves<ui.WorkflowConditions, Sent["WorkflowConditions"]>,
  Serves<Omit<ui.Workflow, "actions">, Omit<Sent["Workflow"], "actions">>,
  Serves<ui.WorkflowStep, Sent["WorkflowStep"]>,
  Serves<ui.WorkflowRun, Sent["WorkflowRun"]>,
  Serves<ui.WorkflowDryRun, Sent["WorkflowDryRun"]>,
  Serves<ui.BusinessCalendar, Sent["BusinessCalendar"]>,
  Serves<
    Omit<ui.SlaPolicy, "wait_limit_action">,
    Omit<Sent["SlaPolicy"], "wait_limit_action">
  >,
  Serves<
    Omit<ui.CustomField, "entity" | "kind" | "sensitivity">,
    Omit<Sent["CustomField"], "entity" | "kind" | "sensitivity">
  >,
  Serves<
    Omit<ui.CustomFieldValue, "kind" | "sensitivity" | "value">,
    Omit<Sent["CustomFieldValue"], "kind" | "sensitivity" | "value">
  >,
  Serves<ui.Attachment, Sent["Attachment"]>,
  Serves<ui.ContactImportMapping, Sent["ContactImportMapping"]>,
  Serves<ui.AccountImportMapping, Sent["AccountImportMapping"]>,
  Serves<Omit<ui.RecordImport, "kind">, Omit<Sent["RecordImport"], "kind">>,
  Serves<ui.Tag, Sent["Tag"]>,
  Serves<
    Omit<ui.ReportSpec, "kind" | "measure" | "rate_basis">,
    Omit<Sent["ReportSpec"], "kind" | "measure" | "rate_basis">
  >,
  Serves<ui.ReportRateUsed, Sent["ReportRateUsed"]>,
  Serves<ui.ReportUnconverted, Sent["ReportUnconverted"]>,
  Serves<ui.ReportRow, Sent["ReportRow"]>,
  Serves<Omit<ui.ReportResult, "spec">, Omit<Sent["ReportResult"], "spec">>,
  Serves<ui.OrganizationSettings, Sent["OrganizationSettings"]>,
  Serves<Omit<ui.Report, "spec">, Omit<Sent["Report"], "spec">>,
  Serves<ui.AttributionAmount, Sent["AttributionAmount"]>,
  Serves<ui.AttributionCampaign, Sent["AttributionCampaign"]>,
  Serves<ui.KbListing, Sent["KbListing"]>,
  Serves<ui.KbArticle, Sent["KbArticle"]>,
  Serves<ui.KbArticleStats, Sent["KbArticleStats"]>,
  Serves<ui.KbDeflection, Sent["KbDeflection"]>,
  Serves<ui.CommissionTier, Sent["CommissionTier"]>,
  Serves<ui.CommissionPlan, Sent["CommissionPlan"]>,
  Serves<ui.Quota, Sent["Quota"]>,
  Serves<ui.CommissionBand, Sent["CommissionBand"]>,
  Serves<ui.QuotaAttainment, Sent["QuotaAttainment"]>,
  Serves<ui.DealShare, Sent["DealShare"]>,
  Serves<Omit<ui.DealDelivery, "mode">, Omit<Sent["DealDelivery"], "mode">>,
  Serves<Omit<ui.TeamImport, "mode">, Omit<Sent["TeamImport"], "mode">>,
  Serves<
    Omit<ui.EmploymentCheck, "mode">,
    Omit<Sent["EmploymentCheck"], "mode">
  >,
  Serves<ui.Clawback, Sent["Clawback"]>,
  Serves<ui.Team, Sent["Team"]>,
  Serves<ui.TeamCurrency, Sent["TeamCurrency"]>,
  Serves<ui.TeamStanding, Sent["TeamStanding"]>,
  Serves<ui.Territory, Sent["Territory"]>,
  Serves<ui.TerritoryRevenue, Sent["TerritoryRevenue"]>,
  Serves<ui.TerritoryStanding, Sent["TerritoryStanding"]>,
  Serves<ui.Clv, Sent["Clv"]>,
  Serves<Omit<ui.SavedView, "sort">, Omit<Sent["View"], "sort">>,
  Serves<ui.TemplatePreview, Sent["EmailTemplatePreview"]>,
  Serves<ui.Finding, Sent["HygieneFinding"]>,
  Serves<ui.InsightWindow, Sent["ExecutiveWindow"]>,
  Serves<ui.AttainmentMeasure, Sent["SlaAttainmentMeasure"]>,
  Serves<
    Omit<ui.AttainmentDeadline, "measure" | "outcome">,
    Omit<Sent["SlaAttainmentDeadline"], "measure" | "outcome">
  >,
  Serves<ui.ConsentParameterInfo, Sent["ConsentRegistryParameter"]>,
  Serves<ui.ConsentJurisdictionRecord, Sent["ConsentJurisdiction"]>,
  Serves<ui.ConsentProfileRowRecord, Sent["ConsentProfileRow"]>,
  Serves<
    ui.ConsentAcknowledgementRecord,
    Sent["ConsentProfileAcknowledgement"]
  >,
  Serves<ui.ConsentProfilesResponse, Sent["ConsentProfilesView"]>,
  Serves<ui.ConsentPurposeDefinition, Sent["ConsentPurposeDefinition"]>,
  Serves<ui.ContactLoadView, Sent["ContactLoadView"]>,
  Serves<ui.EngagementExercise, Sent["EngagementExercise"]>,
  Serves<ui.EngagementExerciseDetail, Sent["EngagementExerciseDetail"]>,
  Serves<ui.AccountTeamMember, Sent["AccountTeamMember"]>,
  Serves<ui.TicketTheme, Sent["TicketTheme"]>,
  Serves<ui.TicketThemeRecurrence, Sent["TicketThemeRecurrence"]>,
  Serves<ui.LeadershipOutcomes, Sent["LeadershipOutcomes"]>,
  Serves<ui.WorkingGroup, Sent["WorkingGroup"]>,
  Serves<ui.GroupRosterMember, Sent["GroupRosterMember"]>,
  Serves<ui.GroupDetail, Sent["Group"]>,
  Serves<ui.SupportGrantRecord, Sent["SupportGrantRecord"]>,
  Serves<ui.SupportGrantsList, Sent["SupportGrantsList"]>,
  Serves<ui.SupportGrantExport, Sent["SupportGrantExport"]>,
];
