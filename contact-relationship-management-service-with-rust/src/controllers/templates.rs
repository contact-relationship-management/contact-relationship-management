//! Email templates with merge tokens (CRM-R36): `/api/email-templates`.
//!
//! A template is written once and filled in per recipient when a campaign or a nurture step makes
//! its message. The parsing, checking and rendering are in [`crate::rules::templates`]; this module
//! stores templates and gathers a contact's values.
//!
//! The routes run on `sqlx` (CRM-D24, CRM-T205), and so, since CRM-T216, do [`load`],
//! [`contact_values`], [`content_for`] and [`exists`], which campaigns and nurture steps call.

use crate::rules::absent::OrEmpty;
use std::collections::BTreeMap;

use axa::extract::Query;
use axa::prelude::*;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgExecutor};
use uuid::Uuid;

use super::merge::conflict;
use super::{PidPath, PidRef, unprocessable};
use crate::auth::MaybeAuthUser;
use crate::clients;
use crate::db;
use crate::json::Json;
use crate::models::_entities::contacts;
use crate::models::audit_logs::Model as Audit;
use crate::rules::templates as rules;
use crate::validation::Problems;

/// A template as stored.
#[derive(Debug, Clone)]
pub(crate) struct Template {
    subject: String,
    body: String,
    fallbacks: BTreeMap<String, String>,
    language: Option<String>,
}

/// `POST /api/email-templates` and `PUT /api/email-templates/{pid}` body (a `PUT` replaces it).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "EmailTemplatePayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct TemplatePayload {
    /// Unique, ignoring case.
    name: String,
    /// One line; may hold merge tokens except `{{unsubscribe_url}}`.
    subject: String,
    /// Plain text; may hold merge tokens and must hold `{{unsubscribe_url}}`.
    body: String,
    /// The template's own text for a token with no value, by token name.
    #[serde(default)]
    fallbacks: BTreeMap<String, String>,
    /// The language the template is written in, a BCP 47 tag (`ja`, `pt-BR`); its built-in
    /// fallbacks are in that language. Absent: English fallbacks. A language without built-in
    /// fallbacks needs the template's own for every token it uses (CRM-T169).
    #[serde(default)]
    language: Option<String>,
}

/// `POST /api/email-templates/preview` body: a draft, not yet saved.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "EmailTemplatePreviewPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct PreviewPayload {
    subject: String,
    body: String,
    #[serde(default)]
    fallbacks: BTreeMap<String, String>,
    /// The draft's language, as on a template.
    #[serde(default)]
    language: Option<String>,
    /// Tokens to treat as having no value, to see their fallbacks.
    #[serde(default)]
    blank: Vec<String>,
}

/// One template.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "EmailTemplate")]
pub(crate) struct TemplateView {
    #[schemars(with = "uuid::Uuid")]
    pid: String,
    name: String,
    subject: String,
    body: String,
    fallbacks: BTreeMap<String, String>,
    /// The language it is written in; absent when it names none (English fallbacks).
    language: Option<String>,
    /// How many live campaigns and nurture steps refer to it.
    in_use: i64,
    updated_at: crate::time::Timestamp,
}

/// A template rendered for the synthetic contact.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "EmailTemplatePreview")]
pub(crate) struct Preview {
    subject: String,
    /// The plain text that would be mailed.
    text: String,
    /// The body as HTML, every value escaped.
    html: String,
    /// The tokens that fell back to their fallback text.
    fell_back: Vec<String>,
    /// What would stop this draft being saved; empty when it can be.
    problems: Vec<String>,
}

/// One merge token.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "MergeToken")]
pub(crate) struct TokenInfo {
    name: String,
    description: String,
    /// The text used when the contact has no value, in the language asked for; absent for
    /// `unsubscribe_url`, and for a language with no built-in fallbacks.
    fallback: Option<String>,
    /// Whether every template body must contain it.
    required: bool,
}

/// A stored template and how many live campaigns and nurture steps name it.
struct Row {
    pid: Uuid,
    name: String,
    subject: String,
    body: String,
    fallbacks: serde_json::Value,
    language: Option<String>,
    in_use: i64,
    updated_at: crate::time::Timestamp,
}

impl TryFrom<Row> for TemplateView {
    type Error = axa::Error;

    fn try_from(row: Row) -> Result<Self> {
        Ok(Self {
            pid: row.pid.to_string(),
            name: row.name,
            subject: row.subject,
            body: row.body,
            fallbacks: crate::json::stored(row.fallbacks, "fallbacks")?,
            language: row.language,
            in_use: row.in_use,
            updated_at: row.updated_at,
        })
    }
}

fn validate(payload: &TemplatePayload) -> Result<()> {
    let mut problems = Problems::new();
    problems.require_text("name", &payload.name);
    if payload.name.trim().chars().count() > rules::MAX_NAME {
        problems.push_field(
            "name",
            format!("is longer than {} characters", rules::MAX_NAME),
        );
    }
    for (field, message) in rules::check(
        &payload.subject,
        &payload.body,
        &payload.fallbacks,
        payload.language.as_deref(),
    ) {
        problems.push_field(&field, message);
    }
    problems.finish()
}

fn taken() -> Error {
    unprocessable("a template with that name already exists")
}

/// `GET /api/email-templates/tokens` query.
#[derive(Debug, Deserialize)]
pub(crate) struct TokensQuery {
    /// The language whose built-in fallbacks to show; absent is a template with none (English).
    language: Option<String>,
}

/// `GET /api/email-templates/tokens?language=` — the merge tokens and their default fallbacks in
/// that language.
#[debug_handler]
async fn tokens(Query(query): Query<TokensQuery>) -> Result<Response> {
    let language = match query.language.as_deref().filter(|l| !l.trim().is_empty()) {
        Some(tag) => {
            Some(rules::language(tag).map_err(|why| unprocessable(&format!("language {why}")))?)
        }
        None => None,
    };
    let mut out: Vec<TokenInfo> = rules::TOKENS
        .iter()
        .map(|t| TokenInfo {
            name: t.name.to_string(),
            description: t.description.to_string(),
            fallback: rules::built_in_fallback(t.name, language.as_deref()).map(str::to_string),
            required: false,
        })
        .collect();
    out.push(TokenInfo {
        name: rules::UNSUBSCRIBE.to_string(),
        description: "The contact's signed unsubscribe link; every body must contain it"
            .to_string(),
        fallback: None,
        required: true,
    });
    format::json(out)
}

/// `GET /api/email-templates`.
#[debug_handler]
async fn list(State(ctx): State<AppContext>) -> Result<Response> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT t.pid, t.name, t.subject, t.body, t.fallbacks, t.language, t.updated_at,
             (SELECT count(*) FROM campaigns c
              WHERE c.template_pid = t.pid AND c.deleted_at IS NULL)
             + (SELECT count(*) FROM nurture_steps s
                WHERE s.template_pid = t.pid AND s.deleted_at IS NULL) AS "in_use!"
           FROM email_templates t ORDER BY lower(t.name), t.id"#,
    )
    .fetch_all(db::pool(&ctx))
    .await?;
    format::json(
        rows.into_iter()
            .map(TemplateView::try_from)
            .collect::<Result<Vec<_>>>()?,
    )
}

/// `GET /api/email-templates/{pid}`.
#[debug_handler]
async fn show(State(ctx): State<AppContext>, PidPath(pid): PidPath) -> Result<Response> {
    let row = sqlx::query_as!(
        Row,
        r#"SELECT t.pid, t.name, t.subject, t.body, t.fallbacks, t.language, t.updated_at,
             (SELECT count(*) FROM campaigns c
              WHERE c.template_pid = t.pid AND c.deleted_at IS NULL)
             + (SELECT count(*) FROM nurture_steps s
                WHERE s.template_pid = t.pid AND s.deleted_at IS NULL) AS "in_use!"
           FROM email_templates t WHERE t.pid = $1"#,
        pid,
    )
    .fetch_optional(db::pool(&ctx))
    .await?
    .ok_or(Error::NotFound)?;
    format::json(TemplateView::try_from(row)?)
}

/// The language as stored: trimmed, and absent when blank.
fn language_of(payload: &TemplatePayload) -> Option<&str> {
    payload
        .language
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty())
}

/// `POST /api/email-templates`.
#[debug_handler]
async fn create(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<TemplatePayload>,
) -> Result<Response> {
    validate(&payload)?;
    let pid = Uuid::new_v4();
    let mut txn = db::pool(&ctx).begin().await?;
    let inserted = sqlx::query!(
        "INSERT INTO email_templates (pid, name, subject, body, fallbacks, language) \
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        pid,
        payload.name.trim(),
        payload.subject,
        payload.body,
        serde_json::json!(payload.fallbacks),
        language_of(&payload),
    )
    .execute(&mut *txn)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Err(taken());
    }
    Audit::record_on(
        &mut txn,
        "email_template",
        pid,
        "created",
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// `PUT /api/email-templates/{pid}` — replace a template.
#[debug_handler]
async fn replace(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
    Json(payload): Json<TemplatePayload>,
) -> Result<Response> {
    validate(&payload)?;
    let mut txn = db::pool(&ctx).begin().await?;
    let changed = sqlx::query!(
        "UPDATE email_templates SET name = $2, subject = $3, body = $4, fallbacks = $5, \
         language = $6, updated_at = now() WHERE pid = $1",
        pid,
        payload.name.trim(),
        payload.subject,
        payload.body,
        serde_json::json!(payload.fallbacks),
        language_of(&payload),
    )
    .execute(&mut *txn)
    .await
    .map_err(|error| super::unless_taken(error, taken))?;
    if changed.rows_affected() == 0 {
        return Err(Error::NotFound);
    }
    Audit::record_on(
        &mut txn,
        "email_template",
        pid,
        "updated",
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// `DELETE /api/email-templates/{pid}` — refused while a campaign or step uses it.
#[debug_handler]
async fn remove(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let mut txn = db::pool(&ctx).begin().await?;
    // The lock may wait for an assignment. Only the next statement sees it commit.
    sqlx::query!(
        "SELECT pid FROM email_templates WHERE pid = $1 FOR UPDATE",
        pid
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?;
    let used = sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM campaigns \
             WHERE template_pid = $1 AND deleted_at IS NULL \
             UNION ALL SELECT 1 FROM nurture_steps \
             WHERE template_pid = $1 AND deleted_at IS NULL) AS \"used!\"",
        pid
    )
    .fetch_one(&mut *txn)
    .await?;
    if used {
        return Err(conflict(
            "a campaign or nurture step still uses this template",
        ));
    }
    sqlx::query!("DELETE FROM email_templates WHERE pid = $1", pid)
        .execute(&mut *txn)
        .await?;
    Audit::record_on(
        &mut txn,
        "email_template",
        pid,
        "deleted",
        caller.actor(),
        None,
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// `POST /api/email-templates/preview` — a draft rendered for a synthetic contact.
#[debug_handler]
async fn preview(
    State(ctx): State<AppContext>,
    Json(payload): Json<PreviewPayload>,
) -> Result<Response> {
    let found = rules::check(
        &payload.subject,
        &payload.body,
        &payload.fallbacks,
        payload.language.as_deref(),
    );
    let mut problems = Problems::new();
    for token in &payload.blank {
        if !rules::TOKENS.iter().any(|t| t.name == token) {
            problems.push_field("blank", format!("{token} is not a token that can be blank"));
        }
    }
    if rules::parse(&payload.subject).is_err() || rules::parse(&payload.body).is_err() {
        for (field, message) in &found {
            problems.push_field(field, message.clone());
        }
    }
    problems.finish()?;
    let mut values = rules::synthetic_values();
    for token in &payload.blank {
        values.remove(token);
    }
    let mut rendered = rules::render(
        &payload.subject,
        &payload.body,
        &rules::Fill {
            values: &values,
            fallbacks: &payload.fallbacks,
            language: payload.language.as_deref(),
            unsubscribe_url: PREVIEW_UNSUBSCRIBE,
        },
    );
    let (_, sender) = super::organization::mail_settings(db::pool(&ctx)).await?;
    let footer = sender.footer();
    rendered.text.push_str(&footer);
    rendered
        .html
        .push_str(&rules::escape_html(&footer).replace('\n', "<br>\n"));
    format::json(Preview {
        subject: rendered.subject,
        text: rendered.text,
        html: rendered.html,
        fell_back: rendered.fell_back,
        problems: found
            .into_iter()
            .map(|(field, message)| format!("{field} {message}"))
            .collect(),
    })
}

/// The link shown in a preview. It is not a real token and goes nowhere.
const PREVIEW_UNSUBSCRIBE: &str = "https://example.invalid/unsubscribe/preview";

/// A saved template, or `None` when it is gone.
pub(crate) async fn load<'e>(db: impl PgExecutor<'e>, pid: Uuid) -> Result<Option<Template>> {
    sqlx::query!(
        "SELECT subject, body, fallbacks, language FROM email_templates WHERE pid = $1",
        pid,
    )
    .fetch_optional(db)
    .await?
    .map(|row| {
        Ok(Template {
            subject: row.subject,
            body: row.body,
            fallbacks: crate::json::stored(row.fallbacks, "fallbacks")?,
            language: row.language,
        })
    })
    .transpose()
}

/// The values a contact supplies to the tokens. A token the contact has no value for is left out.
pub(crate) async fn contact_values<'e>(
    db: impl PgExecutor<'e>,
    contact: &contacts::Model,
) -> Result<BTreeMap<String, String>> {
    let mut values = BTreeMap::new();
    // The given name is the one on file only: the display name's first word is the family name
    // in many orders, and some names have no spaces (CRM-T169). Without one, the fallback.
    if let Some(given) = &contact.given_name {
        values.insert("given_name".to_string(), given.clone());
    }
    values.insert("name".to_string(), contact.display_name.clone());
    if let Some(family) = &contact.family_name {
        values.insert("family_name".to_string(), family.clone());
    }
    if let Some(title) = &contact.job_title {
        values.insert("job_title".to_string(), title.clone());
    }
    let account = match contact.account_pid {
        Some(pid) => crate::models::rows::account(db, pid).await?,
        None => None,
    };
    if let Some(account) = &account {
        values.insert("account_name".to_string(), account.display_name.clone());
    }
    let owner = contact
        .owner_ref
        .as_deref()
        .or(account.as_ref().and_then(|a| a.owner_ref.as_deref()));
    if let Some(owner) = owner
        && let Ok(entity_ref) = <entity_ref::EntityRef as std::str::FromStr>::from_str(owner)
        && let Some(name) = clients::display_name(&entity_ref).await
    {
        values.insert("rep_name".to_string(), name);
    }
    Ok(values)
}

/// The subject and plain text of template `pid` for `contact`, or `None` when the template is
/// gone. `unsubscribe_url` is the contact's signed link; real sending always has one, so an absent
/// link only happens when nothing is mailed.
pub(crate) async fn content_for(
    db: &mut PgConnection,
    pid: Uuid,
    contact: &contacts::Model,
    unsubscribe_url: Option<&str>,
) -> Result<Option<rules::CommercialMail>> {
    let Some(template) = load(&mut *db, pid).await? else {
        return Ok(None);
    };
    let values = contact_values(&mut *db, contact).await?;
    let rendered = rules::render(
        &template.subject,
        &template.body,
        &rules::Fill {
            values: &values,
            fallbacks: &template.fallbacks,
            language: template.language.as_deref(),
            unsubscribe_url: unsubscribe_url.or_empty(),
        },
    );
    Ok(Some(rules::CommercialMail {
        subject: rendered.subject,
        text: rendered.text,
        language: template.language,
    }))
}

/// Whether template `pid` exists, holding it (`FOR KEY SHARE`) until the caller's transaction
/// ends: a campaign or step that is about to name it keeps it from being removed, and a removal
/// under way makes this wait and then answer `false`. `template_pid` has no foreign key, so this
/// is what keeps a campaign or step from naming a template that is gone.
pub(crate) async fn hold(conn: &mut PgConnection, pid: Uuid) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        "SELECT 1 AS \"one!\" FROM email_templates WHERE pid = $1 FOR KEY SHARE",
        pid,
    )
    .fetch_optional(conn)
    .await?
    .is_some())
}

/// The email template routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/email-templates", get(list))
        .add("/email-templates", post(create))
        .add("/email-templates/tokens", get(tokens))
        .add("/email-templates/preview", post(preview))
        .add("/email-templates/{pid}", get(show))
        .add("/email-templates/{pid}", put(replace))
        .add("/email-templates/{pid}", delete(remove))
}
