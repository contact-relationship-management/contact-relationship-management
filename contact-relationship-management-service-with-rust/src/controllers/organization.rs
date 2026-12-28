//! The organization's calendar (CRM-T171), commercial sender (CRM-T166) and stalled deals (CRM-T183):
//! `/api/settings/organization`.
//!
//! One row (`organization_settings`): the IANA time zone that decides "today" in the service and
//! the months of reports, the month the fiscal year starts, and after how many days without a
//! stage move or an activity an open deal is stalled (CRM-D20). Anyone signed in may read it; only
//! an administrator may change it (the policy derives `Destructive` for the `PUT`), and a change
//! is audited with both values.
//!
//! The routes and the public readers below run on `sqlx` (CRM-D24, CRM-T215); the readers take
//! any executor, so the workflow engine reads them inside its run's transaction. What a row means
//! is in `periods_from` and `stalled_from`.

use axa::prelude::*;
use serde::{Deserialize, Serialize};
use sqlx::PgExecutor;
use uuid::Uuid;

use super::relationships::Patch;
use super::views::owner_of;
use crate::arith::OrOverflow;
use crate::auth::MaybeAuthUser;
use crate::db;
use crate::json::Json;
use crate::models::audit_logs::Model as Audit;
use crate::rules::periods::{self, Periods, USER_ZONE_HEADER};
use crate::rules::stalled;
use crate::validation::Problems;

/// The organization's calendar as the API shows it.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "OrganizationSettings")]
pub(crate) struct SettingsView {
    /// The IANA time zone of "today" and of report periods (`UTC` until one is set).
    time_zone: String,
    /// The month (1 to 12) the fiscal year starts in (1 until one is set).
    fiscal_year_start_month: u32,
    /// After how many days without a stage move or an activity an open deal is stalled (1 to
    /// 365; 14 until one is set).
    stalled_after_days: u32,
    /// Public sender name shown in commercial mail.
    sender_name: Option<String>,
    /// Multiline sender postal address.
    postal_address: Option<String>,
    /// Contact link or address shown in commercial mail.
    contact_link: Option<String>,
    /// When they were last changed.
    updated_at: crate::time::Timestamp,
    /// Who changed them last; absent while they are the starting values.
    set_by: Option<String>,
    /// "Today" in the organization's zone.
    today: crate::time::Date,
}

/// `PUT /api/settings/organization` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "OrganizationSettingsPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct SettingsPayload {
    /// An IANA time zone, such as `Asia/Tokyo`.
    time_zone: String,
    /// The month (1 to 12) the fiscal year starts in.
    fiscal_year_start_month: i64,
    /// After how many days (1 to 365) an open deal with no stage move or activity is stalled;
    /// absent keeps the stored value.
    stalled_after_days: Option<i64>,
    /// Public sender name (200 characters). Omit to keep, null to clear.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    sender_name: Patch<String>,
    /// Multiline postal address (1,024 bytes). Omit to keep, null to clear.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    postal_address: Patch<String>,
    /// Contact link or address (500 characters). Omit to keep, null to clear.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    contact_link: Patch<String>,
}

/// The stored row, if there is one.
struct Stored {
    time_zone: String,
    fiscal_year_start_month: i16,
    stalled_after_days: i16,
    sender_name: Option<String>,
    postal_address: Option<String>,
    contact_link: Option<String>,
    updated_at: crate::time::Timestamp,
    set_by: Option<String>,
}

async fn stored<'e>(db: impl PgExecutor<'e>) -> Result<Option<Stored>> {
    Ok(sqlx::query_as!(
        Stored,
        "SELECT time_zone, fiscal_year_start_month, stalled_after_days, updated_at, set_by, \
                sender_name, postal_address, contact_link \
         FROM organization_settings WHERE id = 1",
    )
    .fetch_optional(db)
    .await?)
}

/// The calendar part of the stored row: the zone, the fiscal month and the stalled days.
struct Calendar {
    time_zone: String,
    fiscal_year_start_month: i16,
    stalled_after_days: i16,
}

async fn row<'e>(db: impl PgExecutor<'e>) -> Result<Option<Calendar>> {
    Ok(sqlx::query_as!(
        Calendar,
        "SELECT time_zone, fiscal_year_start_month, stalled_after_days \
         FROM organization_settings WHERE id = 1"
    )
    .fetch_optional(db)
    .await?)
}

/// The calendar a stored zone and month stand for. A stored value that is no longer a known zone or
/// a month from 1 to 12 is corrupt data (RCA-IN-6): an error that names the field, never a
/// starting value in its place.
fn periods_from(zone: &str, month: i16) -> Result<Periods> {
    Ok(Periods {
        zone: periods::zone(zone)
            .map_err(|_| Error::string("the stored time zone is not a known zone"))?,
        fiscal_start_month: periods::fiscal_start_month(i64::from(month))
            .map_err(|_| Error::string("the stored fiscal year start month is not from 1 to 12"))?,
    })
}

/// The days a stored value stands for; one out of range is corrupt data, as above.
fn stalled_from(days: i16) -> Result<u32> {
    stalled::days(i64::from(days))
        .map_err(|_| Error::string("the stored stalled-after days are out of range"))
}

/// The organization's calendar; the starting values when none is stored. A stored zone or month that
/// is not valid is an error (RCA-IN-6).
///
/// # Errors
///
/// A database error.
pub async fn periods<'e>(db: impl PgExecutor<'e>) -> Result<Periods> {
    match row(db).await? {
        Some(row) => periods_from(&row.time_zone, row.fiscal_year_start_month),
        None => Ok(Periods::default()),
    }
}

/// Read the calendar and sender from the same settings revision at hand-off.
pub(super) async fn mail_settings<'e>(
    db: impl PgExecutor<'e>,
) -> Result<(Periods, crate::rules::templates::SenderDetails)> {
    let Some(row) = stored(db).await? else {
        return Ok(Default::default());
    };
    Ok((
        periods_from(&row.time_zone, row.fiscal_year_start_month)?,
        crate::rules::templates::SenderDetails {
            name: row.sender_name,
            postal_address: row.postal_address,
            contact_link: row.contact_link,
        },
    ))
}

/// After how many days an open deal is stalled; the starting 14 when none is stored.
///
/// # Errors
///
/// A database error.
pub async fn stalled_after_days<'e>(db: impl PgExecutor<'e>) -> Result<u32> {
    match row(db).await? {
        Some(row) => stalled_from(row.stalled_after_days),
        None => Ok(stalled::DEFAULT_DAYS),
    }
}

/// The zone of the caller of a request: the one it names in `CRM-Time-Zone`, when that is a real
/// zone, else the organization's.
///
/// # Errors
///
/// A database error.
pub async fn caller_zone<'e>(
    db: impl PgExecutor<'e>,
    headers: &axum::http::HeaderMap,
) -> Result<jiff::tz::TimeZone> {
    let org = periods(db).await?;
    let named = headers.get(USER_ZONE_HEADER).and_then(|v| v.to_str().ok());
    Ok(periods::caller_zone(named, &org))
}

/// "Today" for the caller of a request: in the zone it names in `CRM-Time-Zone`, else the
/// organization's.
///
/// # Errors
///
/// A database error.
pub async fn caller_today<'e>(
    db: impl PgExecutor<'e>,
    headers: &axum::http::HeaderMap,
) -> Result<crate::time::Date> {
    Ok(periods::today_in(
        crate::clock::now(),
        &caller_zone(db, headers).await?,
    ))
}

/// "Today" in the organization's zone, for what is not one caller's (a stored snapshot).
///
/// # Errors
///
/// A database error.
pub async fn organization_today<'e>(db: impl PgExecutor<'e>) -> Result<crate::time::Date> {
    Ok(periods::today_in(
        crate::clock::now(),
        &periods(db).await?.zone,
    ))
}

fn view(row: Option<Stored>) -> Result<SettingsView> {
    let found = match &row {
        Some(row) => periods_from(&row.time_zone, row.fiscal_year_start_month)?,
        None => Periods::default(),
    };
    let stalled_days = match &row {
        Some(row) => stalled_from(row.stalled_after_days)?,
        None => stalled::DEFAULT_DAYS,
    };
    let (updated_at, set_by, sender_name, postal_address, contact_link) = match row {
        Some(row) => (
            row.updated_at,
            row.set_by,
            row.sender_name,
            row.postal_address,
            row.contact_link,
        ),
        None => (crate::clock::now(), None, None, None, None),
    };
    Ok(SettingsView {
        time_zone: periods::zone_name(&found.zone).to_string(),
        fiscal_year_start_month: found.fiscal_start_month,
        stalled_after_days: stalled_days,
        sender_name,
        postal_address,
        contact_link,
        updated_at,
        set_by,
        today: periods::today_in(crate::clock::now(), &found.zone),
    })
}

/// `GET /api/settings/organization`.
#[debug_handler]
async fn show(State(ctx): State<AppContext>) -> Result<Response> {
    format::json(view(stored(db::pool(&ctx)).await?)?)
}

fn sender_changes(payload: &SettingsPayload, problems: &mut Problems) -> serde_json::Value {
    let mut changes = serde_json::Map::new();
    for (field, patch, limit) in [
        ("sender_name", &payload.sender_name, Some(200)),
        ("postal_address", &payload.postal_address, None),
        ("contact_link", &payload.contact_link, Some(500)),
    ] {
        if !patch.is_sent() {
            continue;
        }
        let Some(text) = patch.set() else {
            changes.insert(field.into(), "cleared".into());
            continue;
        };
        if text.trim().is_empty() {
            problems.push_field(field, format!("{field} cannot be blank"));
        }
        if let Some(max) = limit {
            if text.chars().count() > max {
                problems.push_field(field, format!("{field} exceeds {max} characters"));
            }
        } else {
            problems.cap_text(field, text);
        }
        if text
            .chars()
            .any(|ch| ch.is_control() && !(limit.is_none() && matches!(ch, '\n' | '\r')))
        {
            problems.push_field(field, format!("{field} contains a control character"));
        }
        changes.insert(field.into(), "set".into());
    }
    changes.into()
}

/// `PUT /api/settings/organization` — an administrator sets the zone and the fiscal year's start.
#[debug_handler]
async fn set(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<SettingsPayload>,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let mut problems = Problems::new();
    let zone = periods::zone(&payload.time_zone)
        .map_err(|why| problems.push_field("time_zone", why))
        .ok();
    let month = periods::fiscal_start_month(payload.fiscal_year_start_month)
        .map_err(|why| problems.push_field("fiscal_year_start_month", why))
        .ok();
    let sender = sender_changes(&payload, &mut problems);
    let stalled_days = stalled::days(
        payload
            .stalled_after_days
            .unwrap_or(i64::from(stalled::DEFAULT_DAYS)),
    )
    .map_err(|why| problems.push_field("stalled_after_days", why))
    .ok();
    problems.finish()?;
    let (Some(zone), Some(month), Some(stalled_days)) = (zone, month, stalled_days) else {
        return Err(super::unprocessable("the settings cannot be set"));
    };
    let who = owner_of(&caller)?;
    let mut txn = pool.begin().await?;
    // Keep omitted members in the upsert itself so concurrent calendar edits cannot undo them.
    let stored = sqlx::query_as!(
        Stored,
        "INSERT INTO organization_settings \
         (id, time_zone, fiscal_year_start_month, stalled_after_days, set_by, sender_name, postal_address, contact_link) \
         VALUES (1, $1, $2, $3, $4, $5, $6, $7) ON CONFLICT (id) DO UPDATE SET time_zone = EXCLUDED.time_zone, \
         fiscal_year_start_month = EXCLUDED.fiscal_year_start_month, \
         stalled_after_days = CASE WHEN $8 THEN EXCLUDED.stalled_after_days ELSE organization_settings.stalled_after_days END, \
         sender_name = CASE WHEN $9 THEN EXCLUDED.sender_name ELSE organization_settings.sender_name END, \
         postal_address = CASE WHEN $10 THEN EXCLUDED.postal_address ELSE organization_settings.postal_address END, \
         contact_link = CASE WHEN $11 THEN EXCLUDED.contact_link ELSE organization_settings.contact_link END, \
         set_by = EXCLUDED.set_by, updated_at = now() \
         RETURNING time_zone, fiscal_year_start_month, stalled_after_days, updated_at, set_by, \
                   sender_name, postal_address, contact_link",
        periods::zone_name(&zone),
        i16::try_from(month)
            .ok()
            .or_overflow("fiscal_year_start_month")?,
        i16::try_from(stalled_days)
            .ok()
            .or_overflow("stalled_after_days")?,
        who,
        payload.sender_name.set(),
        payload.postal_address.set(),
        payload.contact_link.set(),
        payload.stalled_after_days.is_some(),
        payload.sender_name.is_sent(),
        payload.postal_address.is_sent(),
        payload.contact_link.is_sent(),
    )
    .fetch_one(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "organization_settings",
        Uuid::nil(),
        "set",
        caller.actor(),
        Some(serde_json::json!({
            "time_zone": periods::zone_name(&zone),
            "fiscal_year_start_month": month,
            "stalled_after_days": stored.stalled_after_days,
            "sender": sender,
        })),
    )
    .await?;
    let result = view(Some(stored))?;
    txn.commit().await?;
    format::json(result)
}

/// The routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/settings/organization", get(show))
        .add("/settings/organization", put(set))
}
