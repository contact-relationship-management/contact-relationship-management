//! Read audit for the insight views and for the collection reads that have no audit of their own.

use axum::{
    extract::Request,
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::auth;

/// Collection reads audited here and not in their handler (CRM-R104, CRM-T281): the path, the
/// audit entity and the action. Each answers figures over records, or names who did or holds
/// what. `tests/requests/read_audit_census.rs` holds every plain `GET` to an audit or a reason.
const COLLECTIONS: &[(&str, &str, &str)] = &[
    (
        "/api/account-imports",
        "record_import",
        "account_import_list_read",
    ),
    ("/api/audits", "audit", "audit_trail_read"),
    ("/api/audits/recent", "audit", "audit_trail_read"),
    ("/api/break-glass", "break_glass", "break_glass_list_read"),
    (
        "/api/support-grants",
        "support_grant",
        "support_grants_list_read",
    ),
    (
        "/api/contact-imports",
        "record_import",
        "contact_import_list_read",
    ),
    ("/api/dashboards/activity", "dashboard", "dashboard_read"),
    ("/api/dashboards/sales", "dashboard", "dashboard_read"),
    ("/api/dashboards/sla", "dashboard", "dashboard_read"),
    ("/api/events/recent", "event", "event_list_read"),
    ("/api/forecast", "forecast", "forecast_read"),
    ("/api/groups", "working_group", "group_list_read"),
    ("/api/lead-imports", "lead_import", "lead_import_list_read"),
    ("/api/operations/jobs/waiting", "job", "waiting_jobs_read"),
    ("/api/quotas", "quota", "quota_list_read"),
    ("/api/quotas/teams", "team", "team_list_read"),
    (
        "/api/quotas/territories",
        "territory",
        "territory_list_read",
    ),
];

/// Reads about one record audited here and not in their handler: what comes before the record's
/// id, what comes after it, the audit entity and the action. The row is written on the record,
/// so it shows in that record's trail.
const RECORD_READS: &[(&str, &str, &str, &str)] = &[
    (
        "/api/account-imports/",
        "",
        "record_import",
        "account_import_read",
    ),
    ("/api/accounts/", "/clv", "account", "account_clv_read"),
    (
        "/api/accounts/",
        "/partnerships",
        "account",
        "account_partnerships_read",
    ),
    ("/api/accounts/", "/team", "account", "account_team_read"),
    (
        "/api/campaigns/",
        "/deliveries",
        "campaign",
        "campaign_deliveries_read",
    ),
    (
        "/api/campaigns/",
        "/funnel",
        "campaign",
        "campaign_funnel_read",
    ),
    (
        "/api/campaigns/",
        "/preview",
        "campaign",
        "campaign_preview_read",
    ),
    (
        "/api/contact-imports/",
        "",
        "record_import",
        "contact_import_read",
    ),
    (
        "/api/contacts/",
        "/consents",
        "contact",
        "consent_purposes_read",
    ),
    ("/api/lead-imports/", "", "lead_import", "lead_import_read"),
    ("/api/quotas/clawbacks/", "", "deal", "deal_clawbacks_read"),
    ("/api/quotas/splits/", "", "deal", "deal_split_read"),
    (
        "/api/webhook-subscriptions/",
        "/deliveries",
        "webhook_subscription",
        "webhook_deliveries_read",
    ),
    ("/api/workflows/", "/runs", "workflow", "workflow_runs_read"),
];

/// What a `GET` of `path` is audited as here: the entity, the action, the record (nil for a
/// collection) and the view named in the row. `None` for a path this middleware does not audit.
fn audited_as(path: &str) -> Option<(&'static str, &'static str, uuid::Uuid, String)> {
    if let Some(view) = path.strip_prefix("/api/insights/") {
        return Some((
            "insight",
            "insight_read",
            uuid::Uuid::nil(),
            view.to_string(),
        ));
    }
    let plain = path.strip_suffix('/').unwrap_or(path);
    if let Some((listed, entity, action)) =
        COLLECTIONS.iter().find(|(listed, _, _)| *listed == plain)
    {
        return Some((*entity, *action, uuid::Uuid::nil(), (*listed).to_string()));
    }
    RECORD_READS
        .iter()
        .find_map(|(before, after, entity, action)| {
            let id = plain.strip_prefix(before)?.strip_suffix(after)?;
            // Only a record's id sits between the two: a longer path is another route.
            let pid = uuid::Uuid::parse_str(id).ok()?;
            Some((*entity, *action, pid, format!("{before}{{pid}}{after}")))
        })
}

/// Read audit (CRM-T47 remainder, CRM-T281): every successful `GET /api/insights/*` writes an
/// `insight_read` entry, and every successful `GET` of a [`COLLECTIONS`] path writes its own,
/// naming the view and the caller. Fails closed — an unaudited disclosure is worse than an
/// error.
pub(crate) async fn insight_audit_mw(
    axum::extract::State(db): axum::extract::State<sqlx::PgPool>,
    req: Request,
    next: Next,
) -> Response {
    let read = if req.method() == axum::http::Method::GET {
        audited_as(req.uri().path())
    } else {
        None
    };
    let actor = if read.is_some() {
        auth::request_claims(req.headers())
            .await
            .ok()
            .map(|c| c.sub)
    } else {
        None
    };
    let response = next.run(req).await;
    let Some((entity, action, pid, view)) = read else {
        return response;
    };
    if !response.status().is_success() {
        return response;
    }
    match crate::models::audit_logs::Model::record_read_on(
        &db,
        entity,
        pid,
        action,
        actor.as_deref(),
        Some(serde_json::json!({ "view": view })),
    )
    .await
    {
        Ok(_) => response,
        Err(error) => {
            tracing::error!(%error, action, "read audit failed");
            axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::audited_as;
    use uuid::Uuid;

    #[test]
    fn an_insight_and_a_listed_collection_are_audited_and_nothing_else() {
        assert_eq!(
            audited_as("/api/insights/sla"),
            Some(("insight", "insight_read", Uuid::nil(), "sla".to_string()))
        );
        assert_eq!(
            audited_as("/api/dashboards/sales"),
            Some((
                "dashboard",
                "dashboard_read",
                Uuid::nil(),
                "/api/dashboards/sales".to_string()
            ))
        );
        // A trailing slash reaches the same handler, so it is the same read.
        assert_eq!(
            audited_as("/api/break-glass/"),
            Some((
                "break_glass",
                "break_glass_list_read",
                Uuid::nil(),
                "/api/break-glass".to_string()
            ))
        );
        // A record under a listed collection has its own audit, or none: not this one.
        assert_eq!(audited_as("/api/groups/abc"), None);
        assert_eq!(audited_as("/api/quotas/attainment"), None);
        assert_eq!(audited_as("/api/contacts"), None);
        assert_eq!(audited_as("/api/dashboards"), None);
    }

    #[test]
    fn a_listed_read_about_one_record_is_audited_on_that_record() {
        let pid = Uuid::from_u128(7);
        assert_eq!(
            audited_as(&format!("/api/accounts/{pid}/clv")),
            Some((
                "account",
                "account_clv_read",
                pid,
                "/api/accounts/{pid}/clv".to_string()
            ))
        );
        assert_eq!(
            audited_as(&format!("/api/lead-imports/{pid}")),
            Some((
                "lead_import",
                "lead_import_read",
                pid,
                "/api/lead-imports/{pid}".to_string()
            ))
        );
        // Not a record's id, or more path than the listed route has: another route's business.
        assert_eq!(audited_as("/api/lead-imports/preview"), None);
        assert_eq!(audited_as(&format!("/api/accounts/{pid}")), None);
        assert_eq!(audited_as(&format!("/api/accounts/{pid}/clv/more")), None);
        assert_eq!(audited_as(&format!("/api/workflows/{pid}")), None);
    }

    /// Reads about one record that write their audit row in the handler. Each has a request test
    /// that reads it and finds the row, or sits in a handler that the listed test covers.
    const IN_THE_HANDLER: &[&str] = &[
        "/api/accounts/{pid}",
        "/api/accounts/{pid}/attachments",
        "/api/accounts/{pid}/custom-fields",
        "/api/accounts/{pid}/external-links",
        "/api/accounts/{pid}/tags",
        "/api/attachments/{pid}/content",
        "/api/contacts/{pid}",
        "/api/contacts/{pid}/attachments",
        "/api/contacts/{pid}/consent",
        "/api/contacts/{pid}/custom-fields",
        "/api/contacts/{pid}/duplicates",
        "/api/contacts/{pid}/email-suppression",
        "/api/contacts/{pid}/external-links",
        "/api/contacts/{pid}/merges",
        "/api/contacts/{pid}/subject-access",
        "/api/contacts/{pid}/tags",
        "/api/deals/{pid}/attachments",
        "/api/deals/{pid}/custom-fields",
        "/api/deals/{pid}/external-links",
        "/api/deals/{pid}/tags",
        "/api/engagement-exercises/{pid}",
        "/api/support-grants/{pid}/export",
        "/api/groups/{pid}",
        "/api/leads/{pid}",
        "/api/leads/{pid}/attachments",
        "/api/leads/{pid}/custom-fields",
        "/api/leads/{pid}/external-links",
        "/api/leads/{pid}/tags",
        "/api/reports/{pid}/run",
        "/api/segments/{pid}/preview",
        "/api/tickets/{pid}",
    ];

    /// Reads with a path parameter that answer settings or text the organization wrote, or the
    /// trail itself, and write no row.
    const NOT_A_RECORD: &[(&str, &str)] = &[
        ("/api/articles/{pid}/versions", "an article's earlier text"),
        (
            "/api/audits/{entity_pid}",
            "the trail itself, for one record",
        ),
        (
            "/api/business-calendars/{pid}",
            "working hours and holidays",
        ),
        ("/api/email-templates/{pid}", "template text"),
        (
            "/api/tickets/{pid}/suggested-articles",
            "articles, by the ticket's words; the ticket's own read is audited",
        ),
        ("/api/workflows/{pid}", "a rule's definition"),
    ];

    /// Every `GET` with a path parameter is audited in its handler, audited here, or listed with
    /// why not (CRM-R104, CRM-T281). A new one fails until it is put in one of the three.
    #[test]
    fn every_get_about_one_record_is_audited_or_listed_with_a_reason() {
        let mut wrong = Vec::new();
        let mut seen = 0_usize;
        for (method, path, _, _, _) in crate::openapi_operations::OPERATIONS {
            if *method != "get" || !path.contains('{') {
                continue;
            }
            seen = seen.checked_add(1).expect("a count of routes");
            let nil = Uuid::nil().to_string();
            let concrete = path.replace("{pid}", &nil).replace("{entity_pid}", &nil);
            let places = [
                IN_THE_HANDLER.contains(path),
                audited_as(&concrete).is_some(),
                NOT_A_RECORD.iter().any(|(listed, _)| listed == path),
            ];
            match places.iter().filter(|here| **here).count() {
                1 => {}
                0 => wrong.push(format!("{path} is audited nowhere and listed nowhere")),
                _ => wrong.push(format!("{path} is in more than one place: {places:?}")),
            }
        }
        for listed in IN_THE_HANDLER
            .iter()
            .chain(NOT_A_RECORD.iter().map(|(path, _)| path))
        {
            let exists = crate::openapi_operations::OPERATIONS
                .iter()
                .any(|(method, path, _, _, _)| *method == "get" && path == listed);
            if !exists {
                wrong.push(format!("{listed} is listed but is not a GET route"));
            }
        }
        assert!(seen > 40, "the description lost its routes: {seen}");
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
