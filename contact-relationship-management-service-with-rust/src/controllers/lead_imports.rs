//! Lead import from a CSV (CRM-R34): preview, commit in batches, undo.
//!
//! The file arrives as text in a JSON body. A preview saves nothing and reports each row;
//! a commit saves the valid rows as `source=import` leads and keeps their pids on an import
//! record so the whole import can be taken back. Duplicate advice comes from the matcher and
//! never blocks a row. Imported leads are not contacts and carry no consent.

use crate::arith::OrOverflow;
use crate::arith::Tally;
use std::collections::{HashMap, HashSet};

use axa::prelude::*;
use contact_relationship_management_matcher::{Contact as MatchContact, Verdict};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use super::paging::Page;
use super::relationships::{account_names, match_contact, matcher};
use super::sales::{NewLead, capture_lead};
use super::{PidPath, unprocessable};
use crate::auth::{self, MaybeAuthUser};
use crate::db;
use crate::json::Json;
use crate::models::audit_logs::Model as Audit;
use crate::models::rows;
use crate::rules::imports::{self as rules, Mapping};
use crate::validation::Problems;

/// Contacts (oldest first) and leads (newest first) read from the database at a time.
const SCAN_PAGE: i64 = 5_000;
/// Pages of each looked through: 50,000 contacts and 50,000 leads.
const SCAN_PAGES: usize = 10;
/// Candidates compared per row: those sharing most words of the name first, at most this many.
const PER_ROW: usize = 200;
/// Duplicates reported per row.
const ADVICE: usize = 3;

/// Keep the flag optional for clients that require every member with a schema default.
pub(super) fn optional_skip_flag(schema: &mut schemars::Schema) {
    schema.remove("default");
}

/// `POST /api/lead-imports/preview` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "LeadImportPreviewPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct PreviewPayload {
    /// The file's text: a header row, then one lead per row.
    csv: String,
    /// Which column holds what; leave out to get the columns and a suggestion.
    mapping: Option<Mapping>,
}

/// `POST /api/lead-imports` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "LeadImportCommitPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct CommitPayload {
    csv: String,
    mapping: Mapping,
    /// Where the list came from (a trade show, a partner).
    source_note: String,
    /// The day the list was obtained.
    obtained_on: crate::time::Date,
    /// Leave out rows that look like someone already known.
    /// Defaults to false when omitted.
    #[serde(default)]
    #[schemars(transform = super::lead_imports::optional_skip_flag)]
    skip_likely_duplicates: bool,
}

/// Something a row looks like.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[schemars(rename = "LeadImportDuplicate")]
pub(crate) struct Likeness {
    /// `contact`, `lead`, `account` or `row` (an earlier row of this file).
    pub(super) kind: &'static str,
    /// The record's pid, for a contact, a lead or an account.
    pub(super) pid: Option<Uuid>,
    /// The file row, for `row` (1-based, after the header).
    pub(super) row: Option<usize>,
    pub(super) name: String,
    pub(super) probability: f64,
    #[schemars(with = "String")]
    pub(super) verdict: Verdict,
}

/// One row of the report.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "LeadImportRow")]
pub(crate) struct RowReport {
    /// 1-based, after the header.
    pub(super) row: usize,
    /// `valid` or `invalid`.
    pub(super) status: &'static str,
    /// Why a row is invalid.
    pub(super) reason: Option<String>,
    pub(super) name: Option<String>,
    /// Advice only: who this row looks like.
    pub(super) likely_duplicates: Vec<Likeness>,
}

/// `POST /api/lead-imports/preview` response.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "LeadImportPreview")]
pub(crate) struct Preview {
    columns: Vec<String>,
    rows: usize,
    // Inline the complete response so it cannot replace the partial request mapping.
    #[schemars(schema_with = "Mapping::json_schema")]
    suggested_mapping: Mapping,
    /// Present when a mapping was given.
    report: Option<Vec<RowReport>>,
    valid: usize,
    invalid: usize,
    likely_duplicates: usize,
    /// The search for duplicates was limited, so a row with no advice may still match someone.
    duplicates_partial: bool,
}

fn tokens(name: &str) -> Vec<String> {
    crate::rules::search::words(name)
        .into_iter()
        .filter(|w| w.chars().count() >= 3)
        .collect()
}

/// One thing a row can be compared with.
struct Known {
    kind: &'static str,
    pid: Option<Uuid>,
    row: Option<usize>,
    name: String,
    matched: MatchContact,
}

/// Everyone the rows are compared with, an index of them by the words of their names, and whether
/// the search was cut off.
type Pool = (Vec<Known>, HashMap<String, Vec<usize>>, bool);

/// The contacts, then the leads, that the caller may read and whose names share one of `wanted`.
/// Looks through `SCAN_PAGES` of each, and keeps only those (CRM-T331).
async fn load_pool(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    wanted: &HashSet<String>,
) -> Result<Pool> {
    let database = db::pool(ctx);
    if wanted.is_empty() {
        return Ok((Vec::new(), HashMap::new(), false));
    }
    let readable = |attrs| {
        auth::authorize_record(caller, authentication_verifier::Action::Read, &attrs).is_ok()
    };
    let shares = |names: [Option<&str>; 3]| {
        let mut words = names.into_iter().flatten().flat_map(tokens);
        words.any(|word| wanted.contains(&word))
    };
    let mut contacts = Vec::new();
    let mut after = 0_i32;
    let mut contacts_cut = true;
    for _ in 0..SCAN_PAGES {
        let page = rows::contacts_after(database, after, SCAN_PAGE).await?;
        let Some(last) = page.last().map(|c| c.id) else {
            contacts_cut = false;
            break;
        };
        after = last;
        contacts.extend(page.into_iter().filter(|c| {
            shares([
                Some(&c.display_name),
                c.given_name.as_deref(),
                c.family_name.as_deref(),
            ]) && readable(auth::contact_resource_attrs(c))
        }));
    }
    if contacts_cut {
        contacts_cut = !rows::contacts_after(database, after, 1).await?.is_empty();
    }
    let mut leads = Vec::new();
    let mut before = i32::MAX;
    let mut leads_cut = true;
    for _ in 0..SCAN_PAGES {
        let page = rows::leads_before(database, before, SCAN_PAGE).await?;
        let Some(last) = page.last().map(|l| l.id) else {
            leads_cut = false;
            break;
        };
        before = last;
        // Advice names the lead, so one the caller may not read is not compared (CRM-T278).
        leads.extend(page.into_iter().filter(|l| {
            shares([Some(&l.display_name), None, None]) && readable(auth::lead_resource_attrs(l))
        }));
    }
    if leads_cut {
        leads_cut = !rows::leads_before(database, before, 1).await?.is_empty();
    }

    let accounts = account_names(database, contacts.iter()).await?;
    let known: Vec<Known> = contacts
        .iter()
        .map(|c| Known {
            kind: "contact",
            pid: Some(c.pid),
            row: None,
            name: c.display_name.clone(),
            matched: match_contact(c, &accounts),
        })
        .chain(leads.into_iter().map(|l| Known {
            kind: "lead",
            pid: Some(l.pid),
            row: None,
            matched: MatchContact::new().display_name(&l.display_name),
            name: l.display_name,
        }))
        .collect();
    let mut by_word: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, known) in known.iter().enumerate() {
        let words = [
            Some(known.name.as_str()),
            known.matched.given_name.as_deref(),
            known.matched.family_name.as_deref(),
        ]
        .into_iter()
        .flatten()
        .flat_map(tokens);
        for word in words {
            if !wanted.contains(&word) {
                continue;
            }
            let indices = by_word.entry(word).or_default();
            if indices.last() != Some(&index) {
                indices.push(index);
            }
        }
    }
    Ok((known, by_word, contacts_cut || leads_cut))
}

/// The records sharing a word with `words`: those sharing most first, then in the order read.
fn sharing(words: &[String], by_word: &HashMap<String, Vec<usize>>) -> Vec<usize> {
    let words: HashSet<&String> = words.iter().collect();
    let mut shared: HashMap<usize, usize> = HashMap::new();
    for index in words.into_iter().filter_map(|w| by_word.get(w)).flatten() {
        let count = shared.entry(*index).or_default();
        *count = count.tally(1);
    }
    let mut found: Vec<(usize, usize)> = shared.into_iter().collect();
    found.sort_unstable_by(|(a, x), (b, y)| y.cmp(x).then(a.cmp(b)));
    found.into_iter().map(|(index, _)| index).collect()
}

/// What the advice found: a report and the judged row for each line, and whether the search was
/// limited.
pub(super) type Advice = (Vec<RowReport>, Vec<Option<rules::Row>>, bool);

/// Judge every row and, for the valid ones, find who they look like.
async fn analyse(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    table: &rules::Table,
    mapping: &Mapping,
) -> Result<Advice> {
    let columns = rules::resolve(mapping, &table.headers).map_err(|m| unprocessable(&m))?;
    let judged = table
        .rows
        .iter()
        .map(|cells| rules::judge(cells, &columns, table.headers.len()))
        .collect();
    advise(ctx, caller, judged).await
}

/// For each judged row that is valid, the contacts, leads and earlier rows it looks like (advice
/// only). The contact and account imports (CRM-R43) use it too.
pub(super) async fn advise(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    rows: Vec<std::result::Result<rules::Row, String>>,
) -> Result<Advice> {
    let wanted: HashSet<String> = rows
        .iter()
        .flatten()
        .flat_map(|r| tokens(&r.name))
        .collect();
    let (mut pool, mut by_word, mut partial) = load_pool(ctx, caller, &wanted).await?;
    let mut reports = Vec::with_capacity(rows.len());
    let mut judged = Vec::with_capacity(rows.len());
    for (offset, judgement) in rows.into_iter().enumerate() {
        let number = offset.tally(1);
        let row = match judgement {
            Ok(row) => row,
            Err(reason) => {
                reports.push(RowReport {
                    row: number,
                    status: "invalid",
                    reason: Some(reason),
                    name: None,
                    likely_duplicates: Vec::new(),
                });
                judged.push(None);
                continue;
            }
        };
        let mut query = MatchContact::new().display_name(&row.name);
        if let Some(company) = &row.company {
            query = query.organization(company);
        }
        let mut candidates = sharing(&tokens(&row.name), &by_word);
        partial |= candidates.len() > PER_ROW;
        candidates.truncate(PER_ROW);
        let picked: Vec<&Known> = candidates.iter().filter_map(|i| pool.get(*i)).collect();
        let compared: Vec<MatchContact> = picked.iter().map(|p| p.matched.clone()).collect();
        let mut likely: Vec<Likeness> = matcher()
            .compare_one_to_many(&query, &compared)
            .into_iter()
            .zip(&picked)
            .filter(|(result, _)| result.verdict != Verdict::NonMatch)
            .map(|(result, p)| Likeness {
                kind: p.kind,
                pid: p.pid,
                row: p.row,
                name: p.name.clone(),
                probability: result.probability,
                verdict: result.verdict,
            })
            .collect();
        likely.sort_by(|a, b| b.probability.total_cmp(&a.probability));
        likely.truncate(ADVICE);
        // Later rows are compared with this one.
        let index = pool.len();
        for word in tokens(&row.name) {
            by_word.entry(word).or_default().push(index);
        }
        pool.push(Known {
            kind: "row",
            pid: None,
            row: Some(number),
            name: row.name.clone(),
            matched: query,
        });
        reports.push(RowReport {
            row: number,
            status: "valid",
            reason: None,
            name: Some(row.name.clone()),
            likely_duplicates: likely,
        });
        judged.push(Some(row));
    }
    Ok((reports, judged, partial))
}

fn read(csv: &str) -> Result<rules::Table> {
    rules::parse(csv).map_err(|m| unprocessable(&m))
}

/// `POST /api/lead-imports/preview` — columns and a suggested mapping; with a mapping, a report
/// per row. Saves nothing.
#[debug_handler]
async fn preview(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<PreviewPayload>,
) -> Result<Response> {
    let table = read(&payload.csv)?;
    let suggested = rules::suggest(&table.headers);
    let (report, duplicates_partial) = match &payload.mapping {
        Some(mapping) => {
            let (report, _, partial) = analyse(&ctx, &caller, &table, mapping).await?;
            (Some(report), partial)
        }
        None => (None, false),
    };
    let (valid, invalid, likely) = report.as_ref().map_or((0, 0, 0), |r| {
        (
            r.iter().filter(|x| x.status == "valid").count(),
            r.iter().filter(|x| x.status == "invalid").count(),
            r.iter().filter(|x| !x.likely_duplicates.is_empty()).count(),
        )
    });
    Audit::record_read_on(
        db::pool(&ctx),
        "lead_import",
        Uuid::nil(),
        "lead_import_previewed",
        caller.actor(),
        Some(serde_json::json!({
            "rows": table.rows.len(), "valid": valid, "invalid": invalid,
        })),
    )
    .await?;
    format::json(Preview {
        columns: table.headers,
        rows: table.rows.len(),
        suggested_mapping: suggested,
        report,
        valid,
        invalid,
        likely_duplicates: likely,
        duplicates_partial,
    })
}

/// An import record.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "LeadImport")]
pub(crate) struct ImportRecord {
    #[schemars(with = "uuid::Uuid")]
    pid: String,
    created_by: Option<String>,
    source_note: String,
    obtained_on: crate::time::Date,
    /// `running`, `completed` or `undone`.
    status: String,
    created_at: crate::time::Timestamp,
    row_count: i32,
    invalid_count: i32,
    skipped_count: i32,
    /// Leads this import made.
    created_count: usize,
    undone_at: Option<crate::time::Timestamp>,
    /// Leads removed by the undo.
    undone_count: Option<i32>,
}

/// One `lead_imports` row as stored.
struct Stored {
    pid: Uuid,
    created_by: Option<String>,
    source_note: String,
    obtained_on: crate::time::Date,
    status: String,
    created_at: crate::time::Timestamp,
    row_count: i32,
    invalid_count: i32,
    skipped_count: i32,
    lead_pids: serde_json::Value,
    undone_at: Option<crate::time::Timestamp>,
    undone_count: Option<i32>,
}

impl From<Stored> for ImportRecord {
    fn from(row: Stored) -> Self {
        Self {
            pid: row.pid.to_string(),
            created_by: row.created_by,
            source_note: row.source_note,
            obtained_on: row.obtained_on,
            status: row.status,
            created_at: row.created_at,
            row_count: row.row_count,
            invalid_count: row.invalid_count,
            skipped_count: row.skipped_count,
            created_count: row.lead_pids.as_array().map_or(0, Vec::len),
            undone_at: row.undone_at,
            undone_count: row.undone_count,
        }
    }
}

async fn find_import(pool: &PgPool, pid: Uuid) -> Result<ImportRecord> {
    let row = sqlx::query_as!(
        Stored,
        "SELECT pid, created_by, source_note, obtained_on, status, created_at, row_count, \
         invalid_count, skipped_count, lead_pids, undone_at, undone_count \
         FROM lead_imports WHERE pid = $1",
        pid,
    )
    .fetch_optional(pool)
    .await?
    .ok_or(Error::NotFound)?;
    Ok(row.into())
}

/// Whether the import has not been undone, holding it until the transaction ends: an undo waits for
/// the batch being saved and then removes it too, and a batch that comes after an undo is not saved
/// (CRM-T427).
async fn still_running(conn: &mut PgConnection, import: Uuid) -> Result<bool> {
    let status = sqlx::query_scalar!(
        "SELECT status FROM lead_imports WHERE pid = $1 FOR UPDATE",
        import,
    )
    .fetch_one(conn)
    .await?;
    Ok(status == "running")
}

/// `POST /api/lead-imports` — save the valid rows as leads, in batches. An import undone while it runs
/// stops there and answers with its record, `undone`.
#[debug_handler]
async fn commit(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    headers: axum::http::HeaderMap,
    Json(payload): Json<CommitPayload>,
) -> Result<Response> {
    let today = super::organization::caller_today(crate::db::pool(&ctx), &headers).await?;
    let mut problems = Problems::new();
    problems.require_text("source_note", &payload.source_note);
    problems.cap_text("source_note", &payload.source_note);
    if payload.obtained_on > today {
        problems.push_field("obtained_on", "cannot be in the future");
    }
    problems.finish()?;
    let table = read(&payload.csv)?;
    let (reports, judged, _) = analyse(&ctx, &caller, &table, &payload.mapping).await?;
    let invalid = reports.iter().filter(|r| r.status == "invalid").count();
    let mut to_save = Vec::new();
    let mut skipped = 0_usize;
    for (report, row) in reports.iter().zip(judged) {
        let Some(row) = row else { continue };
        if payload.skip_likely_duplicates && !report.likely_duplicates.is_empty() {
            skipped = skipped.tally(1);
        } else {
            to_save.push(row);
        }
    }
    let import = Uuid::new_v4();
    let toi = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    let pool = db::pool(&ctx);
    sqlx::query!(
        "INSERT INTO lead_imports (pid, created_by, source_note, obtained_on, row_count, \
         invalid_count, skipped_count) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        import,
        caller.actor(),
        payload.source_note.trim(),
        payload.obtained_on,
        toi(table.rows.len()),
        toi(invalid),
        toi(skipped),
    )
    .execute(pool)
    .await?;
    let mut created = 0_usize;
    for batch in to_save.chunks(rules::BATCH) {
        let mut txn = pool.begin().await?;
        if !still_running(&mut txn, import).await? {
            break;
        }
        let mut made = Vec::with_capacity(batch.len());
        for row in batch {
            let (lead, _) = capture_lead(
                &mut txn,
                &NewLead {
                    source: "import",
                    campaign_pid: None,
                    contact_pid: None,
                    display_name: &row.name,
                    email: None,
                    email_domain: row.domain.clone(),
                },
                caller.actor(),
            )
            .await?;
            made.push(lead.pid.to_string());
        }
        sqlx::query!(
            "UPDATE lead_imports SET lead_pids = lead_pids || $2::jsonb WHERE pid = $1",
            import,
            serde_json::json!(made),
        )
        .execute(&mut *txn)
        .await?;
        txn.commit().await?;
        created = created.tally(made.len());
    }
    let mut txn = pool.begin().await?;
    let completed = sqlx::query!(
        "UPDATE lead_imports SET status = 'completed' WHERE pid = $1 AND status = 'running'",
        import,
    )
    .execute(&mut *txn)
    .await?
    .rows_affected()
        == 1;
    Audit::record_on(
        &mut txn,
        "lead_import",
        import,
        if completed {
            "lead_import_committed"
        } else {
            "lead_import_stopped"
        },
        caller.actor(),
        Some(serde_json::json!({
            "rows": table.rows.len(), "created": created, "invalid": invalid,
            "skipped": skipped, "source_note": payload.source_note.trim(),
            "obtained_on": payload.obtained_on,
        })),
    )
    .await?;
    txn.commit().await?;
    format::json(find_import(pool, import).await?)
}

/// `POST /api/lead-imports/{pid}/undo` response.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "LeadImportUndone")]
pub(crate) struct Undone {
    /// Leads removed.
    removed: usize,
    /// Leads kept because they have been worked since.
    kept: usize,
}

/// `POST /api/lead-imports/{pid}/undo` — remove the leads this import made that are still new
/// and have no activity, file, tag, link or custom field value of their own.
#[debug_handler]
async fn undo(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let existing = find_import(pool, pid).await?;
    if existing.status == "undone" {
        return Err(unprocessable("this import has already been undone"));
    }
    let mut txn = pool.begin().await?;
    // Lock the record so a second undo waits for the first.
    let locked = sqlx::query!(
        "SELECT lead_pids, status FROM lead_imports WHERE pid = $1 FOR UPDATE",
        pid,
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?;
    if locked.status == "undone" {
        return Err(unprocessable("this import has already been undone"));
    }
    let all: Vec<Uuid> = locked.lead_pids.as_array().map_or_default(|a| {
        a.iter()
            .filter_map(|v| v.as_str().and_then(|s| s.parse().ok()))
            .collect()
    });
    // Lock them first: a write on a lead holds it with FOR KEY SHARE, which the UPDATE's own lock
    // does not wait for, so without this a note written during the undo is kept on a lead the undo
    // removes (CRM-T411).
    sqlx::query_scalar!(
        "SELECT pid FROM leads WHERE pid = ANY($1) AND deleted_at IS NULL ORDER BY id FOR UPDATE",
        &all,
    )
    .fetch_all(&mut *txn)
    .await?;
    let removed = sqlx::query_scalar!(
        "UPDATE leads SET deleted_at = now() WHERE pid = ANY($1) AND deleted_at IS NULL \
         AND status = 'new' AND NOT EXISTS (SELECT 1 FROM activities a \
             WHERE a.subject_kind = 'lead' AND a.subject_pid = leads.pid \
               AND a.deleted_at IS NULL) \
         AND NOT EXISTS (SELECT 1 FROM attachments f \
             WHERE f.subject_kind = 'lead' AND f.subject_pid = leads.pid) \
         AND NOT EXISTS (SELECT 1 FROM taggings g \
             WHERE g.subject_kind = 'lead' AND g.subject_pid = leads.pid) \
         AND NOT EXISTS (SELECT 1 FROM external_links e \
             WHERE e.subject_kind = 'lead' AND e.subject_pid = leads.pid) \
         AND NOT EXISTS (SELECT 1 FROM custom_field_values v \
             WHERE v.subject_pid = leads.pid) \
         RETURNING pid",
        &all,
    )
    .fetch_all(&mut *txn)
    .await?;
    for lead in &removed {
        Audit::record_on(
            &mut txn,
            "lead",
            *lead,
            "import_undone",
            caller.actor(),
            None,
        )
        .await?;
    }
    let kept = all.len().checked_sub(removed.len()).or_overflow("kept")?;
    sqlx::query!(
        "UPDATE lead_imports SET status = 'undone', undone_at = now(), undone_count = $2 \
         WHERE pid = $1",
        pid,
        i32::try_from(removed.len()).unwrap_or(i32::MAX),
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "lead_import",
        pid,
        "lead_import_undone",
        caller.actor(),
        Some(serde_json::json!({ "removed": removed.len(), "kept": kept })),
    )
    .await?;
    txn.commit().await?;
    format::json(Undone {
        removed: removed.len(),
        kept,
    })
}

/// `GET /api/lead-imports` — import records, newest first.
#[debug_handler]
async fn list(State(ctx): State<AppContext>, uri: axum::http::Uri) -> Result<Response> {
    let page = Page::new(&uri, 100)?;
    let (limit, offset) = page.bounds();
    let rows = sqlx::query_as!(
        Stored,
        "SELECT pid, created_by, source_note, obtained_on, status, created_at, row_count, \
         invalid_count, skipped_count, lead_pids, undone_at, undone_count \
         FROM lead_imports ORDER BY id DESC LIMIT $1 OFFSET $2",
        limit,
        offset,
    )
    .fetch_all(db::pool(&ctx))
    .await?;
    let records: Vec<ImportRecord> = rows.into_iter().map(Into::into).collect();
    let (records, more) = page.split(records);
    page.respond(records, more)
}

/// `GET /api/lead-imports/{pid}`.
#[debug_handler]
async fn get_one(State(ctx): State<AppContext>, PidPath(pid): PidPath) -> Result<Response> {
    format::json(find_import(db::pool(&ctx), pid).await?)
}

/// The lead import routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/lead-imports", get(list))
        .add("/lead-imports", post(commit))
        .add("/lead-imports/preview", post(preview))
        .add("/lead-imports/{pid}", get(get_one))
        .add("/lead-imports/{pid}/undo", post(undo))
}
