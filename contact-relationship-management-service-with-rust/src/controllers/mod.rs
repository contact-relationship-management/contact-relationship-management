//! Axum controllers (axa `Routes`), one module per CRM module, plus
//! the shared error helpers.

use axa::error::ErrorDetail;
use axa::extract::Path;
use axa::prelude::*;
use axum::http::StatusCode;

use crate::validation::FieldProblem;

pub mod attachments;
pub mod attribution;
pub mod audits;
pub mod board;
pub mod break_glass;
pub mod bridges;
pub mod calendars;
pub mod consent_profiles;
pub mod custom_fields;
pub mod dashboards;
pub mod docs;
pub mod engagement;
pub mod external_links;
pub mod forms;
pub mod fx_rates;
pub mod insights;
pub mod kb;
pub mod lead_imports;
pub mod marketing;
pub mod merge;
pub mod metrics;
pub mod notifications;
pub mod operations;
pub mod organization;
pub mod paging;
pub mod privacy;
pub mod quotas;
pub mod record_imports;
pub mod relationships;
pub mod reports;
pub mod sales;
pub mod search;
pub mod support;
pub mod support_grants;
pub mod tags;
pub mod teams;
pub mod templates;
pub mod territories;
pub mod unmerge;
pub mod views;
pub mod webhooks;
pub mod workflows;

/// What a write that may meet a name already in use answers when the database refuses it: `taken` for
/// a unique key already held, and any other failure as the error it is (CRM-T427).
pub(crate) fn unless_taken(error: sqlx::Error, taken: fn() -> Error) -> Error {
    if error
        .as_database_error()
        .is_some_and(sqlx::error::DatabaseError::is_unique_violation)
    {
        taken()
    } else {
        error.into()
    }
}

/// A `{pid}` reference response: the record a `POST` created.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "Created")]
pub(crate) struct PidRef {
    #[schemars(with = "uuid::Uuid")]
    pub(crate) pid: String,
}

/// A state change: the status or stage to move to (`POST .../status`, `.../stage`).
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StatusPayload {
    pub(crate) to: String,
}

/// The single `{pid}` path parameter, parsed as a UUID: a value that is not
/// one is a `404`, like any other record that is not there. Replaces
/// `Path<String>` plus `records::parse_pid` in a handler.
#[derive(Clone, Copy, Debug)]
pub struct PidPath(pub uuid::Uuid);

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for PidPath {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut axum::http::request::Parts, state: &S) -> Result<Self> {
        let Path(raw) = Path::<String>::from_request_parts(parts, state)
            .await
            .map_err(|_| Error::NotFound)?;
        crate::models::records::parse_pid(&raw).map(Self)
    }
}

/// Map a non-empty problem list to the family's `422 Unprocessable
/// Entity` validation error (every problem in one response).
///
/// # Errors
///
/// Returns the `422` error when `problems` is non-empty.
pub fn ensure_valid(problems: &[String]) -> Result<()> {
    if problems.is_empty() {
        return Ok(());
    }
    Err(validation_error(
        &problems
            .iter()
            .map(|detail| FieldProblem {
                pointer: None,
                detail: detail.clone(),
            })
            .collect::<Vec<_>>(),
    ))
}

/// The `422` validation error for one problem (what `ensure_valid` returns
/// for a list of one).
#[must_use]
pub fn invalid(problem: &str) -> Error {
    validation_error(&[FieldProblem {
        pointer: None,
        detail: problem.to_string(),
    }])
}

/// A `422` for one problem about one request member (`field`, as the API
/// names it).
#[must_use]
pub fn invalid_field(field: &str, problem: &str) -> Error {
    validation_error(&[FieldProblem {
        pointer: Some(crate::validation::pointer(field)),
        detail: problem.to_string(),
    }])
}

/// The `422` for a list of problems: `description` joins the messages and
/// `errors` lists each with the member it is about.
#[must_use]
pub fn validation_error(problems: &[FieldProblem]) -> Error {
    let joined = problems
        .iter()
        .map(|p| p.detail.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    let mut detail = ErrorDetail::new("validation", joined);
    detail.errors = Some(serde_json::Value::Array(
        problems
            .iter()
            .map(|p| match &p.pointer {
                Some(pointer) => serde_json::json!({ "pointer": pointer, "detail": p.detail }),
                None => serde_json::json!({ "detail": p.detail }),
            })
            .collect(),
    ));
    Error::CustomError(StatusCode::UNPROCESSABLE_ENTITY, detail)
}

/// A `422` with a single message (state-machine refusals etc.).
#[must_use]
pub fn unprocessable(message: &str) -> Error {
    Error::CustomError(
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorDetail::new("unprocessable", message),
    )
}

/// The request's `Accept-Language`: `None` when it is not sent, a `422` when it is sent and is not
/// text (RCA-IN-2); it is not read as absent.
///
/// # Errors
///
/// A `422` that names the header and never its value.
pub fn accept_language(headers: &axum::http::HeaderMap) -> Result<Option<&str>> {
    headers
        .get(axum::http::header::ACCEPT_LANGUAGE)
        .map(|value| {
            value
                .to_str()
                .map_err(|_| unprocessable("Accept-Language is not text"))
        })
        .transpose()
}

/// A `422` for a figure that does not fit, where the arithmetic (`checked_*`, CRM-T301) returned
/// `None`: a number the caller sent, or a sum of stored ones, is too large to be worked out
/// exactly. Nothing is clamped or wrapped.
#[must_use]
pub fn too_large() -> Error {
    unprocessable("a figure is too large to calculate exactly")
}

/// Map a record-level authorization rejection (`(status, reason)`) to a
/// error response: `403` = policy denied; `401` = fail-safe when
/// claims are missing behind the guard.
#[must_use]
pub fn record_rejection((status, reason): (StatusCode, String)) -> Error {
    let code = if status == StatusCode::FORBIDDEN {
        "forbidden"
    } else {
        "unauthorized"
    };
    Error::CustomError(status, ErrorDetail::new(code, &reason))
}

#[cfg(test)]
mod tests {
    #[test]
    fn too_large_is_a_422_that_shows_no_number() {
        let refused = super::too_large().to_string();
        assert!(
            refused.contains("too large to calculate exactly"),
            "{refused}"
        );
    }

    use super::*;
    use axum::{Router, routing::get};
    use axum_test::TestServer;

    async fn echo(PidPath(pid): PidPath) -> String {
        pid.to_string()
    }

    #[tokio::test]
    async fn pid_path_parses_a_uuid_and_answers_404_for_anything_else() {
        let server = TestServer::new(Router::new().route("/things/{pid}", get(echo)));
        let pid = uuid::Uuid::new_v4();
        let ok = server.get(&format!("/things/{pid}")).await;
        ok.assert_status_ok();
        ok.assert_text(pid.to_string());
        for bad in ["nope", "123", "00000000-0000-0000-0000-00000000000g"] {
            server
                .get(&format!("/things/{bad}"))
                .await
                .assert_status_not_found();
        }
    }

    /// Every `Path` and `Query` a handler takes is axa's, whose refusal says what was wrong
    /// and quotes nothing the caller sent (CRM-T219). `axa::prelude` still exports axum's, so
    /// a file that uses one without importing axa's would quietly get axum's refusal again.
    #[test]
    fn every_path_and_query_extractor_is_axa_s() {
        let mut found = Vec::new();
        let mut pending = vec![std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src"
        ))];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                if text.contains(concat!("axum::extract::", "Query"))
                    || text.contains(concat!("axum::extract::", "Path<"))
                {
                    found.push(format!("{}: names axum's extractor", path.display()));
                }
                if !text.contains("axa::prelude::*") {
                    continue;
                }
                for name in ["Path", "Query"] {
                    let used = [format!("{name}<"), format!("{name}(")].iter().any(|form| {
                        text.match_indices(form.as_str()).any(|(at, _)| {
                            !text[..at]
                                .ends_with(|c: char| c == ':' || c.is_alphanumeric() || c == '_')
                        })
                    });
                    let imported = text
                        .lines()
                        .any(|line| line.starts_with("use axa::extract::") && line.contains(name));
                    let other = text.contains("std::path::");
                    if used && !imported && !other {
                        found.push(format!("{}: {name} without axa::extract", path.display()));
                    }
                }
            }
        }
        assert!(found.is_empty(), "{found:#?}");
    }

    /// An empty problem list is fine; a list is one `422` that names every problem; one problem is
    /// the same refusal.
    #[test]
    fn a_problem_list_is_one_422_naming_every_problem() {
        assert!(super::ensure_valid(&[]).is_ok());
        let refused = super::ensure_valid(&["a is bad".to_string(), "b is bad".to_string()])
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("a is bad") && refused.contains("b is bad"),
            "{refused}"
        );
        let one = super::invalid("c is bad").to_string();
        assert!(one.contains("c is bad"), "{one}");
    }

    /// A record-level rejection keeps its status; a `403` is "forbidden", anything else
    /// "unauthorized".
    #[test]
    fn a_record_rejection_is_forbidden_for_403_and_unauthorized_otherwise() {
        use axum::http::StatusCode;
        let forbidden = super::record_rejection((StatusCode::FORBIDDEN, "not yours".to_string()));
        let text = format!("{forbidden:?}");
        assert!(text.contains("403") && text.contains("forbidden"), "{text}");
        let other = super::record_rejection((StatusCode::UNAUTHORIZED, "sign in".to_string()));
        let text = format!("{other:?}");
        assert!(
            text.contains("401") && text.contains("unauthorized"),
            "{text}"
        );
    }
}
