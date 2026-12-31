//! Request and response schemas for the `OpenAPI` document (CRM-T49, CRM-T83).
//!
//! Every schema but one is generated from the Rust type that is sent or
//! received: the `*Payload` structs for requests, the row types (`models::_entities`)
//! for records, and the typed response structs in the controllers for everything
//! else (see [`generated`]). A field is required when the type has no default
//! and is not an `Option`; a member that masking can blank (an amount, a total,
//! a campaign cost) is an `Option` and is `null` when masked, never absent and
//! never zero. The exception is `Error`, the problem document, which the
//! `problem_mw` layer builds from whatever error was produced.
//!
//! The DB-gated tests in `tests/requests/openapi_schemas.rs` validate real
//! requests and responses against these schemas, so drift fails a test.

use serde_json::{Value, json};

fn string() -> Value {
    json!({ "type": "string" })
}
fn integer() -> Value {
    json!({ "type": "integer" })
}
fn object(required: &[&str], properties: &Value) -> Value {
    json!({ "type": "object", "required": required, "properties": properties })
}
fn resource(required: &[&str], properties: &Value) -> Value {
    let mut schema = object(required, properties);
    crate::json::put(&mut schema, &["additionalProperties"], json!(true));
    schema
}
fn reference(name: &str) -> Value {
    json!({ "$ref": format!("#/components/schemas/{name}") })
}

/// Request schemas generated from the payload structs, so a request body and
/// its documentation cannot drift apart. The rest are still written by hand
/// below; the move is one controller at a time (CRM-T83).
#[expect(clippy::too_many_lines, reason = "one list of the documented types")]
fn generated() -> serde_json::Map<String, Value> {
    use crate::controllers::{
        attachments, attribution, audits, board, break_glass, bridges, calendars, consent_profiles,
        custom_fields, dashboards, engagement, external_links, fx_rates, insights, kb,
        lead_imports, marketing, merge, notifications, operations, organization, privacy, quotas,
        record_imports, relationships, reports, sales, search, support, support_grants, tags,
        teams, templates, territories, unmerge, views, webhooks, workflows,
    };
    // A request is read as the service deserializes it (an optional member may be left out); a
    // response is written as it serializes (an optional member is always there, as `null`).
    let mut requests = schemars::generate::SchemaSettings::openapi3()
        .for_deserialize()
        .into_generator();
    let mut generator = schemars::generate::SchemaSettings::openapi3()
        .for_serialize()
        .into_generator();
    macro_rules! document {
        ($generator:ident: $($ty:ty),* $(,)?) => {$( $generator.subschema_for::<$ty>(); )*};
    }
    document!(
        requests:
        organization::SettingsPayload,
        consent_profiles::ConsentJurisdictionPayload,
        consent_profiles::ConsentProfileRowPayload,
        consent_profiles::ConsentProfileAcknowledgementPayload,
        consent_profiles::ConsentPurposePayload,
        relationships::ContactPayload,
        bridges::WpmEventPayload,
        relationships::ContactChange,
        relationships::AccountPayload,
        relationships::AccountChange,
        relationships::RepointPayload,
        relationships::ActivityPayload,
        crate::controllers::StatusPayload,
        sales::LeadPayload,
        sales::LeadStatusPayload,
        sales::PipelinePayload,
        sales::DealPayload,
        sales::DealStagePayload,
        sales::ReopenPayload,
        board::DealEditPayload,
        board::LeadEditPayload,
        board::TicketEditPayload,
        board::PositionPayload,
        board::ActivityEditPayload,
        support::PolicyPayload,
        support::PolicyChange,
        support::PolicyCalendarPayload,
        calendars::CalendarPayload,
        tags::TagPayload,
        reports::ReportPayload,
        crate::rules::reports::Spec,
        tags::RecordTagsPayload,
        support::TicketPayload,
        support::PriorityPayload,
        support::AssignPayload,
        support::ArticlePayload,
        support::ArticleStatusPayload,
        engagement::ContactStakeholderPayload,
        engagement::AccountStakeholderPayload,
        engagement::PartnershipPayload,
        engagement::MembershipPayload,
        engagement::GroupPayload,
        engagement::MemberPayload,
        merge::MergePayload,
        unmerge::UnmergePayload,
        external_links::LinkPayload,
        break_glass::GrantPayload,
        webhooks::SubscriptionPayload,
        marketing::consent::ConsentRequestPayload,
        break_glass::ReviewPayload,
        support_grants::RequestGrantPayload,
        support_grants::RevokeGrantPayload,
        support_grants::RecordApprovalPayload,
        operations::ExitExportRequestPayload,
        operations::ExitExportPayload,
        marketing::consent::ConsentPayload,
        marketing::segment::SegmentPayload,
        marketing::nurture::SequencePayload,
        marketing::nurture::StepPayload,
        marketing::nurture::EnrollPayload,
        marketing::campaign::CampaignPayload,
        marketing::campaign::UnknownOutcomePayload,
        lead_imports::PreviewPayload,
        record_imports::ContactPreviewPayload,
        record_imports::AccountPreviewPayload,
        record_imports::ContactCommitPayload,
        record_imports::AccountCommitPayload,
        lead_imports::CommitPayload,
    );
    document!(
        generator:
        relationships::ContactDetail,
        relationships::AccountDetail,
        board::ExactDeal,
        relationships::ContactDuplicates,
        relationships::DuplicateDeferral,
        relationships::DeferDuplicatePayload,
        relationships::DuplicateDeferralCleared,
        merge::ContactMerge,
        sales::LeadDetail,
        privacy::Erased,
        privacy::RetentionReport,
        privacy::RetentionSweep,
        break_glass::Grant,
        marketing::consent::ConsentPurposes,
        marketing::consent::ConsentRequested,
        marketing::consent::PreferencesLink,
        crate::consents::PurposeOutcome,
        webhooks::SubscriptionCreated,
        webhooks::SecretRotated,
        crate::webhooks::Report,
        webhooks::SubscriptionView,
        webhooks::DeliveryView,
        break_glass::Grants,
        break_glass::Reviewed,
        support_grants::SupportGrantRecord,
        support_grants::SupportGrantRecordApproval,
        support_grants::SupportGrantsList,
        support_grants::SupportGrantExport,
        operations::ExitExportRequest,
        operations::ExitExportResponse,
        audits::ChainVerdict,
        marketing::segment::Preview,
        marketing::nurture::NurtureSweep,
        marketing::campaign::Deliveries,
        marketing::campaign::CampaignFunnel,
        marketing::campaign_preview::CampaignPreview,
        dashboards::ActivityDashboard,
        insights::sales::StaleDeals,
        crate::controllers::PidRef,
        marketing::nurture::SequenceView,
        privacy::SubjectAccessExport,
        crate::streaming::EventView,
        crate::models::_entities::consent_events::Model,
        crate::models::_entities::nurture_enrollments::Model,
        crate::models::_entities::nurture_sequences::Model,
        crate::models::_entities::nurture_steps::Model,
        insights::relationships::StakeholderRegister,
        insights::relationships::PartnershipsRegister,
        insights::relationships::MembershipsView,
        insights::support::SlaRegister,
        insights::support::StuckTickets,
        insights::support::SlaAttainment,
        insights::support::TicketThemeRecurrence,
        insights::support::LeadershipOutcomes,
        support::TicketTheme,
        support::TicketThemePayload,
        support::TicketThemeAssignment,
        support::TicketThemeAssignPayload,
        support::TicketThemeResponse,
        insights::compliance::DpoView,
        insights::compliance::ConsentByAccount,
        insights::outreach::Cadence,
        engagement::AccountTeamMember,
        engagement::AccountTeamMemberPayload,
        engagement::AccountTeamRemoved,
        engagement::EngagementExercise,
        engagement::EngagementExercisePayload,
        engagement::EngagementExerciseDetail,
        engagement::ExerciseParticipant,
        engagement::ExerciseParticipantPayload,
        insights::outreach::ContactLoadView,
        insights::outreach::EngagementView,
        insights::outreach::StageFunnel,
        insights::outreach::MembersView,
        insights::sales::Followups,
        insights::sales::HygieneFindings,
        insights::sales::ExecutivePack,
        insights::sales::ForecastTrends,
        dashboards::SalesDashboard,
        dashboards::SlaDashboard,
        dashboards::Clv,
        dashboards::ClvProjection,
        dashboards::ClvProjectionConverted,
        crate::models::_entities::audit_logs::Model,
        crate::rules::analytics::Ratio,
        support::TicketDetail,
        support::ArticleVersion,
        support::SlaSweep,
        notifications::Notification,
        search::SearchHit,
        templates::TemplateView,
        templates::TemplatePayload,
        templates::PreviewPayload,
        workflows::WorkflowPayload,
        custom_fields::DefPayload,
        custom_fields::DefChange,
        custom_fields::ValuesPayload,
        templates::Preview,
        templates::TokenInfo,
        workflows::WorkflowView,
        custom_fields::DefView,
        attachments::AttachmentView,
        calendars::CalendarView,
        tags::TagView,
        reports::ReportView,
        reports::ReportResult,
        attribution::Attribution,
        attribution::CampaignCredit,
        attribution::AttributionAmount,
        kb::Listing,
        kb::PublicArticle,
        kb::ArticleStats,
        kb::Deflection,
        kb::FeedbackPayload,
        quotas::PlanPayload,
        quotas::PlanView,
        quotas::QuotaPayload,
        quotas::QuotaView,
        quotas::Attainment,
        teams::TeamPayload,
        teams::TeamView,
        teams::TeamCurrency,
        teams::TeamStanding,
        teams::TeamReport,
        territories::TerritoryPayload,
        territories::TerritoryView,
        territories::TerritoryRevenue,
        territories::TerritoryStanding,
        territories::TerritoryReport,
        support::SuggestedArticle,
        quotas::Share,
        quotas::SplitPayload,
        quotas::ClawbackPayload,
        quotas::ClawbackView,
        bridges::IdeaView,
        bridges::DeliveryView,
        bridges::Skipped,
        bridges::ImportView,
        bridges::WpmEventView,
        bridges::EmploymentCheckView,
        crate::models::employments::Employment,
        crate::models::employments::LastEvent,
        quotas::SplitView,
        quotas::AttainmentReport,
        crate::rules::quota::Tier,
        crate::rules::quota::Band,
        fx_rates::RatePayload,
        organization::SettingsView,
        consent_profiles::ConsentProfilesView,
        consent_profiles::ConsentJurisdiction,
        consent_profiles::ConsentProfileRow,
        consent_profiles::ConsentProfileAcknowledgement,
        crate::consent_profiles::Purpose,
        fx_rates::RateView,
        fx_rates::RateUsed,
        fx_rates::Unconverted,
        custom_fields::ValueView,
        workflows::RunView,
        workflows::Sweep,
        crate::workflows::DryRun,
        views::View,
        views::ViewPayload,
        views::SortSpec,
        lead_imports::Preview,
        record_imports::ContactPreview,
        record_imports::AccountPreview,
        record_imports::ImportRecord,
        record_imports::Undone,
        lead_imports::ImportRecord,
        lead_imports::Undone,
        notifications::UnreadCount,
        notifications::MarkedRead,
        crate::notifications::Outcome,
        engagement::Group,
        crate::models::_entities::working_groups::Model,
        sales::PipelineWithStages,
        sales::Forecast,
        crate::models::_entities::pipelines::Model,
        crate::models::_entities::pipeline_stages::Model,
        crate::models::_entities::forecast_snapshots::Model,
        unmerge::ContactUnmerge,
        unmerge::ContactMerges,
        external_links::ExternalLinks,
        crate::models::_entities::external_links::Model,
        crate::models::_entities::contacts::Model,
        crate::models::_entities::accounts::Model,
        crate::models::_entities::activities::Model,
        crate::models::_entities::leads::Model,
        crate::models::_entities::deals::Model,
        sales::ListedDeal,
        crate::models::_entities::tickets::Model,
        crate::models::_entities::articles::Model,
        crate::models::_entities::campaigns::Model,
        crate::models::_entities::segments::Model,
        crate::models::_entities::sla_policies::Model,
        crate::models::_entities::email_deliveries::Model,
    );
    let mut definitions = requests.take_definitions(true);
    definitions.extend(generator.take_definitions(true));
    definitions
}

/// `components.schemas`.
#[must_use]
pub fn schemas() -> Value {
    let mut all = base_schemas();
    if let Some(all) = all.as_object_mut() {
        all.extend(generated());
    }
    all
}

/// The one schema that is not generated: the problem document is built by the
/// `problem_mw` layer from whatever error a handler, guard or extractor produced.
fn base_schemas() -> Value {
    json!({
        "Error": resource(&["type", "title", "status", "detail", "instance", "code", "error", "description"], &json!({
            "type": { "type": "string", "description": "`about:blank`, or a `urn:crm:problem:` URN for the machine code" },
            "title": string(), "status": integer(), "detail": string(),
            "instance": { "type": "string", "description": "The request path" },
            "code": { "type": "string", "description": "Stable machine code, the member axa itself sends" },
            "error": { "type": "string", "description": "Same code as `code` (kept from the earlier body)" },
            "description": { "type": "string", "description": "Same text as `detail` (kept from the earlier body)" },
            "errors": { "type": "array", "description": "On a `422` validation error: each problem, with the member it is about",
                "items": { "type": "object", "required": ["detail"], "properties": {
                    "pointer": { "type": "string", "description": "JSON Pointer (RFC 6901) to the request member, such as `/display_name`; a list entry is `/stages/0/name` for a body the parser refused, and `/stages/name` for a check that does not know the entry. Absent when the problem is about the request as a whole" },
                    "detail": string() } } } })),
        // ---- requests
        // ---- resources (what the lists return)
    })
}

/// The request schema for `(method, path)`, if the operation takes a body.
#[must_use]
#[expect(clippy::too_many_lines, reason = "one arm per route that takes a body")]
pub fn request_schema(method: &str, path: &str) -> Option<&'static str> {
    Some(match (method, path) {
        ("post", "/api/contacts") => "ContactPayload",
        ("post", "/api/bridges/wpm/events") => "WpmEvent",
        ("put", "/api/contacts/{pid}") => "ContactChange",
        ("post", "/api/contacts/{pid}/repoint") => "RepointPayload",
        ("post", "/api/contacts/{pid}/consent") => "ConsentPayload",
        ("post", "/api/contacts/{pid}/consent/request") => "ConsentRequestPayload",
        ("put", "/api/contacts/{pid}/stakeholder") => "ContactStakeholderPayload",
        ("put", "/api/accounts/{pid}/stakeholder") => "AccountStakeholderPayload",
        ("post", "/api/accounts") => "AccountPayload",
        ("put", "/api/accounts/{pid}") => "AccountChange",
        ("post", "/api/activities") => "ActivityPayload",
        ("post", "/api/leads") => "LeadPayload",
        ("post", "/api/leads/{pid}/status") => "LeadStatusPayload",
        ("post", "/api/pipelines") => "PipelinePayload",
        ("post", "/api/deals") => "DealPayload",
        ("post", "/api/deals/{pid}/stage") => "DealStagePayload",
        ("post", "/api/deals/{pid}/reopen") => "ReopenPayload",
        ("post", "/api/segments") => "SegmentPayload",
        ("post", "/api/campaigns") => "CampaignPayload",
        ("put", "/api/campaigns/{pid}/unknown-outcome") => "UnknownOutcomePayload",
        (
            "post",
            "/api/campaigns/{pid}/status"
            | "/api/tickets/{pid}/status"
            | "/api/partnerships/{pid}/stage",
        ) => "StatusPayload",
        ("post", "/api/articles/{pid}/status") => "ArticleStatusPayload",
        ("post", "/api/nurture-sequences") => "SequencePayload",
        ("post", "/api/nurture-sequences/{pid}/enrollments") => "EnrollPayload",
        ("post", "/api/sla-policies") => "PolicyPayload",
        ("post", "/api/tickets") => "TicketPayload",
        ("put", "/api/tickets/{pid}/priority") => "PriorityPayload",
        ("post", "/api/tickets/{pid}/assign") => "AssignPayload",
        ("put", "/api/deals/{pid}") => "DealEditPayload",
        ("put", "/api/leads/{pid}") => "LeadEditPayload",
        ("put", "/api/tickets/{pid}") => "TicketEditPayload",
        (
            "put",
            "/api/deals/{pid}/position"
            | "/api/leads/{pid}/position"
            | "/api/tickets/{pid}/position",
        ) => "PositionPayload",
        ("put", "/api/activities/{pid}") => "ActivityEditPayload",
        ("post", "/api/views") | ("put", "/api/views/{pid}") => "ViewPayload",
        ("post", "/api/email-templates") | ("put", "/api/email-templates/{pid}") => {
            "EmailTemplatePayload"
        }
        ("post", "/api/email-templates/preview") => "EmailTemplatePreviewPayload",
        ("post", "/api/workflows") | ("put", "/api/workflows/{pid}") => "WorkflowPayload",
        ("post", "/api/custom-fields") => "CustomFieldPayload",
        ("post", "/api/tags") | ("put", "/api/tags/{pid}") => "TagPayload",
        ("post", "/api/reports/run") => "ReportSpec",
        ("post", "/api/reports") | ("put", "/api/reports/{pid}") => "ReportPayload",
        ("put", "/api/fx-rates") => "FxRatePayload",
        ("put", "/api/settings/organization") => "OrganizationSettingsPayload",
        ("put", "/api/consent-profiles/jurisdictions") => "ConsentJurisdictionPayload",
        ("post", "/api/consent-profiles/rows") => "ConsentProfileRowPayload",
        ("post", "/api/consent-profiles/acknowledgements") => {
            "ConsentProfileAcknowledgementPayload"
        }
        ("put", "/api/consent-purposes") => "ConsentPurposePayload",
        ("put", "/api/ticket-themes") => "TicketThemePayload",
        ("put", "/api/tickets/{pid}/theme") => "TicketThemeAssignPayload",
        ("put", "/api/accounts/{pid}/team") => "AccountTeamMemberPayload",
        ("post", "/api/engagement-exercises") => "EngagementExercisePayload",
        ("put", "/api/engagement-exercises/{pid}/participants") => "ExerciseParticipantPayload",
        ("post", "/api/contacts/{pid}/duplicates/defer") => "DeferDuplicatePayload",
        ("put", "/api/commission-plans") => "CommissionPlanPayload",
        ("put", "/api/quotas") => "QuotaPayload",
        ("put", "/api/quotas/teams") => "TeamPayload",
        ("put", "/api/quotas/territories") => "TerritoryPayload",
        ("put", "/api/quotas/splits/{pid}") => "DealSplitPayload",
        ("put", "/api/quotas/clawbacks/{pid}") => "ClawbackPayload",
        (
            "put",
            "/api/contacts/{pid}/tags"
            | "/api/accounts/{pid}/tags"
            | "/api/leads/{pid}/tags"
            | "/api/deals/{pid}/tags",
        ) => "RecordTagsPayload",
        ("post", "/api/business-calendars") | ("put", "/api/business-calendars/{pid}") => {
            "BusinessCalendarPayload"
        }
        ("put", "/api/sla-policies/{pid}/calendar") => "PolicyCalendarPayload",
        ("put", "/api/sla-policies/{pid}") => "PolicyChange",
        ("put", "/api/custom-fields/{pid}") => "CustomFieldChange",
        (
            "put",
            "/api/contacts/{pid}/custom-fields"
            | "/api/accounts/{pid}/custom-fields"
            | "/api/leads/{pid}/custom-fields"
            | "/api/deals/{pid}/custom-fields",
        ) => "CustomFieldValuesPayload",
        ("post", "/api/lead-imports/preview") => "LeadImportPreviewPayload",
        ("post", "/api/contact-imports/preview") => "ContactImportPreviewPayload",
        ("post", "/api/account-imports/preview") => "AccountImportPreviewPayload",
        ("post", "/api/contact-imports") => "ContactImportCommitPayload",
        ("post", "/api/account-imports") => "AccountImportCommitPayload",
        ("post", "/api/lead-imports") => "LeadImportCommitPayload",
        ("post", "/api/articles") | ("put", "/api/articles/{pid}") => "ArticlePayload",
        ("post", "/api/break-glass") => "GrantPayload",
        ("post", "/api/webhook-subscriptions") => "WebhookSubscriptionPayload",
        ("post", "/api/break-glass/{pid}/review") => "ReviewPayload",
        ("post", "/api/support-grants") => "RequestGrantPayload",
        ("post", "/api/support-grants/{pid}/revoke") => "RevokeGrantPayload",
        ("post", "/api/support-grants/{pid}/record-approvals") => "RecordApprovalPayload",
        ("post", "/api/operations/exit-export/requests") => "ExitExportRequestPayload",
        ("post", "/api/operations/exit-export") => "ExitExportPayload",
        ("post", "/api/accounts/{pid}/partnerships") => "PartnershipPayload",
        ("put", "/api/accounts/{pid}/membership") => "MembershipPayload",
        ("post", "/api/groups") => "GroupPayload",
        ("post" | "put", "/api/groups/{pid}/members") => "MemberPayload",
        ("post", "/api/contacts/{pid}/merge") => "MergePayload",
        ("post", "/api/contacts/{pid}/unmerge") => "UnmergePayload",
        (
            "post",
            "/api/contacts/{pid}/external-links"
            | "/api/accounts/{pid}/external-links"
            | "/api/deals/{pid}/external-links"
            | "/api/leads/{pid}/external-links",
        ) => "ExternalLinkPayload",
        _ => return None,
    })
}

/// The schema of a non-list `200` response for `(method, path)`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one arm per route with a single-object answer"
)]
pub fn response_schema(method: &str, path: &str) -> Option<&'static str> {
    Some(match (method, path) {
        ("get", "/api/contacts/{pid}") => "ContactDetail",
        ("get", "/api/email-templates/{pid}") => "EmailTemplate",
        ("post", "/api/email-templates/preview") => "EmailTemplatePreview",
        ("get", "/api/workflows/{pid}") => "Workflow",
        ("get", "/api/business-calendars/{pid}") => "BusinessCalendar",
        ("post", "/api/reports/run") | ("get", "/api/reports/{pid}/run") => "ReportResult",
        ("get", "/api/attribution") => "Attribution",
        ("put", "/api/fx-rates") => "FxRate",
        ("put", "/api/deals/{pid}") => "ExactDeal",
        ("get" | "put", "/api/settings/organization") => "OrganizationSettings",
        ("get", "/api/consent-profiles") => "ConsentProfilesView",
        ("put", "/api/consent-profiles/jurisdictions") => "ConsentJurisdiction",
        ("post", "/api/consent-profiles/rows") => "ConsentProfileRow",
        ("post", "/api/consent-profiles/acknowledgements") => "ConsentProfileAcknowledgement",
        ("put", "/api/consent-purposes") => "ConsentPurposeDefinition",
        ("put", "/api/ticket-themes") => "TicketTheme",
        ("put", "/api/tickets/{pid}/theme") => "TicketThemeResponse",
        ("put", "/api/accounts/{pid}/team") => "AccountTeamMember",
        ("delete", "/api/accounts/{pid}/team") => "AccountTeamRemoved",
        ("post", "/api/engagement-exercises") => "EngagementExercise",
        ("get", "/api/engagement-exercises/{pid}") => "EngagementExerciseDetail",
        ("put", "/api/engagement-exercises/{pid}/participants") => "ExerciseParticipant",
        ("put", "/api/commission-plans") => "CommissionPlan",
        ("put", "/api/quotas") => "Quota",
        ("put", "/api/quotas/teams") => "Team",
        ("get", "/api/quotas/team-attainment") => "TeamAttainmentReport",
        ("put", "/api/quotas/territories") => "Territory",
        ("post", "/api/bridges/ppm/deals/{pid}") => "DealDelivery",
        ("post", "/api/bridges/wpm/teams-import") => "TeamImport",
        ("post", "/api/bridges/wpm/events") => "WpmEventResult",
        ("post", "/api/bridges/wpm/employment-check") => "EmploymentCheck",
        ("get", "/api/quotas/territory-attainment") => "TerritoryAttainmentReport",
        ("get" | "put", "/api/quotas/splits/{pid}") => "DealSplit",
        ("get", "/api/quotas/attainment") => "QuotaAttainmentReport",
        ("put", "/api/sla-policies/{pid}/calendar" | "/api/sla-policies/{pid}") => "SlaPolicy",
        (
            "post",
            "/api/contacts/{pid}/attachments"
            | "/api/accounts/{pid}/attachments"
            | "/api/leads/{pid}/attachments"
            | "/api/deals/{pid}/attachments",
        ) => "Attachment",
        ("post", "/api/workflows/{pid}/dry-run") => "WorkflowDryRun",
        ("post", "/api/workflows/run-due") => "WorkflowSweep",
        ("get", "/api/contacts/{pid}/duplicates") => "ContactDuplicates",
        ("post", "/api/contacts/{pid}/duplicates/defer") => "DuplicateDeferral",
        ("delete", "/api/contacts/{pid}/duplicates/defer") => "DuplicateDeferralCleared",
        ("post", "/api/contacts/{pid}/merge") => "ContactMerge",
        ("post", "/api/contacts/{pid}/unmerge") => "ContactUnmerge",
        ("get", "/api/contacts/{pid}/merges") => "ContactMerges",
        (
            "post",
            "/api/contacts/{pid}/external-links"
            | "/api/accounts/{pid}/external-links"
            | "/api/deals/{pid}/external-links"
            | "/api/leads/{pid}/external-links",
        ) => "ExternalLink",
        (
            "get",
            "/api/contacts/{pid}/external-links"
            | "/api/accounts/{pid}/external-links"
            | "/api/deals/{pid}/external-links"
            | "/api/leads/{pid}/external-links",
        ) => "ExternalLinks",
        ("get", "/api/accounts/{pid}") => "AccountDetail",
        ("get", "/api/accounts/{pid}/clv") => "Clv",
        ("get", "/api/leads/{pid}") => "LeadDetail",
        ("get", "/api/tickets/{pid}") => "TicketDetail",
        ("get", "/api/groups/{pid}") => "Group",
        ("get", "/api/forecast") => "Forecast",
        ("post", "/api/forecast/snapshot") => "Snapshot",
        ("get", "/api/dashboards/sales") => "SalesDashboard",
        ("get", "/api/dashboards/sla") => "SlaDashboard",
        ("get", "/api/dashboards/activity") => "ActivityDashboard",
        ("get", "/api/segments/{pid}/preview") => "Preview",
        ("get", "/api/campaigns/{pid}/deliveries") => "Deliveries",
        ("get", "/api/campaigns/{pid}/funnel") => "CampaignFunnel",
        ("get", "/api/campaigns/{pid}/preview") => "CampaignPreview",
        ("post", "/api/nurture/advance") => "NurtureSweep",
        ("post", "/api/sla/sweep") => "SlaSweep",
        ("post", "/api/notifications/sweep") => "NotificationSweep",
        ("post", "/api/lead-imports/preview") => "LeadImportPreview",
        ("post", "/api/contact-imports/preview") => "ContactImportPreview",
        ("post", "/api/account-imports/preview") => "AccountImportPreview",
        ("post", "/api/contact-imports" | "/api/account-imports")
        | ("get", "/api/contact-imports/{pid}" | "/api/account-imports/{pid}") => "RecordImport",
        ("post", "/api/contact-imports/{pid}/undo" | "/api/account-imports/{pid}/undo") => {
            "RecordImportUndone"
        }
        ("post", "/api/lead-imports") | ("get", "/api/lead-imports/{pid}") => "LeadImport",
        ("post", "/api/lead-imports/{pid}/undo") => "LeadImportUndone",
        ("get", "/api/notifications/unread-count") => "UnreadCount",
        ("post", "/api/notifications/read-all") => "MarkedRead",
        ("put", "/api/notifications/{pid}/read") => "Notification",
        ("get", "/api/contacts/{pid}/subject-access") => "SubjectAccessExport",
        ("post", "/api/contacts/{pid}/erase") => "Erased",
        ("get", "/api/retention") => "RetentionReport",
        ("post", "/api/retention/sweep") => "RetentionSweep",
        ("post", "/api/break-glass") => "Grant",
        ("get", "/api/contacts/{pid}/consents") => "ConsentPurposes",
        ("post", "/api/contacts/{pid}/consent/request") => "ConsentRequested",
        ("post", "/api/contacts/{pid}/preferences-link") => "PreferencesLink",
        ("post", "/api/webhook-subscriptions") => "WebhookSubscriptionCreated",
        ("post", "/api/webhook-subscriptions/relay") => "WebhookRelay",
        ("post", "/api/webhook-subscriptions/{pid}/rotate-secret") => "WebhookSecretRotated",
        ("get", "/api/break-glass") => "Grants",
        ("post", "/api/break-glass/{pid}/review") => "Reviewed",
        (
            "post",
            "/api/support-grants"
            | "/api/support-grants/{pid}/approve"
            | "/api/support-grants/{pid}/revoke",
        ) => "SupportGrantRecord",
        ("get", "/api/support-grants") => "SupportGrantsList",
        ("post", "/api/support-grants/{pid}/record-approvals") => "SupportGrantRecordApproval",
        ("get", "/api/support-grants/{pid}/export") => "SupportGrantExport",
        (
            "post",
            "/api/operations/exit-export/requests"
            | "/api/operations/exit-export/requests/{pid}/approve",
        ) => "ExitExportRequest",
        ("post", "/api/operations/exit-export") => "ExitExportResponse",
        ("get", "/api/audits/verify") => "ChainVerdict",
        ("get", "/api/insights/stale-deals") => "StaleDeals",
        ("get", "/api/insights/followups") => "Followups",
        ("get", "/api/insights/pipeline-hygiene") => "HygieneFindings",
        ("get", "/api/insights/executive") => "ExecutivePack",
        ("get", "/api/insights/kb-deflection") => "KbDeflection",
        ("get", "/api/insights/forecast-trends") => "ForecastTrends",
        ("get", "/api/insights/sla") => "SlaRegister",
        ("get", "/api/insights/stuck-tickets") => "StuckTickets",
        ("get", "/api/insights/sla-attainment") => "SlaAttainment",
        ("get", "/api/insights/ticket-themes") => "TicketThemeRecurrence",
        ("get", "/api/insights/leadership-outcomes") => "LeadershipOutcomes",
        ("get", "/api/insights/dpo") => "DpoView",
        ("get", "/api/insights/cadence") => "Cadence",
        ("get", "/api/insights/contact-load") => "ContactLoadView",
        ("get", "/api/insights/engagement") => "EngagementView",
        ("get", "/api/insights/funnel") => "StageFunnel",
        ("get", "/api/insights/members") => "MembersView",
        ("get", "/api/insights/consent-by-account") => "ConsentByAccount",
        ("get", "/api/insights/stakeholders") => "StakeholderRegister",
        ("get", "/api/insights/partnerships") => "PartnershipsRegister",
        ("get", "/api/insights/memberships") => "MembershipsView",
        _ => return None,
    })
}

/// The schema of each row a list returns, for `GET path`.
#[must_use]
pub fn list_schema(path: &str) -> Option<&'static str> {
    Some(match path {
        "/api/contacts" => "Contact",
        "/api/accounts" => "Account",
        "/api/activities" => "Activity",
        "/api/leads" => "Lead",
        "/api/pipelines" => "Pipeline",
        "/api/deals" => "ListedDeal",
        "/api/tickets" => "Ticket",
        "/api/tickets/{pid}/suggested-articles" => "SuggestedArticle",
        "/api/articles" => "Article",
        "/api/articles/{pid}/versions" => "ArticleVersion",
        "/api/campaigns" => "Campaign",
        "/api/segments" => "Segment",
        "/api/sla-policies" => "SlaPolicy",
        "/api/nurture-sequences" => "SequenceView",
        "/api/audits/recent" | "/api/audits" | "/api/audits/{entity_pid}" => "AuditEntry",
        "/api/events/recent" => "Event",
        "/api/notifications" => "Notification",
        "/api/search" => "SearchHit",
        "/api/views" => "View",
        "/api/email-templates" => "EmailTemplate",
        "/api/email-templates/tokens" => "MergeToken",
        "/api/workflows" => "Workflow",
        "/api/custom-fields" => "CustomField",
        "/api/tags" => "Tag",
        "/api/reports" => "Report",
        "/api/fx-rates" => "FxRate",
        "/api/commission-plans" => "CommissionPlan",
        "/api/consent-purposes" => "ConsentPurposeDefinition",
        "/api/ticket-themes" => "TicketTheme",
        "/api/accounts/{pid}/team" => "AccountTeamMember",
        "/api/engagement-exercises" => "EngagementExercise",
        "/api/quotas" => "Quota",
        "/api/quotas/teams" => "Team",
        "/api/quotas/territories" => "Territory",
        "/api/quotas/clawbacks/{pid}" => "Clawback",
        "/api/business-calendars" => "BusinessCalendar",
        "/api/contacts/{pid}/attachments"
        | "/api/accounts/{pid}/attachments"
        | "/api/leads/{pid}/attachments"
        | "/api/deals/{pid}/attachments" => "Attachment",
        "/api/contacts/{pid}/custom-fields"
        | "/api/accounts/{pid}/custom-fields"
        | "/api/leads/{pid}/custom-fields"
        | "/api/deals/{pid}/custom-fields" => "CustomFieldValue",
        "/api/workflows/{pid}/runs" => "WorkflowRun",
        "/api/lead-imports" => "LeadImport",
        "/api/contact-imports" | "/api/account-imports" => "RecordImport",
        "/api/webhook-subscriptions" => "WebhookSubscription",
        "/api/webhook-subscriptions/{pid}/deliveries" => "WebhookDelivery",
        _ => return None,
    })
}

/// Attach `requestBody`, typed list responses, the `Error` body and the
/// `Created` response to the operations in `doc`.
pub fn attach(doc: &mut Value) {
    crate::json::put(doc, &["components", "schemas"], schemas());
    let json_body = |schema: Value| json!({ "application/json": { "schema": schema } });
    let Some(paths) = doc["paths"].as_object_mut() else {
        return;
    };
    for (path, item) in paths.iter_mut() {
        let Some(item) = item.as_object_mut() else {
            continue;
        };
        for (method, operation) in item.iter_mut() {
            if let Some(name) = request_schema(method, path) {
                crate::json::put(
                    operation,
                    &["requestBody"],
                    json!({
                    "required": true, "content": json_body(reference(name)) }),
                );
                if method == "post" && path.matches('{').count() == 0 && name.ends_with("Payload") {
                    crate::json::put(
                        operation,
                        &["responses", "200", "content"],
                        json_body(reference("Created")),
                    );
                }
            }
            if let Some(name) = response_schema(method, path) {
                crate::json::put(
                    operation,
                    &["responses", "200", "content"],
                    json_body(reference(name)),
                );
            }
            if method == "get"
                && let Some(name) = list_schema(path)
            {
                crate::json::put(
                    operation,
                    &["responses", "200", "content"],
                    json_body(json!({
                    "type": "array", "items": reference(name) })),
                );
            }
            if path.starts_with("/api/")
                && let Some(responses) = operation["responses"].as_object_mut()
            {
                for (status, response) in responses.iter_mut() {
                    if status.len() == 3
                        && !status.starts_with('2')
                        && response.get("content").is_none()
                    {
                        crate::json::put(
                            response,
                            &["content"],
                            json!({
                            "application/problem+json": { "schema": reference("Error") } }),
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::generated;

    #[test]
    fn request_schemas_come_from_the_payload_structs() {
        let all = generated();
        let contact = &all["ContactPayload"];
        assert_eq!(
            contact["required"],
            serde_json::json!(["person_ref", "display_name"])
        );
        assert_eq!(
            contact["additionalProperties"], false,
            "deny_unknown_fields"
        );
        // A defaulted member is optional and documents its default.
        assert_eq!(contact["properties"]["preferred_channel"]["type"], "string");
        assert!(contact["properties"]["preferred_channel"]["default"].is_string());
        assert_eq!(contact["properties"]["account_pid"]["format"], "uuid");
        assert_eq!(
            all["AccountPayload"]["required"],
            serde_json::json!(["organization_ref", "display_name"])
        );
    }

    /// Every `$ref` anywhere in the schemas names a schema that exists.
    #[test]
    fn every_reference_resolves() {
        fn refs(value: &serde_json::Value, found: &mut Vec<String>) {
            match value {
                serde_json::Value::Object(map) => {
                    for (key, inner) in map {
                        match (key.as_str(), inner) {
                            ("$ref", serde_json::Value::String(r)) => found.push(r.clone()),
                            _ => refs(inner, found),
                        }
                    }
                }
                serde_json::Value::Array(items) => items.iter().for_each(|v| refs(v, found)),
                _ => {}
            }
        }
        let all = super::schemas();
        let mut found = Vec::new();
        refs(&all, &mut found);
        assert!(found.iter().any(|r| r.ends_with("/StageInput")));
        for r in found {
            let name = r
                .strip_prefix("#/components/schemas/")
                .unwrap_or_else(|| panic!("{r}"));
            assert!(all.get(name).is_some(), "dangling reference {r}");
        }
    }
}
