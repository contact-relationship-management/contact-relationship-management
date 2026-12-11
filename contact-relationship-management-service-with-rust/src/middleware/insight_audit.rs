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

/// What a `GET` of `path` is audited as here: the entity, the action and the view named in the
/// row. `None` for a path this middleware does not audit.
fn audited_as(path: &str) -> Option<(&'static str, &'static str, String)> {
    if let Some(view) = path.strip_prefix("/api/insights/") {
        return Some(("insight", "insight_read", view.to_string()));
    }
    let plain = path.strip_suffix('/').unwrap_or(path);
    COLLECTIONS
        .iter()
        .find(|(listed, _, _)| *listed == plain)
        .map(|(listed, entity, action)| (*entity, *action, (*listed).to_string()))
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
    let Some((entity, action, view)) = read else {
        return response;
    };
    if !response.status().is_success() {
        return response;
    }
    match crate::models::audit_logs::Model::record_read_on(
        &db,
        entity,
        uuid::Uuid::nil(),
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

    #[test]
    fn an_insight_and_a_listed_collection_are_audited_and_nothing_else() {
        assert_eq!(
            audited_as("/api/insights/sla"),
            Some(("insight", "insight_read", "sla".to_string()))
        );
        assert_eq!(
            audited_as("/api/dashboards/sales"),
            Some((
                "dashboard",
                "dashboard_read",
                "/api/dashboards/sales".to_string()
            ))
        );
        // A trailing slash reaches the same handler, so it is the same read.
        assert_eq!(
            audited_as("/api/break-glass/"),
            Some((
                "break_glass",
                "break_glass_list_read",
                "/api/break-glass".to_string()
            ))
        );
        // A record under a listed collection has its own audit, or none: not this one.
        assert_eq!(audited_as("/api/groups/abc"), None);
        assert_eq!(audited_as("/api/quotas/attainment"), None);
        assert_eq!(audited_as("/api/contacts"), None);
        assert_eq!(audited_as("/api/dashboards"), None);
    }
}
