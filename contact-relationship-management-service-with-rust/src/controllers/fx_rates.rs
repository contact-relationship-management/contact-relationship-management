//! Exchange rates (CRM-R50): `/api/fx-rates`.
//!
//! Rates are entered by hand, one per pair and day, each with its source; nothing is fetched. A
//! report that converts reads them through [`crate::rules::fx`]. Changing a rate is a write and is
//! audited with the pair, the rate, the day and the source.
//!
//! Everything runs on `sqlx` (CRM-D24, CRM-T205); the conversions' rate reader since CRM-T216.

use crate::time::Date;
use axa::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::paging::Page;
use super::views::owner_of;
use super::{PidPath, PidRef};
use crate::auth::MaybeAuthUser;
use crate::db;
use crate::json::Json;
use crate::models::audit_logs::Model as Audit;
use crate::rules::fx::{self, Rate};
use crate::validation::Problems;

/// Most rates per page.
const MAX_LISTED: u64 = 1000;

/// `PUT /api/fx-rates` body: sets the rate of one pair on one day, replacing any already there.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "FxRatePayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct RatePayload {
    /// The currency being bought with, an ISO 4217 code (CRM-T168).
    from: String,
    /// The currency it buys.
    to: String,
    /// How many `to` one `from` buys, as a decimal text such as `"1.27"` (at most 9 places).
    rate: String,
    /// The day the rate takes effect.
    effective_on: Date,
    /// Where it came from, in words.
    source: String,
}

/// One recorded rate.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "FxRate")]
pub(crate) struct RateView {
    #[schemars(with = "uuid::Uuid")]
    pid: String,
    from: String,
    to: String,
    /// A decimal text, trailing zeros dropped.
    rate: String,
    effective_on: Date,
    source: String,
    /// Who set it.
    set_by: String,
}

/// A stored rate, as `sqlx` reads it.
struct Row {
    pid: Uuid,
    from_currency: String,
    to_currency: String,
    rate_ppb: i64,
    effective_on: Date,
    source: String,
    set_by: String,
}

impl From<Row> for RateView {
    fn from(row: Row) -> Self {
        Self {
            pid: row.pid.to_string(),
            from: row.from_currency.trim().to_string(),
            to: row.to_currency.trim().to_string(),
            rate: fx::format_rate(row.rate_ppb),
            effective_on: row.effective_on,
            source: row.source,
            set_by: row.set_by,
        }
    }
}

/// Every recorded rate that involves `currency`, for a conversion into or out of it.
///
/// # Errors
///
/// When the query fails.
pub(crate) async fn rates_involving<'e>(
    db: impl sqlx::PgExecutor<'e>,
    currency: &str,
) -> Result<Vec<Rate>> {
    Ok(sqlx::query!(
        "SELECT trim(from_currency) AS \"from_currency!\", trim(to_currency) AS \"to_currency!\", \
         rate_ppb, effective_on, source FROM fx_rates WHERE from_currency = $1 OR to_currency = $1",
        currency,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|row| Rate {
        from: row.from_currency,
        to: row.to_currency,
        ppb: row.rate_ppb,
        effective_on: row.effective_on,
        source: row.source,
    })
    .collect())
}

/// An exchange rate a conversion used (CRM-R50).
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ReportRateUsed")]
pub(crate) struct RateUsed {
    from: String,
    to: String,
    /// How many `to` one `from` buys, as recorded.
    rate: String,
    effective_on: Date,
    source: String,
    /// The recorded rate is for the reverse pair, so the amount was divided by it.
    inverted: bool,
}

/// Sums in one currency that could not be converted.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ReportUnconverted")]
pub(crate) struct Unconverted {
    pub currency: String,
    /// How many group sums were left out.
    pub groups: usize,
    /// Their total, in that currency's minor units.
    pub amount_minor: i64,
    /// Exact minor units for the browser.
    pub amount_minor_text: String,
}

/// Sums converted into one currency, and what the conversion used and left out.
pub(crate) struct Done {
    /// `(group, value in the target currency)`, largest first.
    pub rows: Vec<(String, i64)>,
    /// The day whose rates were used.
    pub rate_date: Date,
    pub rates: Vec<RateUsed>,
    pub unconverted: Vec<Unconverted>,
}

/// Convert `(group, currency, sum)` rows into `target` with the rates in force on `rate_date`
/// (today when absent). A date in the future is a `422` naming `member`.
///
/// # Errors
///
/// A `422` for a future date, or when the rates cannot be read.
pub(crate) async fn convert_sums(
    ctx: &AppContext,
    target: &str,
    rate_date: Option<Date>,
    member: &str,
    sums: &[(String, String, i64)],
) -> Result<Done> {
    // The organization's today (CRM-T171): a rate dated today there is not in the future.
    let today = super::organization::organization_today(crate::db::pool(ctx)).await?;
    let day = rate_date.unwrap_or(today);
    if day > today {
        let mut problems = Problems::new();
        problems.push_field(member, "is in the future");
        problems.finish()?;
    }
    let rates = rates_involving(db::pool(ctx), target).await?;
    let done = fx::convert_rows(sums, target, day, &rates).ok_or_else(super::too_large)?;
    Ok(Done {
        rows: done.rows,
        rate_date: day,
        rates: done
            .used
            .into_iter()
            .map(|(from, picked)| RateUsed {
                from,
                to: target.to_string(),
                rate: fx::format_rate(picked.rate.ppb),
                effective_on: picked.rate.effective_on,
                source: picked.rate.source,
                inverted: picked.inverted,
            })
            .collect(),
        unconverted: done
            .left_out
            .into_iter()
            .map(|l| Unconverted {
                currency: l.currency,
                groups: l.groups,
                amount_minor: l.amount_minor,
                amount_minor_text: l.amount_minor.to_string(),
            })
            .collect(),
    })
}

/// Convert `(day, currency, amount)` deals into `target`, each at the rate in force on its own day
/// (CRM-R70), and add them: the total, the distinct rates used and what had no rate on its day.
///
/// # Errors
///
/// When the rates cannot be read.
pub(crate) async fn convert_dated(
    ctx: &AppContext,
    target: &str,
    deals: &[(Date, String, i64)],
) -> Result<(i64, Vec<RateUsed>, Vec<Unconverted>)> {
    let rates = rates_involving(db::pool(ctx), target).await?;
    let done = fx::convert_dated(deals, target, &rates).ok_or_else(super::too_large)?;
    Ok((
        done.total,
        done.used
            .into_iter()
            .map(|(from, picked)| RateUsed {
                from,
                to: target.to_string(),
                rate: fx::format_rate(picked.rate.ppb),
                effective_on: picked.rate.effective_on,
                source: picked.rate.source,
                inverted: picked.inverted,
            })
            .collect(),
        done.left_out
            .into_iter()
            .map(|l| Unconverted {
                currency: l.currency,
                groups: l.groups,
                amount_minor: l.amount_minor,
                amount_minor_text: l.amount_minor.to_string(),
            })
            .collect(),
    ))
}

/// Convert `(group, day, currency, sum)` rows into `target`, each at the rate in force on its own
/// day (CRM-R83); the rates are read once.
///
/// # Errors
///
/// When the rates cannot be read.
pub(crate) async fn convert_rows_dated(
    ctx: &AppContext,
    target: &str,
    rows: &[(String, Date, String, i64)],
) -> Result<(Vec<(String, i64)>, Vec<RateUsed>, Vec<Unconverted>)> {
    let rates = rates_involving(db::pool(ctx), target).await?;
    let done = fx::convert_rows_dated(rows, target, &rates).ok_or_else(super::too_large)?;
    Ok((
        done.rows,
        done.used
            .into_iter()
            .map(|(from, picked)| RateUsed {
                from,
                to: target.to_string(),
                rate: fx::format_rate(picked.rate.ppb),
                effective_on: picked.rate.effective_on,
                source: picked.rate.source,
                inverted: picked.inverted,
            })
            .collect(),
        done.left_out
            .into_iter()
            .map(|l| Unconverted {
                currency: l.currency,
                groups: l.groups,
                amount_minor: l.amount_minor,
                amount_minor_text: l.amount_minor.to_string(),
            })
            .collect(),
    ))
}

/// `GET /api/fx-rates` — the recorded rates, newest first (at most 1000 per page).
#[debug_handler]
async fn list(State(ctx): State<AppContext>, uri: axum::http::Uri) -> Result<Response> {
    let page = Page::new(&uri, MAX_LISTED)?;
    let (limit, offset) = page.bounds();
    let rows = sqlx::query_as!(
        Row,
        "SELECT pid, from_currency, to_currency, rate_ppb, effective_on, source, set_by \
         FROM fx_rates ORDER BY effective_on DESC, from_currency, to_currency LIMIT $1 OFFSET $2",
        limit,
        offset,
    )
    .fetch_all(db::pool(&ctx))
    .await?;
    let (rows, more) = page.split(rows);
    page.respond(
        rows.into_iter().map(RateView::from).collect::<Vec<_>>(),
        more,
    )
}

/// `PUT /api/fx-rates` — set a rate; audited.
#[debug_handler]
async fn set(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<RatePayload>,
) -> Result<Response> {
    let mut problems = Problems::new();
    let from = fx::currency(&payload.from)
        .map_err(|why| problems.push_field("from", why))
        .ok();
    let to = fx::currency(&payload.to)
        .map_err(|why| problems.push_field("to", why))
        .ok();
    if from.is_some() && from == to {
        problems.push_field("to", "a rate is between two different currencies");
    }
    let ppb = fx::parse_rate(&payload.rate)
        .map_err(|why| problems.push_field("rate", why))
        .ok();
    let source = fx::source(&payload.source)
        .map_err(|why| problems.push_field("source", why))
        .ok();
    problems.finish()?;
    let (Some(from), Some(to), Some(ppb), Some(source)) = (from, to, ppb, source) else {
        return Err(super::unprocessable("the rate cannot be set"));
    };

    let who = owner_of(&caller)?;
    let mut txn = db::pool(&ctx).begin().await?;
    let row = sqlx::query_as!(
        Row,
        "INSERT INTO fx_rates (pid, from_currency, to_currency, rate_ppb, effective_on, \
                               source, set_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) \
         ON CONFLICT (from_currency, to_currency, effective_on) DO UPDATE SET \
           rate_ppb = EXCLUDED.rate_ppb, source = EXCLUDED.source, \
           set_by = EXCLUDED.set_by, updated_at = now() \
         RETURNING pid, from_currency, to_currency, rate_ppb, effective_on, source, set_by",
        Uuid::new_v4(),
        from.as_str(),
        to.as_str(),
        ppb,
        payload.effective_on,
        source.as_str(),
        who,
    )
    .fetch_one(&mut *txn)
    .await?;
    let pid = row.pid;
    let made = RateView::from(row);
    Audit::record_on(
        &mut txn,
        "fx_rate",
        pid,
        "set",
        caller.actor(),
        Some(serde_json::json!({
            "from": made.from, "to": made.to, "rate": made.rate,
            "effective_on": made.effective_on, "source": made.source,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(made)
}

/// `DELETE /api/fx-rates/{pid}` — remove a rate; audited. `404` when there is none.
#[debug_handler]
async fn remove(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let mut txn = db::pool(&ctx).begin().await?;
    let gone: RateView = sqlx::query_as!(
        Row,
        "DELETE FROM fx_rates WHERE pid = $1 \
         RETURNING pid, from_currency, to_currency, rate_ppb, effective_on, source, set_by",
        pid,
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?
    .into();
    Audit::record_on(
        &mut txn,
        "fx_rate",
        pid,
        "deleted",
        caller.actor(),
        Some(serde_json::json!({
            "from": gone.from, "to": gone.to, "rate": gone.rate,
            "effective_on": gone.effective_on,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(PidRef {
        pid: pid.to_string(),
    })
}

/// The exchange rate routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/fx-rates", get(list))
        .add("/fx-rates", put(set))
        .add("/fx-rates/{pid}", delete(remove))
}
