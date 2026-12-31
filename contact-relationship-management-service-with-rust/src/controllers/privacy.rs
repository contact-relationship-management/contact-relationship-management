//! Subject rights & retention (CRM-R20 / CRM-D14): the subject-access
//! export, erasure-as-anonymisation, and the retention report + sweep.
//! Erasure and the sweep are destructive-classified POSTs (`/erase`,
//! `/sweep` — `access=admin` under enforcement, via
//! [`crate::auth::DESTRUCTIVE_POST_SUFFIXES`]). CRM covers its own
//! store only: what the upstream person/organization/worker services
//! hold is the deployment's coordination duty, stated in the payloads.
//!
//! On `sqlx` since CRM-T213 (CRM-D24). The retention report and sweep run one statement per table
//! of [`rules::SOFT_DELETED_TABLES`] and per log rule, built from those lists at run time so the
//! census and the sweep share one list: every name comes from them, every number is a clamped
//! integer, and they are reviewed by hand. Every other statement is checked and binds its values.

use crate::arith::OrOverflow;
use crate::arith::Tally;
use crate::controllers::PidPath;
use crate::db;
use axa::prelude::*;
use serde::Serialize;
use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use super::{record_rejection, unprocessable};
use crate::auth::{self, MaybeAuthUser};
use crate::models::_entities::{
    activities, consent_events, contacts, deals, email_deliveries, external_links, leads,
    nurture_enrollments, tickets,
};
use crate::models::audit_logs::Model as Audit;
use crate::models::rows;
use crate::rules::privacy as rules;

/// The tombstone URN an erased contact's `person_ref` becomes: a
/// syntactically valid `EntityRef` that resolves to no one.
pub(crate) const TOMBSTONE_PERSON: &str = "person:00000000-0000-0000-0000-000000000000";

/// The scrub placeholder for erased free text and names.
const ERASED: &str = "[erased]";

/// Ticket statuses that count as a **live** engagement, blocking
/// erasure (`rules::lifecycle::TICKET`: only these two are non-terminal).
const OPEN_TICKET_STATUSES: [&str; 2] = ["open", "pending"];

/// `GET /api/contacts/{pid}/subject-access`: everything CRM holds keyed to the contact.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct SubjectAccessExport {
    as_of: crate::time::Timestamp,
    contact: contacts::Model,
    consent_history: Vec<consent_events::Model>,
    /// Where the contact stands on each purpose now.
    consent_purposes: Vec<crate::consents::PurposeState>,
    activities: Vec<activities::Model>,
    leads: Vec<leads::Model>,
    deals_as_primary_contact: Vec<deals::Model>,
    tickets: Vec<tickets::Model>,
    /// Each handover of the contact's tickets, with its reason (CRM-T317).
    ticket_movements: Vec<crate::models::ticket_movements::ContactMovement>,
    /// Each resolution a reopen undid on the contact's tickets (CRM-T317).
    ticket_reopenings: Vec<crate::models::ticket_movements::ContactReopening>,
    nurture_enrollments: Vec<nurture_enrollments::Model>,
    email_deliveries: Vec<email_deliveries::Model>,
    external_links: Vec<external_links::Model>,
    /// The custom fields set on the contact and on contacts merged into it (CRM-R41).
    #[schemars(with = "Vec<serde_json::Value>")]
    custom_fields: Vec<serde_json::Value>,
    /// The files attached to the contact, to contacts merged into it and to its leads: their names,
    /// types, sizes and digests (CRM-R42). The files themselves are fetched one by one.
    attachments: Vec<super::attachments::AttachmentView>,
    /// The names of the tags on the contact, on contacts merged into it and on its leads (CRM-R47).
    tags: Vec<String>,
    #[serde(flatten)]
    across_merges: AcrossMerges,
    /// What the export does not cover, and where to ask for it.
    exclusions: [&'static str; 4],
}

/// What the contact, or a contact merged into it, is still named by (CRM-T382): the places the
/// erasure deletes from that a merge does not move to the survivor.
#[derive(Debug, Serialize, schemars::JsonSchema)]
struct AcrossMerges {
    /// The records of the contacts merged into this one, through any number of merges. One merged
    /// longer ago than the retention horizon has no name or person reference any more.
    merged_contacts: Vec<contacts::Model>,
    /// The employments the worker service told the CRM of (CRM-R92): the organization and the date.
    employments: Vec<crate::models::employments::Employment>,
    /// The last hire or leave the worker service told the CRM of, by organization, kept to put
    /// its events in order (CRM-R93).
    employment_last_events: Vec<crate::models::employments::LastEvent>,
    form_submissions: Vec<FormSubmission>,
    /// The working groups naming the contact, by name.
    working_groups: Vec<String>,
    /// Why mail to the contact's mailbox is stopped.
    email_suppressions: Vec<Suppression>,
    /// Alerts to the organization's users about the contact.
    notifications: Vec<NotificationAbout>,
    /// Automated actions run on the contact.
    workflow_runs: Vec<WorkflowRunAbout>,
    /// Where the contact, and each contact merged into it, stands on every purpose and channel
    /// that has a recorded state. Marketing by email is on the contact itself.
    consent_states: Vec<ConsentStateHeld>,
    /// The engagement exercises the contact was invited to, and what was recorded of each.
    engagement_exercises: Vec<ExerciseTaken>,
    /// Why a possible duplicate of the contact was put off.
    duplicate_deferrals: Vec<Deferral>,
    /// The theme given to each of the contact's tickets, and the action noted on it.
    ticket_themes: Vec<TicketThemeHeld>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct ConsentStateHeld {
    contact_pid: Uuid,
    purpose: String,
    channel: String,
    state: String,
    changed_at: crate::time::Timestamp,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct ExerciseTaken {
    title: String,
    purpose: String,
    outcome: String,
    invited_on: Option<String>,
    responded_on: Option<String>,
    recorded_at: crate::time::Timestamp,
}

/// The other contact of the pair is another person, and is not named.
#[derive(Debug, Serialize, schemars::JsonSchema)]
struct Deferral {
    reason: String,
    deferred_until: Option<String>,
    deferred_at: crate::time::Timestamp,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct TicketThemeHeld {
    ticket_pid: Uuid,
    theme: String,
    action: Option<String>,
    closed_on: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct FormSubmission {
    created_at: crate::time::Timestamp,
    form: String,
    purpose: String,
    confirmation_sent_at: Option<crate::time::Timestamp>,
    confirmed_at: Option<crate::time::Timestamp>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct Suppression {
    created_at: crate::time::Timestamp,
    reason: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct NotificationAbout {
    created_at: crate::time::Timestamp,
    kind: String,
    recipient_ref: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct WorkflowRunAbout {
    created_at: crate::time::Timestamp,
    workflow_name: String,
    trigger: String,
    outcome: String,
    reason: String,
}

/// The contact's pid and that of every contact merged into it, through any number of merges: by the
/// merged contact's own row, and by the merge ledger where a sweep made before CRM-T427 deleted it.
async fn merge_chain(conn: &mut PgConnection, contact: Uuid) -> Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        "WITH RECURSIVE link (pid, into_pid) AS (\
           SELECT pid, merged_into_pid FROM contacts WHERE merged_into_pid IS NOT NULL \
           /* deleted_at set or not: a merged duplicate is the subject's */ \
           UNION ALL SELECT merged_pid, survivor_pid FROM contact_merges WHERE unmerged_at IS NULL), \
         chain (pid) AS (\
           SELECT $1::uuid UNION SELECT link.pid FROM link JOIN chain ON link.into_pid = chain.pid) \
         SELECT pid AS \"pid!\" FROM chain",
        contact,
    )
    .fetch_all(conn)
    .await?)
}

/// The person references the merge ledger keeps for the merged contacts among `chain`: a contact's
/// own row loses its reference when the sweep scrubs it.
async fn merged_person_refs(conn: &mut PgConnection, chain: &[Uuid]) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar!(
        "SELECT DISTINCT merged_person_ref FROM contact_merges WHERE merged_pid = ANY($1)",
        chain,
    )
    .fetch_all(conn)
    .await?)
}

/// Write an erased, deleted row, merged into `into`, for each of `pids` whose contact row a sweep
/// made before CRM-T427 deleted, so that the statements that look a merged contact up by its row find
/// what is still kept on it.
async fn stand_in(conn: &mut PgConnection, pids: &[Uuid], into: Option<Uuid>) -> Result<()> {
    sqlx::query!(
        "INSERT INTO contacts (pid, person_ref, display_name, status, preferred_channel, \
         marketing_consent, deleted_at, merged_into_pid) \
         SELECT missing.pid, $2, $3, 'active', $3, 'withdrawn', now(), $4 \
         FROM unnest($1::uuid[]) AS missing (pid) ON CONFLICT (pid) DO NOTHING",
        pids,
        TOMBSTONE_PERSON,
        ERASED,
        into,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Where each contact of `chain` stands on every purpose and channel with a recorded state.
async fn consent_states(conn: &mut PgConnection, chain: &[Uuid]) -> Result<Vec<ConsentStateHeld>> {
    Ok(sqlx::query_as!(
        ConsentStateHeld,
        "SELECT contact_pid, purpose, channel, state, changed_at FROM contact_consents \
         WHERE contact_pid = ANY($1) ORDER BY contact_pid, channel, purpose",
        chain,
    )
    .fetch_all(conn)
    .await?)
}

/// The engagement exercises the contacts of `chain` were invited to.
async fn exercises_taken(conn: &mut PgConnection, chain: &[Uuid]) -> Result<Vec<ExerciseTaken>> {
    Ok(sqlx::query_as!(
        ExerciseTaken,
        "SELECT e.title, e.purpose, p.outcome, p.invited_on::text AS invited_on, \
         p.responded_on::text AS responded_on, p.recorded_at \
         FROM engagement_exercise_participants p JOIN engagement_exercises e \
         ON e.pid = p.exercise_pid WHERE p.contact_pid = ANY($1) ORDER BY p.recorded_at, e.pid",
        chain,
    )
    .fetch_all(conn)
    .await?)
}

/// Why a possible duplicate of a contact of `chain` was put off.
async fn deferrals_of(conn: &mut PgConnection, chain: &[Uuid]) -> Result<Vec<Deferral>> {
    Ok(sqlx::query_as!(
        Deferral,
        "SELECT reason, deferred_until::text AS deferred_until, deferred_at \
         FROM duplicate_deferrals WHERE contact_a_pid = ANY($1) OR contact_b_pid = ANY($1) \
         ORDER BY deferred_at",
        chain,
    )
    .fetch_all(conn)
    .await?)
}

/// The themes of the tickets of the contacts of `chain`, with their actions opened.
async fn ticket_themes_of(conn: &mut PgConnection, chain: &[Uuid]) -> Result<Vec<TicketThemeHeld>> {
    let mut themes = sqlx::query_as!(
        TicketThemeHeld,
        "SELECT a.ticket_pid, h.label AS theme, a.action, a.closed_on::text AS closed_on \
         FROM ticket_theme_assignments a JOIN ticket_themes h ON h.key = a.theme_key \
         JOIN tickets t ON t.pid = a.ticket_pid WHERE t.contact_pid = ANY($1) \
         /* deleted_at set or not: a deleted ticket is still the subject's */ ORDER BY t.id",
        chain,
    )
    .fetch_all(conn)
    .await?;
    for theme in &mut themes {
        theme.action = theme
            .action
            .as_deref()
            .map(crate::crypto::open)
            .transpose()
            .map_err(|e| Error::string(&e.to_string()))?;
    }
    Ok(themes)
}

async fn across_merges(
    conn: &mut PgConnection,
    contact: Uuid,
    chain: &[Uuid],
) -> Result<AcrossMerges> {
    let merged_contacts = sqlx::query_as!(
        contacts::Model,
        "SELECT created_at, updated_at, id, pid, person_ref, account_pid, owner_ref, display_name, \
         status, job_title, preferred_channel, marketing_consent, consent_changed_at AS \
         \"consent_changed_at: crate::models::DateTimeWithTimeZone\", deleted_at AS \"deleted_at: \
         crate::models::DateTimeWithTimeZone\", stakeholder_role, influence, interest, \
         merged_into_pid, family_name, given_name, consent_jurisdiction FROM contacts \
         WHERE pid = ANY($1) AND pid <> $2 /* deleted_at set or not: merged duplicates */ ORDER BY id",
        chain,
        contact,
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut person_refs: Vec<String> = merged_contacts
        .iter()
        .map(|c| c.person_ref.clone())
        .collect();
    person_refs.extend(
        sqlx::query_scalar!(
            "SELECT person_ref FROM contacts WHERE pid = $1 /* deleted_at set or not */",
            contact,
        )
        .fetch_all(&mut *conn)
        .await?,
    );
    person_refs.extend(merged_person_refs(&mut *conn, chain).await?);
    let form_submissions = sqlx::query_as!(
        FormSubmission,
        "SELECT created_at, form, purpose, confirmation_sent_at, confirmed_at \
         FROM form_submissions WHERE contact_pid = ANY($1) ORDER BY id",
        chain,
    )
    .fetch_all(&mut *conn)
    .await?;
    let working_groups = sqlx::query_scalar!(
        "SELECT DISTINCT g.name FROM working_group_members m \
         JOIN working_groups g ON g.pid = m.group_pid WHERE m.contact_pid = ANY($1) \
         /* deleted_at set or not: a closed group still named the person */ ORDER BY g.name",
        chain,
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut email_suppressions = sqlx::query_as!(
        Suppression,
        "SELECT created_at, reason FROM email_suppressions WHERE contact_pid = ANY($1) \
         ORDER BY created_at",
        chain,
    )
    .fetch_all(&mut *conn)
    .await?;
    if let Some(created_at) = crate::do_not_contact::since(&mut *conn, &person_refs).await? {
        email_suppressions.push(Suppression {
            created_at,
            reason: crate::do_not_contact::REASON.to_string(),
        });
    }
    let notifications = sqlx::query_as!(
        NotificationAbout,
        "SELECT created_at, kind, recipient_ref FROM notifications \
         WHERE subject_kind = 'contact' AND subject_pid = ANY($1) ORDER BY id",
        chain,
    )
    .fetch_all(&mut *conn)
    .await?;
    let workflow_runs = sqlx::query_as!(
        WorkflowRunAbout,
        "SELECT created_at, workflow_name, trigger, outcome, reason FROM workflow_runs \
         WHERE subject_kind = 'contact' AND subject_pid = ANY($1) ORDER BY id",
        chain,
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(AcrossMerges {
        consent_states: consent_states(&mut *conn, chain).await?,
        engagement_exercises: exercises_taken(&mut *conn, chain).await?,
        duplicate_deferrals: deferrals_of(&mut *conn, chain).await?,
        ticket_themes: ticket_themes_of(&mut *conn, chain).await?,
        merged_contacts,
        employments: crate::models::employments::of_contacts(&mut *conn, chain).await?,
        employment_last_events: crate::models::employments::last_events_of(
            &mut *conn,
            &person_refs,
        )
        .await?,
        form_submissions,
        working_groups,
        email_suppressions,
        notifications,
        workflow_runs,
    })
}

/// `GET /api/contacts/{pid}/subject-access` — everything CRM holds
/// keyed to this contact, in one audited JSON document. Exclusions
/// are named, not hidden: campaign-level counters are aggregate (no
/// per-recipient send log exists to attribute to one contact), and
/// account/organization data is a separate subject.
#[debug_handler]
async fn subject_access(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let contact = rows::contact(pool, pid).await?.ok_or(Error::NotFound)?;
    let obligations = auth::authorize_record(
        &caller,
        authentication_verifier::Action::Read,
        &auth::contact_resource_attrs(&contact),
    )
    .map_err(record_rejection)?;
    // A masked read of a *full export* would be a contradiction — the
    // export exists to disclose everything. Refuse rather than leak:
    // subject access is for the subject (`$sub`) and unmasked-read
    // personas (sales manager/admin/svc), never the masked fallback.
    if obligations.iter().any(|o| o == "mask") {
        return Err(record_rejection((
            axum::http::StatusCode::FORBIDDEN,
            "subject access requires an unmasked read (the export discloses \
             deal amounts and consent history; masked callers cannot receive it)"
                .to_string(),
        )));
    }
    let cpid = contact.pid;
    // Every row keyed to the contact, deleted or not: a soft-deleted row is still the subject's.
    let mut conn = pool.acquire().await?;
    let chain = merge_chain(&mut conn, cpid).await?;
    let export = SubjectAccessExport {
        as_of: crate::clock::now(),
        contact: contact.clone(),
        consent_history: rows::all_consent_events_of(&mut *conn, cpid).await?,
        consent_purposes: crate::consents::all(&mut conn, &contact).await?,
        activities: rows::all_activities_about(&mut *conn, cpid).await?,
        leads: rows::all_leads_of_contact(&mut *conn, cpid).await?,
        deals_as_primary_contact: rows::all_deals_of_contact(&mut *conn, cpid).await?,
        tickets: rows::all_tickets_of_contact(&mut *conn, cpid).await?,
        ticket_movements: crate::models::ticket_movements::of_contact(&mut *conn, cpid).await?,
        ticket_reopenings: crate::models::ticket_movements::reopenings_of_contact(&mut *conn, cpid)
            .await?,
        nurture_enrollments: rows::all_enrollments_of_contacts(&mut *conn, &chain).await?,
        email_deliveries: rows::all_deliveries_of_contact(&mut *conn, cpid).await?,
        external_links: rows::all_links_of_subject(&mut *conn, cpid).await?,
        custom_fields: super::custom_fields::export_for(&mut conn, cpid, &chain).await?,
        attachments: super::attachments::export_for(&mut *conn, cpid, &chain).await?,
        tags: super::tags::export_for(&mut *conn, cpid, &chain).await?,
        across_merges: across_merges(&mut conn, cpid, &chain).await?,
        exclusions: [
            "campaign delivery/open/click counters: aggregate counters. Which messages were \
             sent to this contact is in email_deliveries (state, time and message id, no \
             address or body); open and click events are not recorded per contact",
            "the contact's account (organization-level relationship data): a separate \
             subject; request its own export if the account itself is a data subject",
            "upstream person/organization/worker records: held by the identity services, \
             not CRM — coordinate subject access there too",
            "technical copies: unsubscribe and confirmation link tokens (hashes), queued webhook \
             deliveries and stored events (references and a display name), the merge ledger and \
             the append-only audit log; ask the operator for these",
        ],
    };
    drop(conn);
    Audit::record_read_on(
        pool,
        "contact",
        cpid,
        "subject_access_exported",
        caller.actor(),
        None,
    )
    .await?;
    format::json(export)
}

/// Whether `contact_pid` currently has an open deal (naming it primary
/// contact, not soft-deleted, not yet closed).
async fn has_open_deal(conn: &mut PgConnection, contact_pid: Uuid) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM deals WHERE primary_contact_pid = $1 \
         AND deleted_at IS NULL AND closed_at IS NULL) AS \"found!\"",
        contact_pid,
    )
    .fetch_one(conn)
    .await?)
}

/// Whether `contact_pid` currently has an open (`open`/`pending`)
/// support ticket.
#[expect(
    clippy::as_conversions,
    reason = "`as &[T]` is sqlx's argument type override, not a conversion"
)]
async fn has_open_ticket(conn: &mut PgConnection, contact_pid: Uuid) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM tickets WHERE contact_pid = $1 AND deleted_at IS NULL \
         AND status = ANY($2)) AS \"found!\"",
        contact_pid,
        &OPEN_TICKET_STATUSES as &[&str],
    )
    .fetch_one(conn)
    .await?)
}

/// Whether `contact_pid` currently has an active nurture enrolment.
async fn has_active_nurture(conn: &mut PgConnection, contact_pid: Uuid) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM nurture_enrollments WHERE contact_pid = $1 \
         AND deleted_at IS NULL AND status = 'active') AS \"found!\"",
        contact_pid,
    )
    .fetch_one(conn)
    .await?)
}

/// Delete what is attached to a contact being erased: its files (the rows here; the caller removes
/// the files once the transaction has committed) and its tags' taggings.
async fn erase_attached(txn: &mut PgConnection, contact: Uuid) -> Result<(Vec<Uuid>, u64)> {
    let files = super::attachments::erase_rows(&mut *txn, contact).await?;
    let tags = super::tags::erase_rows(&mut *txn, contact).await?;
    Ok((files, tags))
}

/// The places [`scrub_linked`] scrubs, one statement each.
const SCRUBBED_PLACES: usize = 21;

/// Scrub what is keyed to the erased contact `cpid` and to the duplicates merged into it, one
/// statement each, in the order of the audit row's counts. Returns the rows each one changed.
#[expect(
    clippy::too_many_lines,
    reason = "one statement for each place the contact's data lives"
)]
async fn scrub_linked(txn: &mut PgConnection, cpid: Uuid) -> Result<[u64; SCRUBBED_PLACES]> {
    let mut affected = Vec::new();
    // Free text linked to this contact, and rows that are about it only. A plaintext tombstone on
    // purpose: `[erased]` is not personal data.
    affected.push(
        sqlx::query!(
            "UPDATE activities SET summary = $2 WHERE \
             (subject_kind = 'contact' AND (subject_pid = $1 OR subject_pid IN \
               (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
               /* deleted_at set or not: a merged duplicate is deleted */))) \
             OR (subject_kind = 'lead' AND subject_pid IN \
               (SELECT pid FROM leads WHERE contact_pid = $1 OR contact_pid IN \
                 (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
                 /* deleted_at set or not */) /* deleted_at set or not */)) \
             OR (subject_kind = 'ticket' AND subject_pid IN \
               (SELECT pid FROM tickets WHERE contact_pid = $1 OR contact_pid IN \
                 (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
                 /* deleted_at set or not */) /* deleted_at set or not */)) \
             /* deleted_at set or not: a deleted activity still names the person */",
            cpid,
            ERASED,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    affected.push(
        sqlx::query!(
            "UPDATE leads SET display_name = $2, email = NULL, email_domain = NULL \
             WHERE contact_pid = $1 OR contact_pid IN \
             (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */) \
             /* deleted_at set or not: a deleted lead still names the person */",
            cpid,
            ERASED,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    affected.push(
        sqlx::query!(
            "DELETE FROM working_group_members WHERE contact_pid = $1 OR contact_pid IN \
             (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */)",
            cpid
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    // Notifications about this contact and the duplicates merged into it (CRM-R32). The merged
    // duplicates are deleted contacts, so they are found whatever their `deleted_at`.
    affected.push(
        sqlx::query!(
            "DELETE FROM notifications WHERE subject_kind = 'contact' AND (subject_pid = $1 \
             OR subject_pid IN (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */))",
            cpid,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    // Web form submissions of this contact and the duplicates merged into it (CRM-R31).
    affected.push(
        sqlx::query!(
            "DELETE FROM form_submissions WHERE contact_pid = $1 OR contact_pid IN \
             (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */)",
            cpid,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    affected.push(
        sqlx::query!(
            "DELETE FROM external_links WHERE subject_kind = 'contact' AND (subject_pid = $1 \
             OR subject_pid IN (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */))",
            cpid,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    // Queued webhook deliveries about this person or the duplicates merged into it (CRM-R28).
    affected.push(
        sqlx::query!(
            "UPDATE webhook_deliveries SET status = 'cancelled', last_error = 'contact erased', \
             updated_at = now() WHERE status = 'pending' AND (entity_pid = $1 OR entity_pid IN \
             (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */))",
            cpid,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    // Contacts merged into this one are the same person: scrub their identity too, and the
    // person reference the merge ledger kept (CRM-R26). They are deleted already.
    affected.push(
        sqlx::query!(
            "UPDATE contacts SET display_name = $2, person_ref = $3, job_title = NULL, \
             given_name = NULL, family_name = NULL, marketing_consent = 'withdrawn' \
             WHERE merged_into_pid = $1 /* deleted_at set or not: a merged duplicate is deleted */",
            cpid,
            ERASED,
            TOMBSTONE_PERSON,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    affected.push(
        sqlx::query!(
            "UPDATE contact_merges SET merged_person_ref = $2 WHERE survivor_pid = $1 OR survivor_pid IN \
             (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */)",
            cpid,
            TOMBSTONE_PERSON,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    // Every purpose is withdrawn, for this contact and the duplicates merged into it (CRM-R29).
    affected.push(
        sqlx::query!(
            "UPDATE contact_consents SET state = 'withdrawn', changed_at = now() \
             WHERE contact_pid = $1 OR contact_pid IN \
             (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */)",
            cpid,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    // Mailed links that still work for this person or the duplicates merged into it (CRM-R79).
    affected.push(
        sqlx::query!(
            "DELETE FROM link_tokens WHERE contact_pid = $1 OR contact_pid IN \
             (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */)",
            cpid,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    // What the worker service said of this person's employment, which names them (CRM-R92).
    affected.push(
        sqlx::query!(
            "DELETE FROM contact_employments WHERE contact_pid = $1 OR contact_pid IN \
             (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */)",
            cpid,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    // The custom fields' own statement, built and reviewed in `custom_fields` (CRM-R41).
    affected.push(
        sqlx::raw_sql(AssertSqlSafe(super::custom_fields::erase_sql(cpid)))
            .execute(&mut *txn)
            .await?
            .rows_affected(),
    );
    // The contact's tickets keep their status, dates and numbers but not the free-text title, which
    // can name the person or their circumstances (CRM-T325).
    affected.push(
        sqlx::query!(
            "UPDATE tickets SET title = $2 WHERE contact_pid = $1 AND title <> $2 \
             /* deleted_at set or not: a deleted ticket's title still names the person */",
            cpid,
            ERASED,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    // The reasons in the movement history of the contact's tickets are free text (CRM-T317); the
    // append-only trigger lets a reason become the tombstone and nothing else.
    affected.push(
        sqlx::query!(
            "UPDATE ticket_movements SET reason = $2 WHERE reason <> $2 AND ticket_pid IN \
             (SELECT pid FROM tickets WHERE contact_pid = $1 \
             /* deleted_at set or not: a deleted ticket's history still names the person */)",
            cpid,
            ERASED,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    // A ticket's theme action is optional free text (CRM-T319); scrub it to the tombstone.
    affected.push(
        sqlx::query!(
            "UPDATE ticket_theme_assignments SET action = $2 \
             WHERE action IS NOT NULL AND action <> $2 AND ticket_pid IN \
             (SELECT pid FROM tickets WHERE contact_pid = $1 \
             /* deleted_at set or not: a deleted ticket's theme action still names the person */)",
            cpid,
            ERASED,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    // The label of a stored event about the contact, a merged duplicate or the contact's leads is the
    // person's name (contact and lead events carry `display_name`); the outbox keeps it until its log
    // horizon (CRM-T325). Webhooks send no label, so this is the copy left in the service.
    affected.push(
        sqlx::query!(
            "UPDATE event_outbox SET payload = jsonb_set(payload, '{name}', to_jsonb($2::text)) \
             WHERE payload->>'name' <> '' AND payload->>'name' <> $2 AND ( \
             (entity = 'contact' AND (entity_pid = $1 OR entity_pid IN \
               (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
               /* deleted_at set or not: a merged duplicate is deleted */))) \
             OR (entity = 'lead' AND entity_pid IN (SELECT pid FROM leads WHERE contact_pid = $1 \
               /* deleted_at set or not: a deleted lead's events still name the person */)))",
            cpid,
            ERASED,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    // A mailbox suppression is about this person's mailbox. That they had asked not to be contacted
    // is kept apart from it, when the deployment keeps it at all (CRM-T379).
    affected.push(
        sqlx::query!(
            "DELETE FROM email_suppressions WHERE contact_pid = $1 OR contact_pid IN \
             (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */)",
            cpid,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    affected.push(
        sqlx::query!(
            "DELETE FROM workflow_runs WHERE subject_kind = 'contact' AND (subject_pid = $1 \
             OR subject_pid IN (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */))",
            cpid,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    affected.push(
        sqlx::query!(
            "DELETE FROM engagement_exercise_participants WHERE contact_pid = $1 \
             OR contact_pid IN (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */)",
            cpid,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    affected.push(
        sqlx::query!(
            "DELETE FROM duplicate_deferrals WHERE contact_a_pid = $1 OR contact_b_pid = $1 \
             OR contact_a_pid IN (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
               /* deleted_at set or not: a merged duplicate is deleted */) \
             OR contact_b_pid IN (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
               /* deleted_at set or not: a merged duplicate is deleted */)",
            cpid,
        )
        .execute(&mut *txn)
        .await?
        .rows_affected(),
    );
    // One count for each statement above; a different number is a mistake in this function, and no
    // count is invented for a place that is missing.
    <[u64; SCRUBBED_PLACES]>::try_from(affected)
        .map_err(|_| Error::string("the erasure counted an unexpected number of places"))
}

/// Whether the person had asked not to be contacted (CRM-T379): marketing consent withdrawn on the
/// contact, a complaint reported for it or for a contact merged into it, or an earlier erasure kept
/// that they had. A hard bounce is about a mailbox and is no request.
async fn asked_not_to_be_contacted(
    txn: &mut PgConnection,
    contact: &contacts::Model,
    person_refs: &[String],
) -> Result<bool> {
    if contact.marketing_consent == "withdrawn" {
        return Ok(true);
    }
    let complained = sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM email_suppressions WHERE reason = 'complaint' AND \
         (contact_pid = $1 OR contact_pid IN (SELECT pid FROM contacts WHERE merged_into_pid = $1 \
         /* deleted_at set or not: a merged duplicate is deleted */))) AS \"found!\"",
        contact.pid,
    )
    .fetch_one(&mut *txn)
    .await?;
    Ok(complained
        || crate::do_not_contact::since(txn, person_refs)
            .await?
            .is_some())
}

/// Keep the fingerprints of `person_refs` when the person had asked not to be contacted, and say how
/// many are kept: none without a key.
async fn keep_opt_outs(
    txn: &mut PgConnection,
    contact: &contacts::Model,
    person_refs: &[String],
) -> Result<usize> {
    if !asked_not_to_be_contacted(txn, contact, person_refs).await? {
        return Ok(0);
    }
    crate::do_not_contact::keep(txn, person_refs).await
}

/// The person references of `contact` and of every contact of its merge `chain`.
async fn every_person_ref(
    txn: &mut PgConnection,
    contact: &contacts::Model,
    chain: &[Uuid],
) -> Result<Vec<String>> {
    let mut person_refs = vec![contact.person_ref.clone()];
    person_refs.extend(
        sqlx::query_scalar!(
            "SELECT person_ref FROM contacts WHERE merged_into_pid = $1 \
             /* deleted_at set or not: a merged duplicate is deleted */",
            contact.pid,
        )
        .fetch_all(&mut *txn)
        .await?,
    );
    person_refs.extend(merged_person_refs(&mut *txn, chain).await?);
    Ok(person_refs)
}

/// Everything erasure does to the rows of `contact` and of every contact merged into it, whatever
/// the number of merges: the audit snapshot of what was changed, and the attachment files to remove
/// once the transaction has committed.
///
/// Format the erasure audit counts from [`scrub_linked`]'s array and the out-of-band counters.
fn erasure_counts_json(
    affected: [u64; SCRUBBED_PLACES],
    employment_events_deleted: u64,
    opt_outs_kept: usize,
    attachments_deleted: usize,
    taggings_deleted: u64,
) -> serde_json::Value {
    let [
        activities,
        leads,
        memberships,
        notifications,
        submissions,
        links,
        webhooks,
        merged,
        _,
        purposes,
        tokens,
        employments,
        custom_field_values,
        ticket_titles,
        movement_reasons,
        ticket_theme_actions,
        event_labels,
        suppressions,
        workflow_runs,
        exercise_participants,
        duplicate_deferrals,
    ] = affected;
    serde_json::json!({
        "activity_summaries_scrubbed": activities,
        "leads_scrubbed": leads,
        "working_group_memberships_deleted": memberships,
        "notifications_deleted": notifications,
        "form_submissions_deleted": submissions,
        "external_links_deleted": links,
        "webhook_deliveries_cancelled": webhooks,
        "merged_duplicates_scrubbed": merged,
        "purposes_withdrawn": purposes,
        "link_tokens_deleted": tokens,
        "employments_deleted": employments,
        "employment_last_events_deleted": employment_events_deleted,
        "custom_field_values_deleted": custom_field_values,
        "ticket_titles_scrubbed": ticket_titles,
        "ticket_movement_reasons_scrubbed": movement_reasons,
        "ticket_theme_actions_scrubbed": ticket_theme_actions,
        "event_labels_scrubbed": event_labels,
        "email_suppressions_deleted": suppressions,
        "do_not_contact_fingerprints_kept": opt_outs_kept,
        "workflow_runs_deleted": workflow_runs,
        "engagement_exercise_participants_deleted": exercise_participants,
        "duplicate_deferrals_deleted": duplicate_deferrals,
        "attachments_deleted": attachments_deleted,
        "taggings_deleted": taggings_deleted,
    })
}

/// `keep_opt_out` is for an erasure asked for now. A repair of an earlier one finds the contact
/// recorded as withdrawn whatever the person had chosen, so it keeps nothing.
async fn scrub_person(
    txn: &mut PgConnection,
    contact: &contacts::Model,
    keep_opt_out: bool,
) -> Result<(serde_json::Value, Vec<Uuid>, bool)> {
    let cpid = contact.pid;
    let chain = merge_chain(&mut *txn, cpid).await?;
    stand_in(&mut *txn, &chain, Some(cpid)).await?;
    // A duplicate of a duplicate is this person too (CRM-T362). Point every contact of the chain at
    // this one, first, so that each "merged into it" lookup below and in the other modules reaches
    // them all. None of them can be unmerged afterwards.
    sqlx::query!(
        "WITH RECURSIVE chain AS (\
           SELECT pid FROM contacts WHERE merged_into_pid = $1 \
           /* deleted_at set or not: a merged duplicate is deleted */ \
           UNION \
           SELECT c.pid FROM contacts c JOIN chain ON c.merged_into_pid = chain.pid \
           /* deleted_at set or not */) \
         UPDATE contacts SET merged_into_pid = $1 WHERE pid IN (SELECT pid FROM chain) \
         AND pid <> $1 AND merged_into_pid <> $1",
        cpid,
    )
    .execute(&mut *txn)
    .await?;
    // The person references of this contact and the duplicates merged into it, read before they
    // are scrubbed: the order of their employment events is kept by reference (CRM-R93).
    let person_refs = every_person_ref(txn, contact, &chain).await?;
    let opt_outs_kept = if keep_opt_out {
        keep_opt_outs(txn, contact, &person_refs).await?
    } else {
        0
    };
    let employment_events_deleted =
        crate::models::employments::forget_last_events(&mut *txn, &person_refs).await?;
    // Identity fields scrubbed in place; the row soft-deleted.
    let now: crate::models::DateTimeWithTimeZone = crate::clock::now();
    sqlx::query!(
        "UPDATE contacts SET display_name = $2, person_ref = $3, job_title = NULL, \
         given_name = NULL, family_name = NULL, marketing_consent = 'withdrawn', deleted_at = $4 \
         WHERE id = $1 AND deleted_at IS NULL",
        contact.id,
        ERASED,
        TOMBSTONE_PERSON,
        now,
    )
    .execute(&mut *txn)
    .await?;
    // Declared preference and role fields, on this contact and the duplicates merged into it
    // (AG-07).
    sqlx::query!(
        "UPDATE contacts SET preferred_channel = $2, stakeholder_role = NULL, influence = NULL, \
         interest = NULL, consent_jurisdiction = NULL \
         WHERE id = $1 OR merged_into_pid = $3 \
         /* whatever deleted_at holds: the contact was soft-deleted above, the merged ones before */",
        contact.id,
        ERASED,
        cpid,
    )
    .execute(&mut *txn)
    .await?;
    let affected = scrub_linked(txn, cpid).await?;
    // The rows go in the transaction; the files go once it has committed.
    let (files, tags_removed) = erase_attached(txn, cpid).await?;
    let counts = erasure_counts_json(
        affected,
        employment_events_deleted,
        opt_outs_kept,
        files.len(),
        tags_removed,
    );
    Ok((counts, files, opt_outs_kept > 0))
}

/// An erased contact about whom something is still kept that an erasure deletes (CRM-T377).
#[derive(Debug)]
pub struct Missed {
    /// The erased contact.
    pub erased: Uuid,
    /// How many contacts, it and those merged into it, still hold a name, a person reference or a
    /// record such as a file, a tag or a form submission.
    pub contacts: i64,
    /// Attachment files still on disk after a repair.
    pub files_not_removed: usize,
}

/// Find what earlier erasures missed (before CRM-T362 a duplicate of a duplicate kept its name and
/// person reference; before CRM-T427 a duplicate whose row a sweep had deleted kept its files, tags,
/// custom field values, form submissions and employments, and a hire told during an erasure was
/// kept), and with `apply` scrub it as an erasure does now, one transaction and one
/// `erasure_repaired` audit row per erased contact. Without `apply` nothing changes.
///
/// # Errors
///
/// A database or key error. Contacts repaired before it stay repaired.
pub async fn repair_missed_erasures(
    pool: &sqlx::PgPool,
    apply: bool,
    actor: Option<&str>,
) -> Result<Vec<Missed>> {
    let found = sqlx::query!(
        "WITH RECURSIVE link (pid, into_pid) AS ( \
             SELECT pid, merged_into_pid FROM contacts WHERE merged_into_pid IS NOT NULL \
             /* deleted_at set or not: merged duplicates */ \
             UNION ALL SELECT merged_pid, survivor_pid FROM contact_merges WHERE unmerged_at IS NULL \
         ), below (root, pid) AS ( \
             SELECT pid, pid FROM contacts WHERE person_ref = $1 AND merged_into_pid IS NULL \
             /* deleted_at set or not: an erased contact is deleted */ \
             UNION \
             SELECT m.survivor_pid, m.survivor_pid FROM contact_merges m \
             WHERE m.unmerged_at IS NULL AND NOT EXISTS \
               (SELECT 1 FROM contacts c WHERE c.pid = m.survivor_pid \
               /* deleted_at set or not: one a sweep deleted has no row */) \
             AND NOT EXISTS (SELECT 1 FROM contact_merges up \
               WHERE up.merged_pid = m.survivor_pid AND up.unmerged_at IS NULL) \
             UNION \
             SELECT below.root, link.pid FROM link JOIN below ON link.into_pid = below.pid \
         ), holding (pid) AS ( \
             SELECT subject_pid FROM attachments WHERE subject_kind = 'contact' \
             UNION ALL SELECT subject_pid FROM taggings WHERE subject_kind = 'contact' \
             UNION ALL SELECT subject_pid FROM notifications WHERE subject_kind = 'contact' \
             UNION ALL SELECT subject_pid FROM external_links WHERE subject_kind = 'contact' \
             UNION ALL SELECT subject_pid FROM workflow_runs WHERE subject_kind = 'contact' \
             UNION ALL SELECT contact_pid FROM form_submissions \
             UNION ALL SELECT contact_pid FROM contact_employments \
             UNION ALL SELECT contact_pid FROM working_group_members \
             UNION ALL SELECT contact_pid FROM link_tokens \
             UNION ALL SELECT contact_pid FROM email_suppressions \
             UNION ALL SELECT v.subject_pid FROM custom_field_values v \
             JOIN custom_field_defs d ON d.pid = v.field_pid \
             WHERE d.entity = 'contact' AND d.sensitivity <> 'business' \
         ) \
         SELECT below.root AS \"root!\", COUNT(*) AS \"contacts!\" \
         FROM below LEFT JOIN contacts c ON c.pid = below.pid \
         WHERE c.person_ref <> $1 OR c.display_name <> $2 \
         OR below.pid IN (SELECT pid FROM holding) \
         /* deleted_at set or not */ GROUP BY below.root ORDER BY below.root",
        TOMBSTONE_PERSON,
        ERASED,
    )
    .fetch_all(pool)
    .await?;
    let mut missed = Vec::new();
    for row in found {
        let mut files_not_removed = 0;
        if apply {
            let mut txn = pool.begin().await?;
            stand_in(&mut txn, &[row.root], None).await?;
            let contact = sqlx::query_as!(
                contacts::Model,
                "SELECT created_at, updated_at, id, pid, person_ref, account_pid, owner_ref, \
                 display_name, status, job_title, preferred_channel, marketing_consent, \
                 consent_changed_at AS \"consent_changed_at: crate::models::DateTimeWithTimeZone\", \
                 deleted_at AS \"deleted_at: crate::models::DateTimeWithTimeZone\", stakeholder_role, \
                 influence, interest, merged_into_pid, family_name, given_name, \
                 consent_jurisdiction FROM contacts WHERE pid = $1 \
                 /* deleted_at set or not: an erased contact is deleted */ FOR UPDATE",
                row.root,
            )
            .fetch_one(&mut *txn)
            .await?;
            let (counts, files, _) = scrub_person(&mut txn, &contact, false).await?;
            Audit::record_on(
                &mut txn,
                "contact",
                row.root,
                "erasure_repaired",
                actor,
                Some(counts),
            )
            .await?;
            txn.commit().await?;
            files_not_removed = super::attachments::remove_files(pool, &files).await;
        }
        missed.push(Missed {
            erased: row.root,
            contacts: row.contacts,
            files_not_removed,
        });
    }
    Ok(missed)
}

/// `POST /api/contacts/{pid}/erase` — anonymise (CRM-D14): scrub the
/// contact's identity fields to a tombstone and soft-delete the row,
/// scrub the personal free text linked to it (activity summaries
/// logged directly about the contact, the lead record's name/email),
/// and remove working-group roster entries naming it. Ticket titles are
/// scrubbed (CRM-T325). Deals, tickets
/// and consent history remain — keyed to a pid that no longer
/// identifies anyone — under the same "financial/operational rows
/// remain" posture the family uses elsewhere (WPM keeps payroll rows;
/// CRM has no monetary field on Contact itself to null, so nothing
/// analogous to WPM's `salary_minor` needs clearing here — the
/// monetary data lives on Deal rows, which stay for revenue-reporting
/// continuity). Refused while a live engagement exists (CRM-R20).
/// Destructive-classified; audited with counts.
#[debug_handler]
async fn erase(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let mut txn = db::pool(&ctx).begin().await?;
    let contact = rows::contact_for_update(&mut *txn, pid)
        .await?
        .ok_or(Error::NotFound)?;
    auth::authorize_record(
        &caller,
        authentication_verifier::Action::Destructive,
        &auth::contact_resource_attrs(&contact),
    )
    .map_err(record_rejection)?;
    let cpid = contact.pid;
    let (open_deal, open_ticket, active_nurture) = (
        has_open_deal(&mut txn, cpid).await?,
        has_open_ticket(&mut txn, cpid).await?,
        has_active_nurture(&mut txn, cpid).await?,
    );
    if !rules::erasable(open_deal, open_ticket, active_nurture) {
        return Err(unprocessable(
            "erasure requires no open deal, no open ticket, and no active nurture \
             enrolment (a live engagement is the lawful basis for holding the data)",
        ));
    }
    let (counts, files, do_not_contact_kept) = scrub_person(&mut txn, &contact, true).await?;
    Audit::record_on(
        &mut txn,
        "contact",
        cpid,
        "erased",
        caller.actor(),
        Some(counts),
    )
    .await?;
    txn.commit().await?;
    // The rows are committed; a file that could not be removed is reported, never hidden.
    let files_not_removed = super::attachments::remove_files(db::pool(&ctx), &files).await;
    format::json(Erased {
        erased: cpid,
        files_not_removed: u64::try_from(files_not_removed).unwrap_or(u64::MAX),
        do_not_contact_kept,
        note: "anonymised, not deleted: deals/tickets/consent history remain \
               under CRM's own retention posture, keyed to a pid that no \
               longer identifies anyone; coordinate erasure with the \
               upstream identity services",
    })
}

/// `POST /api/contacts/{pid}/erase`.
#[expect(
    clippy::struct_field_names,
    reason = "`erased` is the published member name; renaming it would break every client"
)]
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct Erased {
    erased: Uuid,
    /// Attachment files still on disk after their rows were deleted; they are queued and retried
    /// every hour.
    files_not_removed: u64,
    /// Whether a keyed fingerprint of the person reference was kept, because the person had asked not
    /// to be contacted (CRM-T379). Always `false` without
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_DO_NOT_CONTACT_KEY`.
    do_not_contact_kept: bool,
    note: &'static str,
}

/// `GET /api/retention`: what the sweep would delete, and what needs an operator.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct RetentionReport {
    as_of: crate::time::Timestamp,
    horizon_days: i64,
    /// Rows past the horizon that the sweep would delete, by table (tables with none are left out).
    soft_deleted_past_horizon: std::collections::BTreeMap<String, i64>,
    /// Contacts merged into another longer ago than the horizon that still have a name or a person
    /// reference: the sweep takes these from them.
    merged_contacts_past_horizon: i64,
    withdrawn_consent_past_horizon: usize,
    /// Days the event outbox and webhook deliveries are kept (`CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS`, CRM-R81).
    event_horizon_days: i64,
    /// Days email deliveries and events are kept (`CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS`, CRM-R81).
    mail_horizon_days: i64,
    /// Delivery and event rows the sweep would delete for their age, by table (none left out).
    logs_past_horizon: std::collections::BTreeMap<String, i64>,
    /// Each horizon's setting, whether the deployer set it, its default and floor, and whose the
    /// default is (CRM-T165): none is any jurisdiction's value.
    horizon_basis: Vec<HorizonBasis>,
    derivation: &'static str,
}

/// One retention horizon and where its value came from (CRM-T165, CRM-D19).
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct HorizonBasis {
    /// The environment setting, such as `CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS`.
    setting: &'static str,
    /// The horizon in force, in days.
    days: i64,
    /// Whether the deployer set it (`false`: the default, or a value that could not be read).
    set: bool,
    default_days: i64,
    floor_days: i64,
    /// Whose the default is.
    default_from: rules::DefaultFrom,
}

/// The basis of each of the three horizons in force.
fn horizon_basis() -> Result<Vec<HorizonBasis>> {
    let settings = crate::settings::current();
    let basis = rules::RETENTION_DEFAULTS
        .iter()
        .map(|entry| {
            let (raw, days) = match entry.setting {
                "CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS" => (
                    settings.event_retention_days.as_deref(),
                    log_horizon(rules::Horizon::Event)?,
                ),
                "CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS" => (
                    settings.mail_retention_days.as_deref(),
                    log_horizon(rules::Horizon::Mail)?,
                ),
                _ => (settings.retention_days.as_deref(), horizon_days()?),
            };
            Ok(HorizonBasis {
                setting: entry.setting,
                days,
                set: raw.is_some_and(|value| value.trim().parse::<i64>().is_ok()),
                default_days: entry.default_days,
                floor_days: entry.floor_days,
                default_from: entry.default_from,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(basis)
}

/// `POST /api/retention/sweep`.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct RetentionSweep {
    horizon_days: i64,
    /// Rows deleted, by table (tables with none are left out).
    deleted: std::collections::BTreeMap<String, u64>,
    /// Merged contacts whose name and person reference were removed. Their rows stay, naming nobody,
    /// while the contact they were merged into has one: its export and erasure find through them
    /// what is still kept on the merged contact.
    merged_contacts_scrubbed: u64,
    /// Delivery and event rows deleted for their age, by table (CRM-R81).
    logs_deleted: std::collections::BTreeMap<String, u64>,
    event_horizon_days: i64,
    mail_horizon_days: i64,
    /// Everything deleted, soft-deleted rows and logs together.
    rows_deleted: u64,
}

/// A retention setting that is no number of days at or above its floor. Start-up refuses it
/// (`Settings::unusable`), so this is reached only when the settings were changed afterwards; it
/// names the setting and never its value.
fn invalid_horizon(setting: &str) -> Error {
    Error::string(&format!(
        "{setting} must be a whole number of days at or above its floor"
    ))
}

/// The retention horizon in days (`CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS`, default 365,
/// floor 30 — CRM-D14).
fn horizon_days() -> Result<i64> {
    rules::retention_days(crate::settings::current().retention_days.as_deref())
        .ok_or_else(|| invalid_horizon("CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS"))
}

/// The horizon in days for a log table's rule (CRM-R81).
fn log_horizon(horizon: rules::Horizon) -> Result<i64> {
    let settings = crate::settings::current();
    match horizon {
        rules::Horizon::Event => {
            rules::event_retention_days(settings.event_retention_days.as_deref()).ok_or_else(|| {
                invalid_horizon("CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS")
            })
        }
        rules::Horizon::Mail => rules::mail_retention_days(settings.mail_retention_days.as_deref())
            .ok_or_else(|| invalid_horizon("CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS")),
    }
}

/// The `WHERE` of a log rule at its horizon. The horizon is an integer, never text.
fn log_condition(rule: &rules::LogRule) -> Result<String> {
    Ok(rule
        .condition
        .replace("{days}", &log_horizon(rule.horizon)?.to_string()))
}

/// The `WHERE` of the rows of `table` the sweep deletes. A merged contact's row stays while the
/// contact it was merged into, through any number of merges, has one: files, tags, custom field
/// values, form submissions and employments stay on the merged contact, and the survivor's export and
/// erasure reach them only through that row (CRM-T427). The horizon is an integer, never text.
fn sweep_condition(table: &str, days: i64) -> String {
    let past = format!("deleted_at < now() - interval '{days} days'");
    if table != "contacts" {
        return past;
    }
    format!(
        "{past} AND pid NOT IN (WITH RECURSIVE kept (pid) AS (\
           SELECT c.pid FROM contacts c JOIN contacts s ON s.pid = c.merged_into_pid \
           WHERE s.deleted_at IS NULL OR s.deleted_at >= now() - interval '{days} days' \
           UNION SELECT c.pid FROM contacts c JOIN kept ON c.merged_into_pid = kept.pid) \
         SELECT pid FROM kept)"
    )
}

/// The records that carry files, tags, links and custom field values: each one's table, and the
/// word those rows use for it.
const CARRIERS: &[(&str, &str)] = &[
    ("accounts", "account"),
    ("contacts", "contact"),
    ("deals", "deal"),
    ("leads", "lead"),
];

/// What one sweep removed from the rows that hang on a record.
#[derive(Default)]
struct Dropped {
    /// Rows deleted, by table.
    rows: std::collections::BTreeMap<String, u64>,
    /// Files to remove once the transaction has committed.
    files: Vec<Uuid>,
}

/// Delete the files, tags, links and custom field values (CRM-R90) of the records of one `kind`
/// that `gone`, a condition on `x.subject_pid` built from constants and integers, accepts. No
/// foreign key does this, and nothing else finds them once the record's row is deleted (CRM-T506).
async fn drop_dependants(
    txn: &mut PgConnection,
    kind: &str,
    gone: &str,
    dropped: &mut Dropped,
) -> Result<()> {
    let files: Vec<Uuid> = sqlx::query_scalar(AssertSqlSafe(format!(
        "WITH gone AS (DELETE FROM attachments x WHERE x.subject_kind = '{kind}' AND {gone} \
         RETURNING pid) \
         INSERT INTO attachment_removals (storage_key) SELECT pid FROM gone RETURNING storage_key"
    )))
    .fetch_all(&mut *txn)
    .await?;
    let mut removed = vec![(
        "attachments",
        u64::try_from(files.len())
            .ok()
            .or_overflow("attachments removed")?,
    )];
    dropped.files.extend(files);
    for (table, sql) in [
        (
            "taggings",
            format!("DELETE FROM taggings x WHERE x.subject_kind = '{kind}' AND {gone}"),
        ),
        (
            "external_links",
            format!("DELETE FROM external_links x WHERE x.subject_kind = '{kind}' AND {gone}"),
        ),
        (
            "custom_field_values",
            format!(
                "DELETE FROM custom_field_values x USING custom_field_defs d \
                 WHERE d.pid = x.field_pid AND d.entity = '{kind}' AND {gone}"
            ),
        ),
    ] {
        let result = sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut *txn).await?;
        removed.push((table, result.rows_affected()));
    }
    for (table, count) in removed {
        if count > 0 {
            let so_far = dropped.rows.entry(table.to_string()).or_default();
            *so_far = so_far.tally(count);
        }
    }
    Ok(())
}

/// Take the name, the person reference and the other declared fields from the merged contacts past the
/// horizon whose rows the sweep left. How many had them.
async fn scrub_merged(txn: &mut PgConnection, days: i64) -> Result<u64> {
    Ok(sqlx::query!(
        "UPDATE contacts SET display_name = $1, person_ref = $2, job_title = NULL, \
         given_name = NULL, family_name = NULL, preferred_channel = $1, stakeholder_role = NULL, \
         influence = NULL, interest = NULL, consent_jurisdiction = NULL \
         WHERE merged_into_pid IS NOT NULL AND (display_name <> $1 OR person_ref <> $2) \
         AND deleted_at < now() - make_interval(days => $3::bigint::int)",
        ERASED,
        TOMBSTONE_PERSON,
        days,
    )
    .execute(txn)
    .await?
    .rows_affected())
}

/// The records a row of `table` is about, for [`readable_count`]: how to join them to the row, `r`.
/// `None` for a table whose rows are about no one record the policy decides on: the counts of those
/// are of the deployment, and are the same for everyone.
fn records_of(table: &str) -> Option<&'static str> {
    Some(match table {
        "contacts" => "LEFT JOIN contacts c ON c.pid = r.pid",
        "accounts" => "LEFT JOIN accounts a ON a.pid = r.pid",
        "deals" => "LEFT JOIN deals d ON d.pid = r.pid",
        "leads" => "LEFT JOIN leads l ON l.pid = r.pid",
        "tickets" => "LEFT JOIN tickets t ON t.pid = r.pid",
        "memberships" | "partnerships" => "LEFT JOIN accounts a ON a.pid = r.account_pid",
        "nurture_enrollments" | "email_deliveries" => {
            "LEFT JOIN contacts c ON c.pid = r.contact_pid"
        }
        // An event names its message, and the delivery that sent the message names the contact.
        "email_events" => {
            "LEFT JOIN LATERAL (SELECT contact_pid FROM email_deliveries \
               WHERE message_id = r.message_id OR past_message_ids @> ARRAY[r.message_id] \
               LIMIT 1) e ON true \
             LEFT JOIN contacts c ON c.pid = e.contact_pid"
        }
        "activities" => {
            "LEFT JOIN contacts c ON r.subject_kind = 'contact' AND c.pid = r.subject_pid \
             LEFT JOIN accounts a ON r.subject_kind = 'account' AND a.pid = r.subject_pid \
             LEFT JOIN deals d ON r.subject_kind = 'deal' AND d.pid = r.subject_pid \
             LEFT JOIN leads l ON r.subject_kind = 'lead' AND l.pid = r.subject_pid \
             LEFT JOIN tickets t ON r.subject_kind = 'ticket' AND t.pid = r.subject_pid"
        }
        _ => return None,
    })
}

/// What a policy decides on, for a group of rows, and how many there are.
#[derive(sqlx::FromRow)]
struct Decided {
    owner_ref: Option<String>,
    status: Option<String>,
    source: Option<String>,
    priority: Option<String>,
    channel: Option<String>,
    team: Option<String>,
    tier: Option<String>,
    n: i64,
}

/// How many rows of `table` meet `condition`, leaving out those about a record `caller` may not read
/// (CRM-T447). The record is decided on as it was last, deleted or not; a row whose record is gone is
/// decided as an unowned one. With enforcement off every row counts.
///
/// The statement is built from the lists above and a condition made in this module, and never from a
/// request; reviewed by hand (see the module documentation).
async fn readable_count(
    pool: &sqlx::PgPool,
    caller: &MaybeAuthUser,
    table: &str,
    condition: &str,
) -> Result<i64> {
    let joins = records_of(table).filter(|_| crate::auth::require_auth());
    let Some(joins) = joins else {
        return Ok(sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM {table} WHERE {condition}"
        )))
        .fetch_one(pool)
        .await?);
    };
    let shown = |alias: &str, column: &str| {
        if joins.contains(&format!(" {alias} ON ")) {
            format!("{alias}.{column}")
        } else {
            "NULL::varchar".to_string()
        }
    };
    let deal_status = if joins.contains(" d ON ") {
        "CASE WHEN d.pid IS NULL THEN NULL WHEN d.closed_at IS NULL THEN 'open' \
         WHEN d.won THEN 'won' ELSE 'lost' END"
    } else {
        "NULL::varchar"
    };
    let rows: Vec<Decided> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT COALESCE({}, {}, {}, {}, {}) AS owner_ref, \
         COALESCE({}, {}, {}, {deal_status}) AS status, {} AS source, {} AS priority, \
         {} AS channel, {} AS team, {} AS tier, COUNT(*) AS n \
         FROM (SELECT * FROM {table} WHERE {condition}) r {joins} GROUP BY 1, 2, 3, 4, 5, 6, 7",
        shown("c", "owner_ref"),
        shown("a", "owner_ref"),
        shown("d", "owner_ref"),
        shown("l", "owner_ref"),
        shown("t", "assignee_ref"),
        shown("c", "status"),
        shown("l", "status"),
        shown("t", "status"),
        shown("l", "source"),
        shown("t", "priority"),
        shown("t", "channel"),
        shown("t", "team"),
        shown("a", "tier"),
    )))
    .fetch_all(pool)
    .await?;
    let mut count = 0_i64;
    for row in rows {
        let attrs = crate::auth::record_attrs_of(
            row.owner_ref.as_deref(),
            &[
                ("status", row.status.as_deref()),
                ("source", row.source.as_deref()),
                ("priority", row.priority.as_deref()),
                ("channel", row.channel.as_deref()),
                ("team", row.team.as_deref()),
                ("tier", row.tier.as_deref()),
            ],
        );
        if crate::auth::authorize_record(caller, authentication_verifier::Action::Read, &attrs)
            .is_ok()
        {
            count = count.checked_add(row.n).or_overflow("retention_count")?;
        }
    }
    Ok(count)
}

/// `GET /api/retention` — the report: per table, soft-deleted rows
/// older than the horizon, plus a count of contacts whose marketing
/// consent has stood `withdrawn` since before the horizon. That count
/// is **informational only** — unlike WPM's expired-consent
/// candidates (which the sweep scrubs directly, because a candidate
/// has no employment-style lawful-basis gate), a CRM contact carries
/// the same `/erase` gate (CRM-R20) regardless of consent state, so
/// the sweep never bulk-anonymises contacts; an operator reviews this
/// count and erases individually. Read-only; the sweep is the
/// separate destructive POST.
#[debug_handler]
async fn retention_report(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
) -> Result<Response> {
    let days = horizon_days()?;
    let overrides = crate::settings::current().retention_overrides.clone();
    let pool = db::pool(&ctx);
    let mut tables = std::collections::BTreeMap::new();
    for table in rules::SOFT_DELETED_TABLES {
        let table_days = rules::horizon_for_table(table, days, &overrides);
        let count =
            readable_count(pool, &caller, table, &sweep_condition(table, table_days)).await?;
        if count > 0 {
            tables.insert((*table).to_string(), count);
        }
    }
    // Past the horizon and named, less those whose rows go.
    let contact_days = rules::horizon_for_table("contacts", days, &overrides);
    let merged_contacts_past_horizon = readable_count(
        pool,
        &caller,
        "contacts",
        &format!(
            "merged_into_pid IS NOT NULL \
             AND (display_name <> '{ERASED}' OR person_ref <> '{TOMBSTONE_PERSON}') \
             AND deleted_at < now() - interval '{contact_days} days' AND NOT ({})",
            sweep_condition("contacts", contact_days)
        ),
    )
    .await?;
    let horizon = crate::clock::now()
        .checked_sub_days(days)
        .or_overflow("consent_horizon")?;
    let withdrawn = sqlx::query!(
        "SELECT owner_ref, status, COUNT(*) AS \"n!\" FROM contacts WHERE deleted_at IS NULL \
         AND marketing_consent = 'withdrawn' AND consent_changed_at < $1 GROUP BY 1, 2",
        horizon,
    )
    .fetch_all(pool)
    .await?;
    let withdrawn_consent_past_horizon = withdrawn
        .iter()
        .filter(|row| {
            crate::auth::may_read_contact(&caller, row.owner_ref.as_deref(), Some(&row.status))
        })
        .try_fold(0_usize, |sum, row| {
            sum.checked_add(usize::try_from(row.n).ok()?)
        })
        .or_overflow("withdrawn_consent")?;
    let mut logs = std::collections::BTreeMap::new();
    for rule in rules::log_rules(crate::models::deliveries::MAX_ATTEMPTS) {
        let count = readable_count(pool, &caller, rule.table, &log_condition(&rule)?).await?;
        if count > 0 {
            logs.insert(rule.table.to_string(), count);
        }
    }
    format::json(RetentionReport {
        as_of: crate::clock::now(),
        horizon_days: days,
        soft_deleted_past_horizon: tables,
        merged_contacts_past_horizon,
        withdrawn_consent_past_horizon,
        event_horizon_days: log_horizon(rules::Horizon::Event)?,
        mail_horizon_days: log_horizon(rules::Horizon::Mail)?,
        logs_past_horizon: logs,
        horizon_basis: horizon_basis()?,
        derivation: "soft-deleted rows older than the horizon are hard-deleted by the \
                     sweep; a contact merged into one that is still kept loses its name and \
                     person reference instead (CRM-R26); contacts with marketing_consent = withdrawn since before the \
                     horizon are reported (not auto-scrubbed — each still needs the \
                     /erase gate, CRM-R20); a horizon under 30 days stops start-up (CRM-D14); delivery \
                     and event rows that are finished with are deleted by their own, separate \
                     horizons (CRM-R81); no default is any jurisdiction's retention period \
                     (horizon_basis says whose each is, CRM-T165); the counts leave out the \
                     records the caller may not read, and the sweep deletes those too (CRM-T447)",
    })
}

/// `POST /api/retention/sweep` — hard-delete soft-deleted rows past
/// the horizon across every soft-deleting table, and take the identity from
/// a merged contact whose row has to stay. Destructive-classified; audited
/// with counts.
#[debug_handler]
async fn retention_sweep(State(ctx): State<AppContext>, caller: MaybeAuthUser) -> Result<Response> {
    let days = horizon_days()?;
    let overrides = crate::settings::current().retention_overrides.clone();
    let mut txn = db::pool(&ctx).begin().await?;
    let mut deleted = std::collections::BTreeMap::new();
    let mut total: u64 = 0;
    let mut dropped = Dropped::default();
    // What an earlier sweep left behind. Not for contacts: a merged contact's row may be gone
    // while its files are still its survivor's, found through the merge record (CRM-T427).
    for (table, kind) in CARRIERS.iter().filter(|(table, _)| *table != "contacts") {
        // A soft-deleted row still has its dependants, so `deleted_at` is not asked about.
        let gone = format!("NOT EXISTS (SELECT 1 FROM {table} p WHERE p.pid = x.subject_pid)");
        drop_dependants(&mut txn, kind, &gone, &mut dropped).await?;
    }
    for table in rules::SOFT_DELETED_TABLES {
        let table_days = rules::horizon_for_table(table, days, &overrides);
        let condition = sweep_condition(table, table_days);
        if let Some((_, kind)) = CARRIERS.iter().find(|(carrier, _)| carrier == table) {
            let gone = format!("x.subject_pid IN (SELECT pid FROM {table} WHERE {condition})");
            drop_dependants(&mut txn, kind, &gone, &mut dropped).await?;
        }
        // Built from the list at run time; reviewed by hand (see the module documentation).
        let result = sqlx::raw_sql(AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE {condition}"
        )))
        .execute(&mut *txn)
        .await?;
        if result.rows_affected() > 0 {
            deleted.insert((*table).to_string(), result.rows_affected());
            total = total.tally(result.rows_affected());
        }
    }
    for (table, count) in dropped.rows {
        total = total.tally(count);
        deleted.insert(table, count);
    }
    let contact_days = rules::horizon_for_table("contacts", days, &overrides);
    let merged_contacts_scrubbed = scrub_merged(&mut txn, contact_days).await?;
    // Delivery and event logs that are finished with, on their own horizons (CRM-R81).
    let mut logs_deleted = std::collections::BTreeMap::new();
    for rule in rules::log_rules(crate::models::deliveries::MAX_ATTEMPTS) {
        let result = sqlx::raw_sql(AssertSqlSafe(format!(
            "DELETE FROM {} WHERE {}",
            rule.table,
            log_condition(&rule)?
        )))
        .execute(&mut *txn)
        .await?;
        if result.rows_affected() > 0 {
            logs_deleted.insert(rule.table.to_string(), result.rows_affected());
            total = total.tally(result.rows_affected());
        }
    }
    let (event_horizon_days, mail_horizon_days) = (
        log_horizon(rules::Horizon::Event)?,
        log_horizon(rules::Horizon::Mail)?,
    );
    Audit::record_on(
        &mut txn,
        "retention",
        Uuid::nil(),
        "retention_swept",
        caller.actor(),
        Some(serde_json::json!({
            "horizon_days": days,
            "rows_deleted": total,
            "merged_contacts_scrubbed": merged_contacts_scrubbed,
            "logs_deleted": logs_deleted,
            "event_horizon_days": event_horizon_days,
            "mail_horizon_days": mail_horizon_days,
        })),
    )
    .await?;
    txn.commit().await?;
    let queued = super::attachments::remove_files(db::pool(&ctx), &dropped.files).await;
    if queued > 0 {
        tracing::warn!(
            queued,
            "retention: files of deleted records are still queued for removal"
        );
    }
    format::json(RetentionSweep {
        horizon_days: days,
        deleted,
        merged_contacts_scrubbed,
        logs_deleted,
        event_horizon_days,
        mail_horizon_days,
        rows_deleted: total,
    })
}

/// The privacy routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/contacts/{pid}/subject-access", get(subject_access))
        .add("/contacts/{pid}/erase", post(erase))
        .add("/retention", get(retention_report))
        .add("/retention/sweep", post(retention_sweep))
}

#[cfg(test)]
mod tests {
    use super::{ERASED, SubjectAccessExport};

    /// Where the subject-access export holds what the erasure changes in each table, or
    /// `exclusions` for a table it names there instead. A table the erasure starts to change needs
    /// a line here, and the line a member of the export (CRM-R20, CRM-T508).
    const EXPORTED_AS: &[(&str, &str)] = &[
        ("activities", "activities"),
        ("attachments", "attachments"),
        ("contact_consents", "consent_states"),
        ("contact_employments", "employments"),
        ("contact_merges", "exclusions"),
        ("contacts", "merged_contacts"),
        ("custom_field_values", "custom_fields"),
        ("duplicate_deferrals", "duplicate_deferrals"),
        ("email_suppressions", "email_suppressions"),
        ("employment_last_events", "employment_last_events"),
        ("engagement_exercise_participants", "engagement_exercises"),
        ("event_outbox", "exclusions"),
        ("external_links", "external_links"),
        ("form_submissions", "form_submissions"),
        ("leads", "leads"),
        ("link_tokens", "exclusions"),
        ("notifications", "notifications"),
        ("taggings", "tags"),
        ("ticket_movements", "ticket_movements"),
        ("ticket_theme_assignments", "ticket_themes"),
        ("tickets", "tickets"),
        ("webhook_deliveries", "exclusions"),
        ("working_group_members", "working_groups"),
        ("workflow_runs", "workflow_runs"),
    ];

    /// The tables named by the `UPDATE` and `DELETE FROM` statements that begin a string in `source`.
    fn changed(source: &str) -> Vec<String> {
        ["\"UPDATE ", "\"DELETE FROM "]
            .iter()
            .flat_map(|opening| source.split(opening).skip(1))
            .map(|rest| {
                rest.chars()
                    .take_while(|c| c.is_ascii_lowercase() || *c == '_')
                    .collect()
            })
            .collect()
    }

    #[test]
    fn the_export_answers_for_every_table_the_erasure_changes() {
        let source = include_str!("privacy.rs");
        let from = source.find("async fn erase_attached").unwrap();
        let to = source.find("async fn asked_not_to_be_contacted").unwrap();
        let mut tables = changed(&source[from..to]);
        tables.extend(changed(&format!(
            "\"{}",
            crate::controllers::custom_fields::erase_sql(uuid::Uuid::nil())
        )));
        assert!(tables.len() > 15, "{ERASED}: the scan found {tables:?}");
        // Changed through other modules, so not seen by the scan.
        for elsewhere in ["attachments", "taggings", "employment_last_events"] {
            tables.push(elsewhere.to_string());
        }
        let schema = serde_json::to_value(schemars::schema_for!(SubjectAccessExport)).unwrap();
        for table in tables {
            let (_, member) = EXPORTED_AS
                .iter()
                .find(|(name, _)| *name == table)
                .unwrap_or_else(|| panic!("the export does not answer for {table}"));
            assert!(
                !schema["properties"][*member].is_null(),
                "{table}: the export has no {member}"
            );
        }
    }
}
