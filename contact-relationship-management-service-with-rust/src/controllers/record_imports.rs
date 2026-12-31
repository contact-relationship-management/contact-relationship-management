//! Contact and account import from a CSV (CRM-R43): preview, commit in batches, undo.
//!
//! Like the lead import (CRM-R34) a preview saves nothing and a commit keeps the pid of every
//! record it makes so the import can be taken back. A contact or an account is a reference to the
//! person or organization service, so each row is looked up there first (the address of a contact
//! goes to the person service and is kept nowhere here). A new contact has no consent, and an
//! import starts no workflows.

use crate::arith::OrOverflow;
use crate::arith::Tally;
use std::collections::{HashMap, HashSet};

use axa::prelude::*;
use contact_relationship_management_matcher::Verdict;
use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use super::lead_imports::{Likeness, RowReport, advise};
use super::paging::Page;
use super::{PidPath, unprocessable};
use crate::auth::MaybeAuthUser;
use crate::clients;
use crate::db;
use crate::json::Json;
use crate::models::audit_logs::Model as Audit;
use crate::models::encrypted::EncryptedText;
use crate::rules::forms::domain_of;
use crate::rules::imports::{self as csv_rules, Row};
use crate::rules::record_imports::{
    self as rules, AccountMapping, AccountRow, ContactMapping, ContactRow,
};
use crate::streaming;
use crate::validation::Problems;

/// Existing accounts read at a time; every one is compared.
const ACCOUNT_PAGE: i64 = 5000;

/// Keep upstream work bounded and return answers in CSV order, even for duplicate references.
async fn resolve_batch(
    lookups: Vec<impl Future<Output = Result<String, String>>>,
) -> Vec<Result<String, String>> {
    stream::iter(lookups).buffered(8).collect().await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Contact,
    Account,
}

impl Kind {
    const fn word(self) -> &'static str {
        match self {
            Self::Contact => "contact",
            Self::Account => "account",
        }
    }
}

/// `POST /api/contact-imports/preview` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "ContactImportPreviewPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct ContactPreviewPayload {
    /// The file's text: a header row, then one contact per row.
    csv: String,
    /// Which column holds what; leave out to get the columns and a suggestion.
    mapping: Option<ContactMapping>,
}

/// `POST /api/account-imports/preview` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "AccountImportPreviewPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct AccountPreviewPayload {
    csv: String,
    mapping: Option<AccountMapping>,
}

/// `POST /api/contact-imports` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "ContactImportCommitPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct ContactCommitPayload {
    csv: String,
    mapping: ContactMapping,
    /// Where the list came from.
    source_note: String,
    /// The day the list was obtained.
    obtained_on: crate::time::Date,
    /// Leave out rows that look like someone already known.
    /// Defaults to false when omitted.
    #[serde(default)]
    #[schemars(transform = super::lead_imports::optional_skip_flag)]
    skip_likely_duplicates: bool,
}

/// `POST /api/account-imports` body.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "AccountImportCommitPayload")]
#[serde(deny_unknown_fields)]
pub(crate) struct AccountCommitPayload {
    csv: String,
    mapping: AccountMapping,
    source_note: String,
    obtained_on: crate::time::Date,
    /// Defaults to false when omitted.
    #[serde(default)]
    #[schemars(transform = super::lead_imports::optional_skip_flag)]
    skip_likely_duplicates: bool,
}

/// The preview of a contact import.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ContactImportPreview")]
pub(crate) struct ContactPreview {
    columns: Vec<String>,
    rows: usize,
    // Inline the complete response so it cannot replace the partial request mapping.
    #[schemars(schema_with = "ContactMapping::json_schema")]
    suggested_mapping: ContactMapping,
    /// Present when a mapping was given.
    report: Option<Vec<RowReport>>,
    valid: usize,
    invalid: usize,
    likely_duplicates: usize,
    /// The search for duplicates was limited, so a row with no advice may still match someone.
    duplicates_partial: bool,
}

/// The preview of an account import.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "AccountImportPreview")]
pub(crate) struct AccountPreview {
    columns: Vec<String>,
    rows: usize,
    // Inline the complete response so it cannot replace the partial request mapping.
    #[schemars(schema_with = "AccountMapping::json_schema")]
    suggested_mapping: AccountMapping,
    report: Option<Vec<RowReport>>,
    valid: usize,
    invalid: usize,
    likely_duplicates: usize,
    /// The search for duplicates was limited, so a row with no advice may still match someone.
    duplicates_partial: bool,
}

/// One import.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "RecordImport")]
pub(crate) struct ImportRecord {
    #[schemars(with = "uuid::Uuid")]
    pid: String,
    /// `contact` or `account`.
    kind: String,
    created_by: Option<String>,
    source_note: String,
    obtained_on: crate::time::Date,
    /// `running`, `completed` or `undone`.
    status: String,
    created_at: crate::time::Timestamp,
    row_count: i32,
    invalid_count: i32,
    /// Left out as likely duplicates, or because the person or organization was already here.
    skipped_count: i32,
    /// Rows the person or organization service could not answer for.
    failed_count: i32,
    /// Records this import made.
    created_count: usize,
    undone_at: Option<crate::time::Timestamp>,
    undone_count: Option<i32>,
}

/// One `record_imports` row as stored.
struct Stored {
    pid: Uuid,
    kind: String,
    created_by: Option<String>,
    source_note: String,
    obtained_on: crate::time::Date,
    status: String,
    created_at: crate::time::Timestamp,
    row_count: i32,
    invalid_count: i32,
    skipped_count: i32,
    failed_count: i32,
    created_pids: serde_json::Value,
    undone_at: Option<crate::time::Timestamp>,
    undone_count: Option<i32>,
}

impl From<Stored> for ImportRecord {
    fn from(row: Stored) -> Self {
        Self {
            pid: row.pid.to_string(),
            kind: row.kind,
            created_by: row.created_by,
            source_note: row.source_note,
            obtained_on: row.obtained_on,
            status: row.status,
            created_at: row.created_at,
            row_count: row.row_count,
            invalid_count: row.invalid_count,
            skipped_count: row.skipped_count,
            failed_count: row.failed_count,
            created_count: row.created_pids.as_array().map_or(0, Vec::len),
            undone_at: row.undone_at,
            undone_count: row.undone_count,
        }
    }
}

async fn find_import(pool: &PgPool, kind: Kind, pid: Uuid) -> Result<ImportRecord> {
    let row = sqlx::query_as!(
        Stored,
        "SELECT pid, kind, created_by, source_note, obtained_on, status, created_at, row_count, \
         invalid_count, skipped_count, failed_count, created_pids, undone_at, undone_count \
         FROM record_imports WHERE pid = $1 AND kind = $2",
        pid,
        kind.word(),
    )
    .fetch_optional(pool)
    .await?
    .ok_or(Error::NotFound)?;
    Ok(row.into())
}

fn read(csv: &str) -> Result<csv_rules::Table> {
    csv_rules::parse(csv).map_err(|m| unprocessable(&m))
}

fn invalid(row: usize, reason: String) -> RowReport {
    RowReport {
        row,
        status: "invalid",
        reason: Some(reason),
        name: None,
        likely_duplicates: Vec::new(),
    }
}

/// One lookup for the whole preview or batch. Inside a batch transaction
/// the key locks last until the contacts and their audits commit.
async fn registered_codes<'e>(
    db: impl sqlx::PgExecutor<'e>,
    codes: &[String],
) -> Result<HashSet<String>> {
    if codes.is_empty() {
        return Ok(HashSet::new());
    }
    Ok(sqlx::query_scalar!(
        "SELECT code FROM consent_jurisdictions WHERE code = ANY($1::text[]) ORDER BY code FOR KEY SHARE",
        codes,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .collect())
}

/// Judge the rows of a contact file, and find who each valid one looks like.
async fn analyse_contacts(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    table: &csv_rules::Table,
    mapping: &ContactMapping,
) -> Result<(Vec<RowReport>, Vec<Option<ContactRow>>, bool)> {
    if mapping.consent_jurisdiction.is_some() {
        super::marketing::require_jurisdiction_permission(caller, None)?;
    }
    let columns = rules::resolve_contact(mapping, &table.headers).map_err(|m| unprocessable(&m))?;
    let mut judged: Vec<std::result::Result<ContactRow, String>> = table
        .rows
        .iter()
        .map(|cells| rules::judge_contact(cells, &columns, table.headers.len()))
        .collect();
    let codes: Vec<_> = judged
        .iter()
        .flatten()
        .filter_map(|row| row.consent_jurisdiction.clone())
        .collect();
    let registered = registered_codes(db::pool(ctx), &codes).await?;
    for result in &mut judged {
        if let Ok(row) = result
            && let Some(code) = &row.consent_jurisdiction
            && !registered.contains(code)
        {
            *result = Err("unregistered consent jurisdiction code".to_string());
        }
    }
    // The matcher sees the name and the domain of the address, as for leads; the address itself
    // goes no further than the person service.
    let for_advice = judged
        .iter()
        .map(|j| {
            j.as_ref()
                .map(|r| Row {
                    name: r.name.clone(),
                    domain: domain_of(&r.email),
                    company: None,
                })
                .map_err(Clone::clone)
        })
        .collect();
    let (reports, _, partial) = advise(ctx, caller, for_advice).await?;
    Ok((
        reports,
        judged.into_iter().map(std::result::Result::ok).collect(),
        partial,
    ))
}

/// Judge the rows of an account file: duplicates are an existing account, or an earlier row, with
/// the same name.
async fn analyse_accounts(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    table: &csv_rules::Table,
    mapping: &AccountMapping,
) -> Result<(Vec<RowReport>, Vec<Option<AccountRow>>)> {
    let columns = rules::resolve_account(mapping, &table.headers).map_err(|m| unprocessable(&m))?;
    let judged: Vec<std::result::Result<AccountRow, String>> = table
        .rows
        .iter()
        .map(|cells| rules::judge_account(cells, &columns, table.headers.len()))
        .collect();
    let wanted: HashSet<String> = judged
        .iter()
        .flatten()
        .map(|r| rules::account_key(&r.name))
        .collect();
    let known = accounts_named(db::pool(ctx), caller, &wanted).await?;
    let mut earlier: HashMap<String, usize> = HashMap::new();
    let mut reports = Vec::with_capacity(table.rows.len());
    let mut rows = Vec::with_capacity(table.rows.len());
    for (offset, judgement) in judged.into_iter().enumerate() {
        let number = offset.tally(1);
        match judgement {
            Err(reason) => {
                reports.push(invalid(number, reason));
                rows.push(None);
            }
            Ok(row) => {
                let key = rules::account_key(&row.name);
                let mut likely = Vec::new();
                if let Some((pid, name)) = known.get(&key) {
                    likely.push(Likeness {
                        kind: "account",
                        pid: Some(*pid),
                        row: None,
                        name: name.clone(),
                        probability: 1.0,
                        verdict: Verdict::Match,
                    });
                }
                if let Some(first) = earlier.get(&key) {
                    likely.push(Likeness {
                        kind: "row",
                        pid: None,
                        row: Some(*first),
                        name: row.name.clone(),
                        probability: 1.0,
                        verdict: Verdict::Match,
                    });
                }
                earlier.entry(key).or_insert(number);
                reports.push(RowReport {
                    row: number,
                    status: "valid",
                    reason: None,
                    name: Some(row.name.clone()),
                    likely_duplicates: likely,
                });
                rows.push(Some(row));
            }
        }
    }
    Ok((reports, rows))
}

/// The live accounts whose name is one of `wanted` (as `account_key` gives it). Every account is
/// read, a page at a time, and only those named are kept (CRM-T331), of those the caller may read
/// (CRM-T403): a preview does not name an account its own read would refuse.
async fn accounts_named(
    pool: &PgPool,
    caller: &MaybeAuthUser,
    wanted: &HashSet<String>,
) -> Result<HashMap<String, (Uuid, String)>> {
    let mut known = HashMap::new();
    let mut after = 0_i32;
    while !wanted.is_empty() {
        let page = sqlx::query!(
            "SELECT id, pid, display_name, owner_ref, tier FROM accounts \
             WHERE deleted_at IS NULL AND id > $1 \
             ORDER BY id LIMIT $2",
            after,
            ACCOUNT_PAGE,
        )
        .fetch_all(pool)
        .await?;
        let Some(last) = page.last().map(|a| a.id) else {
            break;
        };
        after = last;
        for account in page {
            let key = rules::account_key(&account.display_name);
            if wanted.contains(&key)
                && crate::auth::may_read_account(
                    caller,
                    account.owner_ref.as_deref(),
                    &account.tier,
                )
            {
                known.insert(key, (account.pid, account.display_name));
            }
        }
    }
    Ok(known)
}

fn counts(report: Option<&Vec<RowReport>>) -> (usize, usize, usize) {
    report.map_or((0, 0, 0), |r| {
        (
            r.iter().filter(|x| x.status == "valid").count(),
            r.iter().filter(|x| x.status == "invalid").count(),
            r.iter().filter(|x| !x.likely_duplicates.is_empty()).count(),
        )
    })
}

async fn audit_preview(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    kind: Kind,
    rows: usize,
    counts: (usize, usize, usize),
) -> Result<()> {
    Audit::record_read_on(
        db::pool(ctx),
        "record_import",
        Uuid::nil(),
        &format!("{}_import_previewed", kind.word()),
        caller.actor(),
        Some(serde_json::json!({ "rows": rows, "valid": counts.0, "invalid": counts.1 })),
    )
    .await?;
    Ok(())
}

/// `POST /api/contact-imports/preview`.
#[debug_handler]
async fn preview_contacts(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<ContactPreviewPayload>,
) -> Result<Response> {
    let table = read(&payload.csv)?;
    let (report, duplicates_partial) = match &payload.mapping {
        Some(mapping) => {
            let (report, _, partial) = analyse_contacts(&ctx, &caller, &table, mapping).await?;
            (Some(report), partial)
        }
        None => (None, false),
    };
    let (valid, invalid, likely) = counts(report.as_ref());
    audit_preview(
        &ctx,
        &caller,
        Kind::Contact,
        table.rows.len(),
        (valid, invalid, likely),
    )
    .await?;
    format::json(ContactPreview {
        suggested_mapping: rules::suggest_contact(&table.headers),
        rows: table.rows.len(),
        columns: table.headers,
        report,
        valid,
        invalid,
        likely_duplicates: likely,
        duplicates_partial,
    })
}

/// `POST /api/account-imports/preview`.
#[debug_handler]
async fn preview_accounts(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    Json(payload): Json<AccountPreviewPayload>,
) -> Result<Response> {
    let table = read(&payload.csv)?;
    let report = match &payload.mapping {
        Some(mapping) => Some(analyse_accounts(&ctx, &caller, &table, mapping).await?.0),
        None => None,
    };
    let (valid, invalid, likely) = counts(report.as_ref());
    audit_preview(
        &ctx,
        &caller,
        Kind::Account,
        table.rows.len(),
        (valid, invalid, likely),
    )
    .await?;
    format::json(AccountPreview {
        suggested_mapping: rules::suggest_account(&table.headers),
        rows: table.rows.len(),
        columns: table.headers,
        report,
        valid,
        invalid,
        likely_duplicates: likely,
        // Every account is compared, so this search is never limited.
        duplicates_partial: false,
    })
}

/// What a commit needs checked before it starts.
fn check_commit(
    source_note: &str,
    obtained_on: crate::time::Date,
    today: crate::time::Date,
) -> Result<()> {
    let mut problems = Problems::new();
    problems.require_text("source_note", source_note);
    problems.cap_text("source_note", source_note);
    if obtained_on > today {
        problems.push_field("obtained_on", "cannot be in the future");
    }
    problems.finish()
}

/// Write the import record first, so that an import that stops half way can be undone.
async fn open_import(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    kind: Kind,
    source_note: &str,
    obtained_on: crate::time::Date,
    counts: (usize, usize, usize),
) -> Result<Uuid> {
    let import = Uuid::new_v4();
    let toi = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    sqlx::query!(
        "INSERT INTO record_imports (pid, kind, created_by, source_note, obtained_on, \
         row_count, invalid_count, skipped_count) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        import,
        kind.word(),
        caller.actor(),
        source_note.trim(),
        obtained_on,
        toi(counts.0),
        toi(counts.1),
        toi(counts.2),
    )
    .execute(db::pool(ctx))
    .await?;
    Ok(import)
}

/// Whether the import has not been undone, holding it until the transaction ends: an undo waits for
/// the batch being saved and then removes it too, and a batch that comes after an undo is not saved
/// (CRM-T427).
async fn still_running(conn: &mut PgConnection, import: Uuid) -> Result<bool> {
    let status = sqlx::query_scalar!(
        "SELECT status FROM record_imports WHERE pid = $1 FOR UPDATE",
        import,
    )
    .fetch_one(conn)
    .await?;
    Ok(status == "running")
}

/// Mark the import completed, unless it was undone while it ran, and audit how it ended.
async fn close_import(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    kind: Kind,
    import: Uuid,
    totals: (usize, usize, usize, usize),
    note: (&str, crate::time::Date),
) -> Result<()> {
    let (rows, created, skipped_more, failed) = totals;
    let toi = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    let mut txn = db::pool(ctx).begin().await?;
    let status = sqlx::query_scalar!(
        "UPDATE record_imports SET \
         status = CASE WHEN status = 'running' THEN 'completed' ELSE status END, \
         failed_count = $2, skipped_count = skipped_count + $3 WHERE pid = $1 RETURNING status",
        import,
        toi(failed),
        toi(skipped_more),
    )
    .fetch_one(&mut *txn)
    .await?;
    let ended = if status == "completed" {
        "committed"
    } else {
        "stopped"
    };
    Audit::record_on(
        &mut txn,
        "record_import",
        import,
        &format!("{}_import_{ended}", kind.word()),
        caller.actor(),
        Some(serde_json::json!({
            "rows": rows, "created": created, "skipped_existing": skipped_more,
            "failed": failed, "source_note": note.0.trim(), "obtained_on": note.1,
        })),
    )
    .await?;
    txn.commit().await?;
    Ok(())
}

/// Save one imported contact: no consent, no workflow; audited and announced like any new contact.
async fn insert_contact(
    txn: &mut PgConnection,
    caller: &MaybeAuthUser,
    import: Uuid,
    row: &ContactRow,
    urn: String,
) -> Result<String> {
    // `preferred_channel` is sealed: binding `EncryptedText` seals it (CRM-T41).
    let pid = Uuid::new_v4();
    sqlx::query!(
        "INSERT INTO contacts (pid, person_ref, display_name, status, job_title, given_name, \
         family_name, preferred_channel, marketing_consent, consent_jurisdiction) \
         VALUES ($1, $2, $3, 'active', $4, $5, $6, $7, 'never', $8)",
        pid,
        urn,
        row.name,
        row.job_title,
        row.given_name,
        row.family_name,
        EncryptedText::from("email") as _,
        row.consent_jurisdiction,
    )
    .execute(&mut *txn)
    .await?;
    let snapshot = if row.consent_jurisdiction.is_some() {
        serde_json::json!({"import": import, "fields": ["consent_jurisdiction"]})
    } else {
        serde_json::json!({"import": import})
    };
    created_event(txn, caller, "contact", pid, &row.name, snapshot).await?;
    Ok(pid.to_string())
}

/// Save one imported account.
async fn insert_account(
    txn: &mut PgConnection,
    caller: &MaybeAuthUser,
    import: Uuid,
    row: &AccountRow,
    urn: String,
) -> Result<String> {
    let pid = Uuid::new_v4();
    sqlx::query!(
        "INSERT INTO accounts (pid, organization_ref, display_name, tier, industry) \
         VALUES ($1, $2, $3, $4, $5)",
        pid,
        urn,
        row.name,
        row.tier,
        row.industry,
    )
    .execute(&mut *txn)
    .await?;
    created_event(
        txn,
        caller,
        "account",
        pid,
        &row.name,
        serde_json::json!({"import": import}),
    )
    .await?;
    Ok(pid.to_string())
}

/// The audit row and the event for a record an import made.
async fn created_event(
    txn: &mut PgConnection,
    caller: &MaybeAuthUser,
    entity: &str,
    pid: Uuid,
    name: &str,
    snapshot: serde_json::Value,
) -> Result<()> {
    Audit::record_on(txn, entity, pid, "created", caller.actor(), Some(snapshot)).await?;
    streaming::emit_in(
        txn,
        entity,
        "created",
        &pid.to_string(),
        name,
        caller.actor(),
        None,
    )
    .await?;
    Ok(())
}

/// The valid rows to save, and how many were left out as likely duplicates.
fn select_rows<T>(
    reports: &[RowReport],
    judged: Vec<Option<T>>,
    skip_likely_duplicates: bool,
) -> (Vec<T>, usize) {
    let mut keep = Vec::new();
    let mut skipped = 0;
    for (report, row) in reports.iter().zip(judged) {
        let Some(row) = row else { continue };
        if skip_likely_duplicates && !report.likely_duplicates.is_empty() {
            skipped = skipped.tally(1);
        } else {
            keep.push(row);
        }
    }
    (keep, skipped)
}

/// `POST /api/contact-imports`. An import undone while it runs stops there and answers with its
/// record, `undone`.
#[debug_handler]
async fn commit_contacts(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    headers: axum::http::HeaderMap,
    Json(payload): Json<ContactCommitPayload>,
) -> Result<Response> {
    let today = super::organization::caller_today(crate::db::pool(&ctx), &headers).await?;
    check_commit(&payload.source_note, payload.obtained_on, today)?;
    let table = read(&payload.csv)?;
    let (reports, judged, _) = analyse_contacts(&ctx, &caller, &table, &payload.mapping).await?;
    let invalid = reports.iter().filter(|r| r.status == "invalid").count();
    let (to_save, skipped) = select_rows(&reports, judged, payload.skip_likely_duplicates);
    let import = open_import(
        &ctx,
        &caller,
        Kind::Contact,
        &payload.source_note,
        payload.obtained_on,
        (table.rows.len(), invalid, skipped),
    )
    .await?;
    let (mut created, mut existing, mut failed) = (0_usize, 0_usize, 0_usize);
    for batch in to_save.chunks(rules::BATCH) {
        let answers = resolve_batch(
            batch
                .iter()
                .map(|row| clients::resolve_person(&row.name, &row.email))
                .collect(),
        )
        .await;
        let mut resolved = Vec::with_capacity(batch.len());
        for (row, answer) in batch.iter().zip(answers) {
            match answer {
                Ok(urn) => resolved.push((row, urn)),
                Err(why) => {
                    tracing::warn!(%why, "contact import: person lookup failed");
                    failed = failed.tally(1);
                }
            }
        }
        let mut txn = db::pool(&ctx).begin().await?;
        if !still_running(&mut txn, import).await? {
            break;
        }
        let codes: Vec<_> = resolved
            .iter()
            .filter_map(|(row, _)| row.consent_jurisdiction.clone())
            .collect();
        let registered = registered_codes(&mut *txn, &codes).await?;
        // Before the first audit row of the batch, and all at once: see `lock_person_refs`.
        let urns: Vec<&str> = resolved.iter().map(|(_, urn)| urn.as_str()).collect();
        crate::models::rows::lock_person_refs(&mut txn, &urns).await?;
        let mut made = Vec::new();
        for (row, urn) in resolved {
            let held = sqlx::query_scalar!(
                "SELECT EXISTS (SELECT 1 FROM contacts WHERE deleted_at IS NULL AND person_ref = $1) \
                 AS \"held!\"",
                urn,
            )
            .fetch_one(&mut *txn)
            .await?;
            if held {
                existing = existing.tally(1);
                continue;
            }
            if row
                .consent_jurisdiction
                .as_ref()
                .is_some_and(|code| !registered.contains(code))
            {
                failed = failed.tally(1);
                continue;
            }
            made.push(insert_contact(&mut txn, &caller, import, row, urn).await?);
        }
        created = created.tally(made.len());
        sqlx::query!(
            "UPDATE record_imports SET created_pids = created_pids || $2::jsonb WHERE pid = $1",
            import,
            serde_json::json!(made),
        )
        .execute(&mut *txn)
        .await?;
        txn.commit().await?;
    }
    close_import(
        &ctx,
        &caller,
        Kind::Contact,
        import,
        (table.rows.len(), created, existing, failed),
        (&payload.source_note, payload.obtained_on),
    )
    .await?;
    format::json(find_import(db::pool(&ctx), Kind::Contact, import).await?)
}

/// `POST /api/account-imports`; undone while it runs, it stops as a contact import does.
#[debug_handler]
async fn commit_accounts(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    headers: axum::http::HeaderMap,
    Json(payload): Json<AccountCommitPayload>,
) -> Result<Response> {
    let today = super::organization::caller_today(crate::db::pool(&ctx), &headers).await?;
    check_commit(&payload.source_note, payload.obtained_on, today)?;
    let table = read(&payload.csv)?;
    let (reports, judged) = analyse_accounts(&ctx, &caller, &table, &payload.mapping).await?;
    let invalid = reports.iter().filter(|r| r.status == "invalid").count();
    let (to_save, skipped) = select_rows(&reports, judged, payload.skip_likely_duplicates);
    let import = open_import(
        &ctx,
        &caller,
        Kind::Account,
        &payload.source_note,
        payload.obtained_on,
        (table.rows.len(), invalid, skipped),
    )
    .await?;
    let (mut created, mut existing, mut failed) = (0_usize, 0_usize, 0_usize);
    for batch in to_save.chunks(rules::BATCH) {
        let answers = resolve_batch(
            batch
                .iter()
                .map(|row| async move {
                    match &row.organization_ref {
                        Some(urn) => Ok(urn.clone()),
                        None => clients::resolve_organization(&row.name).await,
                    }
                })
                .collect(),
        )
        .await;
        let mut resolved = Vec::with_capacity(batch.len());
        for (row, answer) in batch.iter().zip(answers) {
            match answer {
                Ok(urn) => resolved.push((row, urn)),
                Err(why) => {
                    tracing::warn!(%why, "account import: organization lookup failed");
                    failed = failed.tally(1);
                }
            }
        }
        let mut txn = db::pool(&ctx).begin().await?;
        if !still_running(&mut txn, import).await? {
            break;
        }
        let mut made = Vec::new();
        for (row, urn) in resolved {
            let held = sqlx::query_scalar!(
                "SELECT EXISTS (SELECT 1 FROM accounts WHERE deleted_at IS NULL AND organization_ref = $1) \
                 AS \"held!\"",
                urn,
            )
            .fetch_one(&mut *txn)
            .await?;
            if held {
                existing = existing.tally(1);
                continue;
            }
            made.push(insert_account(&mut txn, &caller, import, row, urn).await?);
        }
        created = created.tally(made.len());
        sqlx::query!(
            "UPDATE record_imports SET created_pids = created_pids || $2::jsonb WHERE pid = $1",
            import,
            serde_json::json!(made),
        )
        .execute(&mut *txn)
        .await?;
        txn.commit().await?;
    }
    close_import(
        &ctx,
        &caller,
        Kind::Account,
        import,
        (table.rows.len(), created, existing, failed),
        (&payload.source_note, payload.obtained_on),
    )
    .await?;
    format::json(find_import(db::pool(&ctx), Kind::Account, import).await?)
}

/// `POST .../undo` response.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "RecordImportUndone")]
pub(crate) struct Undone {
    /// Records removed.
    removed: usize,
    /// Records kept because they have been used since.
    kept: usize,
}

/// Soft-delete the records of `all` that nobody has used since the import, returning their pids.
/// A contact that has been used has history, a consent decision, or something that refers to it;
/// an account, contacts, deals, tickets, partners, members, activities or fields.
async fn remove_unused(conn: &mut PgConnection, kind: Kind, all: &[Uuid]) -> Result<Vec<Uuid>> {
    // One checked statement per table, in place of a table name written into the SQL.
    Ok(match kind {
        Kind::Contact => {
            // Lock them first, as erasure does: a write that names a contact holds it with
            // FOR KEY SHARE (CRM-T409), which the UPDATE's own lock does not wait for, so without
            // this a note written during the undo is kept on a contact the undo removes.
            sqlx::query_scalar!(
                "SELECT pid FROM contacts WHERE pid = ANY($1) AND deleted_at IS NULL \
                 ORDER BY id FOR UPDATE",
                all,
            )
            .fetch_all(&mut *conn)
            .await?;
            sqlx::query_scalar!(
                "UPDATE contacts SET deleted_at = now() WHERE pid = ANY($1) AND deleted_at IS NULL \
                 AND NOT (marketing_consent <> 'never' \
                 OR merged_into_pid IS NOT NULL \
                 OR EXISTS (SELECT 1 FROM contacts m WHERE m.merged_into_pid = contacts.pid) \
                 OR EXISTS (SELECT 1 FROM activities a WHERE a.subject_kind = 'contact' \
                   AND a.subject_pid = contacts.pid AND a.deleted_at IS NULL) \
                 OR EXISTS (SELECT 1 FROM deals d WHERE d.primary_contact_pid = contacts.pid \
                   AND d.deleted_at IS NULL) \
                 OR EXISTS (SELECT 1 FROM tickets t WHERE t.contact_pid = contacts.pid \
                   AND t.deleted_at IS NULL) \
                 OR EXISTS (SELECT 1 FROM leads l WHERE l.contact_pid = contacts.pid \
                   AND l.deleted_at IS NULL) \
                 OR EXISTS (SELECT 1 FROM nurture_enrollments n WHERE n.contact_pid = contacts.pid) \
                 OR EXISTS (SELECT 1 FROM consent_events c WHERE c.contact_pid = contacts.pid) \
                 OR EXISTS (SELECT 1 FROM taggings r WHERE r.subject_kind = 'contact' AND r.subject_pid = contacts.pid) \
                 OR EXISTS (SELECT 1 FROM external_links r WHERE r.subject_kind = 'contact' AND r.subject_pid = contacts.pid) \
                 OR EXISTS (SELECT 1 FROM working_group_members m WHERE m.contact_pid = contacts.pid) \
                 OR EXISTS (SELECT 1 FROM attachments x WHERE x.subject_pid = contacts.pid) \
                 OR EXISTS (SELECT 1 FROM custom_field_values v WHERE v.subject_pid = contacts.pid)) \
                 RETURNING pid",
                all,
            )
            .fetch_all(conn)
            .await?
        }
        Kind::Account => {
            // Lock them first, for the same reason: a write naming an account holds it with
            // FOR KEY SHARE (CRM-T410).
            sqlx::query_scalar!(
                "SELECT pid FROM accounts WHERE pid = ANY($1) AND deleted_at IS NULL \
                 ORDER BY id FOR UPDATE",
                all,
            )
            .fetch_all(&mut *conn)
            .await?;
            sqlx::query_scalar!(
                "UPDATE accounts SET deleted_at = now() WHERE pid = ANY($1) AND deleted_at IS NULL \
                 AND NOT (EXISTS (SELECT 1 FROM contacts c WHERE c.account_pid = accounts.pid \
                   AND c.deleted_at IS NULL) \
                 OR EXISTS (SELECT 1 FROM deals d WHERE d.account_pid = accounts.pid \
                   AND d.deleted_at IS NULL) \
                 OR EXISTS (SELECT 1 FROM tickets t WHERE t.account_pid = accounts.pid \
                   AND t.deleted_at IS NULL) \
                 OR EXISTS (SELECT 1 FROM partnerships p WHERE p.account_pid = accounts.pid) \
                 OR EXISTS (SELECT 1 FROM memberships m WHERE m.account_pid = accounts.pid) \
                 OR EXISTS (SELECT 1 FROM activities a WHERE a.subject_kind = 'account' \
                   AND a.subject_pid = accounts.pid AND a.deleted_at IS NULL) \
                 OR EXISTS (SELECT 1 FROM taggings r WHERE r.subject_kind = 'account' AND r.subject_pid = accounts.pid) \
                 OR EXISTS (SELECT 1 FROM external_links r WHERE r.subject_kind = 'account' AND r.subject_pid = accounts.pid) \
                 OR EXISTS (SELECT 1 FROM attachments x WHERE x.subject_pid = accounts.pid) \
                 OR EXISTS (SELECT 1 FROM custom_field_values v WHERE v.subject_pid = accounts.pid)) \
                 RETURNING pid",
                all,
            )
            .fetch_all(conn)
            .await?
        }
    })
}

async fn undo_import(
    ctx: &AppContext,
    caller: &MaybeAuthUser,
    kind: Kind,
    pid: Uuid,
) -> Result<Response> {
    let pool = db::pool(ctx);
    if find_import(pool, kind, pid).await?.status == "undone" {
        return Err(unprocessable("this import has already been undone"));
    }
    let mut txn = pool.begin().await?;
    // Lock the record so a second undo waits for the first.
    let locked = sqlx::query!(
        "SELECT created_pids, status FROM record_imports WHERE pid = $1 FOR UPDATE",
        pid,
    )
    .fetch_optional(&mut *txn)
    .await?
    .ok_or(Error::NotFound)?;
    if locked.status == "undone" {
        return Err(unprocessable("this import has already been undone"));
    }
    let all: Vec<Uuid> = locked.created_pids.as_array().map_or_default(|a| {
        a.iter()
            .filter_map(|v| v.as_str().and_then(|s| s.parse().ok()))
            .collect()
    });
    let removed = remove_unused(&mut txn, kind, &all).await?;
    for record in &removed {
        Audit::record_on(
            &mut txn,
            kind.word(),
            *record,
            "import_undone",
            caller.actor(),
            None,
        )
        .await?;
    }
    let kept = all.len().checked_sub(removed.len()).or_overflow("kept")?;
    sqlx::query!(
        "UPDATE record_imports SET status = 'undone', undone_at = now(), undone_count = $2 \
         WHERE pid = $1",
        pid,
        i32::try_from(removed.len()).unwrap_or(i32::MAX),
    )
    .execute(&mut *txn)
    .await?;
    Audit::record_on(
        &mut txn,
        "record_import",
        pid,
        &format!("{}_import_undone", kind.word()),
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

async fn list_imports(ctx: &AppContext, kind: Kind, uri: &axum::http::Uri) -> Result<Response> {
    let page = Page::new(uri, 100)?;
    let (limit, offset) = page.bounds();
    let rows = sqlx::query_as!(
        Stored,
        "SELECT pid, kind, created_by, source_note, obtained_on, status, created_at, row_count, \
         invalid_count, skipped_count, failed_count, created_pids, undone_at, undone_count \
         FROM record_imports WHERE kind = $1 ORDER BY id DESC LIMIT $2 OFFSET $3",
        kind.word(),
        limit,
        offset,
    )
    .fetch_all(db::pool(ctx))
    .await?;
    let records: Vec<ImportRecord> = rows.into_iter().map(Into::into).collect();
    let (records, more) = page.split(records);
    page.respond(records, more)
}

macro_rules! kind_routes {
    ($list:ident, $one:ident, $undo:ident, $kind:expr) => {
        #[debug_handler]
        async fn $list(State(ctx): State<AppContext>, uri: axum::http::Uri) -> Result<Response> {
            list_imports(&ctx, $kind, &uri).await
        }

        #[debug_handler]
        async fn $one(State(ctx): State<AppContext>, PidPath(pid): PidPath) -> Result<Response> {
            format::json(find_import(db::pool(&ctx), $kind, pid).await?)
        }

        #[debug_handler]
        async fn $undo(
            State(ctx): State<AppContext>,
            caller: MaybeAuthUser,
            PidPath(pid): PidPath,
        ) -> Result<Response> {
            undo_import(&ctx, &caller, $kind, pid).await
        }
    };
}

kind_routes!(list_contacts, one_contact, undo_contacts, Kind::Contact);
kind_routes!(list_accounts, one_account, undo_accounts, Kind::Account);

/// The contact and account import routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/contact-imports", get(list_contacts))
        .add("/contact-imports", post(commit_contacts))
        .add("/contact-imports/preview", post(preview_contacts))
        .add("/contact-imports/{pid}", get(one_contact))
        .add("/contact-imports/{pid}/undo", post(undo_contacts))
        .add("/account-imports", get(list_accounts))
        .add("/account-imports", post(commit_accounts))
        .add("/account-imports/preview", post(preview_accounts))
        .add("/account-imports/{pid}", get(one_account))
        .add("/account-imports/{pid}/undo", post(undo_accounts))
}
