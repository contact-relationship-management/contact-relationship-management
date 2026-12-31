//! Supervised, customer-approved, time-limited supplier support grants (CRM-T280, CRM-R103).
//!
//! Built alongside [`crate::break_glass`], with customer approval before activation:
//! - A support staff member requests a grant with a ticket reference, a written reason (20 to 500
//!   characters), a requested duration (default 240 minutes / 4 hours, max 480 minutes / 8 hours —
//!   one working day), and an optional vetting/country claim. Requesting grants **zero** access.
//! - A named customer administrator (never the requester) approves the grant, setting `approved_at`
//!   and `expires_at` and activating `env.support_grant=true` for the requester.
//! - Either side (the requester or a customer administrator) can revoke an active or pending grant
//!   early, immediately clearing it from the live registry.
//! - Viewing a specific record's sensitive content requires a second approval naming `(entity,
//!   entity_pid)` on an active grant.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::arith::Tally;
use crate::time::Timestamp;
use jiff::SignedDuration;
use uuid::Uuid;

/// Shortest acceptable written reason.
pub const MIN_REASON_CHARS: usize = 20;
/// Longest accepted reason.
pub const MAX_REASON_CHARS: usize = 500;
/// Default duration in minutes (half a working day).
pub const DEFAULT_MINUTES: i64 = 240;
/// Longest grant duration in minutes (one 8-hour working day).
pub const MAX_MINUTES: i64 = 480;
/// Longest ticket reference length.
pub const MAX_TICKET_REF_CHARS: usize = 128;
/// Entities that may be named in a per-record second approval.
pub const APPROVABLE_ENTITIES: &[&str] = &["account", "contact", "deal", "lead", "ticket"];

/// Why a support-grant request is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RequestError {
    /// Missing or overly long ticket reference.
    #[error("ticket_ref must be non-empty and at most {MAX_TICKET_REF_CHARS} characters")]
    InvalidTicketRef,
    /// Reason shorter than [`MIN_REASON_CHARS`].
    #[error("reason must be at least {MIN_REASON_CHARS} characters; say why the access is needed")]
    ReasonTooShort,
    /// Reason longer than [`MAX_REASON_CHARS`].
    #[error("reason must be at most {MAX_REASON_CHARS} characters")]
    ReasonTooLong,
    /// Duration outside `1..=`[`MAX_MINUTES`].
    #[error("minutes must be between 1 and {MAX_MINUTES}")]
    MinutesOutOfRange,
    /// Vetting claim exceeds limit.
    #[error("vetting_claim must be at most {MAX_REASON_CHARS} characters")]
    VettingTooLong,
}

impl RequestError {
    /// The request field this error is about.
    #[must_use]
    pub const fn field(&self) -> &'static str {
        match self {
            Self::InvalidTicketRef => "ticket_ref",
            Self::ReasonTooShort | Self::ReasonTooLong => "reason",
            Self::MinutesOutOfRange => "minutes",
            Self::VettingTooLong => "vetting_claim",
        }
    }
}

/// Why an approval or per-record approval is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApprovalError {
    /// The requester cannot approve their own support grant.
    #[error("a support grant must be approved by someone other than the requester")]
    SelfApproval,
    /// Entity is not in [`APPROVABLE_ENTITIES`].
    #[error("entity must be one of: account, contact, deal, lead, ticket")]
    InvalidEntity,
    /// Reason is too short or too long.
    #[error("reason must be between {MIN_REASON_CHARS} and {MAX_REASON_CHARS} characters")]
    InvalidReason,
}

/// Validated support grant request inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedRequest {
    /// Trimmed ticket reference.
    pub ticket_ref: String,
    /// Trimmed reason.
    pub reason: String,
    /// Duration in minutes (`1..=MAX_MINUTES`).
    pub minutes: i64,
    /// Optional trimmed vetting/location claim (recorded, not verified by software).
    pub vetting_claim: Option<String>,
}

/// Validate a support grant request.
///
/// # Errors
///
/// Returns [`RequestError`] describing the invalid field.
pub fn validate_request(
    ticket_ref: &str,
    reason: &str,
    minutes: Option<i64>,
    vetting_claim: Option<&str>,
) -> Result<ValidatedRequest, RequestError> {
    let ticket_ref = ticket_ref.trim();
    if ticket_ref.is_empty() || ticket_ref.chars().count() > MAX_TICKET_REF_CHARS {
        return Err(RequestError::InvalidTicketRef);
    }
    let reason = reason.trim();
    let len = reason.chars().count();
    if len < MIN_REASON_CHARS {
        return Err(RequestError::ReasonTooShort);
    }
    if len > MAX_REASON_CHARS {
        return Err(RequestError::ReasonTooLong);
    }
    let minutes = minutes.unwrap_or(DEFAULT_MINUTES);
    if !(1..=MAX_MINUTES).contains(&minutes) {
        return Err(RequestError::MinutesOutOfRange);
    }
    let vetting_claim = vetting_claim
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(claim) = &vetting_claim
        && claim.chars().count() > MAX_REASON_CHARS
    {
        return Err(RequestError::VettingTooLong);
    }
    Ok(ValidatedRequest {
        ticket_ref: ticket_ref.to_string(),
        reason: reason.to_string(),
        minutes,
        vetting_claim,
    })
}

/// Validate that the approver is not the requester.
///
/// # Errors
///
/// [`ApprovalError::SelfApproval`] when `requester == approver`.
pub fn validate_approval(requester: &str, approver: &str) -> Result<(), ApprovalError> {
    if requester == approver {
        return Err(ApprovalError::SelfApproval);
    }
    Ok(())
}

/// Validate a per-record second approval on an active support grant.
///
/// # Errors
///
/// [`ApprovalError`] on self-approval, unknown entity, or invalid reason length.
pub fn validate_record_approval(
    requester: &str,
    approver: &str,
    entity: &str,
    reason: &str,
) -> Result<String, ApprovalError> {
    validate_approval(requester, approver)?;
    if !APPROVABLE_ENTITIES.contains(&entity) {
        return Err(ApprovalError::InvalidEntity);
    }
    let reason = reason.trim();
    let len = reason.chars().count();
    if !(MIN_REASON_CHARS..=MAX_REASON_CHARS).contains(&len) {
        return Err(ApprovalError::InvalidReason);
    }
    Ok(reason.to_string())
}

/// Expiry of a grant approved at `now`.
#[must_use]
pub fn expiry(now: Timestamp, minutes: i64) -> Option<Timestamp> {
    now.checked_add(SignedDuration::from_mins(minutes))
}

/// In-process cache of live, approved, unrevoked support grants and per-record approvals.
#[derive(Debug, Default)]
pub struct Registry {
    live: Mutex<Live>,
}

#[derive(Debug, Default)]
struct Live {
    /// `requester -> latest active expires_at`
    grants: HashMap<String, Timestamp>,
    /// `(requester, entity, entity_pid) -> expires_at`
    records: HashMap<(String, String, Uuid), Timestamp>,
    /// How many revocations this process has seen, so that what was read before one is not put
    /// back after it.
    revocations: u64,
}

impl Registry {
    fn lock(&self) -> MutexGuard<'_, Live> {
        self.live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Record an approved grant for `requester` until `expires_at`.
    pub fn approve(&self, requester: &str, expires_at: Timestamp) {
        self.lock()
            .grants
            .entry(requester.to_string())
            .and_modify(|prev| {
                if expires_at > *prev {
                    *prev = expires_at;
                }
            })
            .or_insert(expires_at);
    }

    /// Record a per-record second approval for `requester` until `expires_at`.
    pub fn approve_record(
        &self,
        requester: &str,
        entity: &str,
        entity_pid: Uuid,
        expires_at: Timestamp,
    ) {
        self.lock().records.insert(
            (requester.to_string(), entity.to_string(), entity_pid),
            expires_at,
        );
    }

    /// Replace the live caches with the database's active snapshot.
    pub fn replace(
        &self,
        grants: HashMap<String, Timestamp>,
        records: HashMap<(String, String, Uuid), Timestamp>,
    ) {
        let mut live = self.lock();
        live.grants = grants;
        live.records = records;
    }

    /// Forget everything `requester` was granted, at once.
    pub fn revoke(&self, requester: &str) {
        let mut live = self.lock();
        live.revocations = live.revocations.tally(1);
        live.grants.remove(requester);
        live.records.retain(|(who, _, _), _| who != requester);
    }

    /// The revocations seen so far: taken before the database is read, for [`Self::replace_after`].
    #[must_use]
    pub fn revocations(&self) -> u64 {
        self.lock().revocations
    }

    /// [`Self::replace`] with a snapshot read when `revocations` had been seen. A revocation since
    /// makes the snapshot too old, and nothing changes.
    pub fn replace_after(
        &self,
        revocations: u64,
        grants: HashMap<String, Timestamp>,
        records: HashMap<(String, String, Uuid), Timestamp>,
    ) {
        let mut live = self.lock();
        if live.revocations == revocations {
            live.grants = grants;
            live.records = records;
        }
    }

    /// Whether `requester` holds a live, approved, unrevoked support grant at `now`.
    #[must_use]
    pub fn active(&self, requester: &str, now: Timestamp) -> bool {
        self.lock()
            .grants
            .get(requester)
            .is_some_and(|exp| *exp > now)
    }

    /// Whether `requester` has an active per-record second approval for `(entity, entity_pid)`.
    #[must_use]
    pub fn record_approved(
        &self,
        requester: &str,
        entity: &str,
        entity_pid: Uuid,
        now: Timestamp,
    ) -> bool {
        self.lock()
            .records
            .get(&(requester.to_string(), entity.to_string(), entity_pid))
            .is_some_and(|exp| *exp > now)
    }
}

/// Process-wide live support-grant registry.
#[must_use]
pub fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(Registry::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_validation_enforces_ticket_reason_and_working_day_cap() {
        assert_eq!(
            validate_request("   ", "Investigating broken webhook delivery", None, None),
            Err(RequestError::InvalidTicketRef)
        );
        assert_eq!(
            validate_request(
                &"T".repeat(MAX_TICKET_REF_CHARS + 1),
                "Investigating broken webhook delivery",
                None,
                None,
            ),
            Err(RequestError::InvalidTicketRef)
        );
        assert_eq!(
            validate_request("SUP-1", "too short", None, None),
            Err(RequestError::ReasonTooShort)
        );
        assert_eq!(
            validate_request("SUP-1", &"r".repeat(MAX_REASON_CHARS + 1), None, None),
            Err(RequestError::ReasonTooLong)
        );
        assert_eq!(
            validate_request(
                "SUP-1",
                "Investigating broken webhook delivery",
                Some(0),
                None
            ),
            Err(RequestError::MinutesOutOfRange)
        );
        assert_eq!(
            validate_request(
                "SUP-1",
                "Investigating broken webhook delivery",
                Some(MAX_MINUTES + 1),
                None,
            ),
            Err(RequestError::MinutesOutOfRange)
        );
        assert_eq!(
            validate_request(
                "SUP-1",
                "Investigating broken webhook delivery",
                Some(60),
                Some(&"v".repeat(MAX_REASON_CHARS + 1)),
            ),
            Err(RequestError::VettingTooLong)
        );
        assert_eq!(RequestError::InvalidTicketRef.field(), "ticket_ref");
        assert_eq!(RequestError::ReasonTooShort.field(), "reason");
        assert_eq!(RequestError::ReasonTooLong.field(), "reason");
        assert_eq!(RequestError::MinutesOutOfRange.field(), "minutes");
        assert_eq!(RequestError::VettingTooLong.field(), "vetting_claim");

        let ok = validate_request(
            " SUP-42 ",
            " Investigating webhook signature mismatch with customer ",
            None,
            Some(" UK vetted "),
        )
        .expect("valid request");
        assert_eq!(ok.ticket_ref, "SUP-42");
        assert_eq!(ok.minutes, DEFAULT_MINUTES);
        assert_eq!(ok.vetting_claim.as_deref(), Some("UK vetted"));

        // Exact duration boundaries and whitespace-only vetting claim normalized to None.
        let min_bound = validate_request(
            "SUP-43",
            "Investigating webhook signature mismatch",
            Some(1),
            Some("   "),
        )
        .expect("1 minute boundary");
        assert_eq!(min_bound.minutes, 1);
        assert_eq!(min_bound.vetting_claim, None);
        let max_bound = validate_request(
            "SUP-44",
            "Investigating webhook signature mismatch",
            Some(MAX_MINUTES),
            None,
        )
        .expect("max minutes boundary");
        assert_eq!(max_bound.minutes, MAX_MINUTES);
    }

    #[test]
    fn self_approval_and_unknown_entity_are_refused() {
        assert_eq!(
            validate_approval("sup-1", "sup-1"),
            Err(ApprovalError::SelfApproval)
        );
        assert!(validate_approval("sup-1", "cust-admin").is_ok());
        assert_eq!(
            validate_record_approval(
                "sup-1",
                "sup-1",
                "ticket",
                "Customer asked us to inspect this record"
            ),
            Err(ApprovalError::SelfApproval)
        );
        assert_eq!(
            validate_record_approval(
                "sup-1",
                "cust-admin",
                "unknown",
                "Customer asked us to inspect this record"
            ),
            Err(ApprovalError::InvalidEntity)
        );
        assert_eq!(
            validate_record_approval("sup-1", "cust-admin", "ticket", "too short"),
            Err(ApprovalError::InvalidReason)
        );
        assert_eq!(
            validate_record_approval(
                "sup-1",
                "cust-admin",
                "ticket",
                &"r".repeat(MAX_REASON_CHARS + 1),
            ),
            Err(ApprovalError::InvalidReason)
        );
        for entity in APPROVABLE_ENTITIES {
            assert_eq!(
                validate_record_approval(
                    "sup-1",
                    "cust-admin",
                    entity,
                    "  Customer asked us to inspect this record  ",
                )
                .expect("approvable entity"),
                "Customer asked us to inspect this record"
            );
        }
    }

    #[test]
    fn registry_tracks_grant_and_record_approval_expiry() {
        let reg = Registry::default();
        let now = crate::clock::now();
        let soon = expiry(now, 30).expect("soon expiry");
        let later = expiry(now, 120).expect("later expiry");
        let mid = expiry(now, 60).expect("mid expiry");
        let past = now.checked_sub_days(1).expect("past");
        let pid = Uuid::new_v4();
        assert!(!reg.active("sup-1", now));
        reg.approve("sup-1", soon);
        assert!(reg.active("sup-1", now));
        // Extending with a later expiry advances the grant; an earlier expiry does not shrink it.
        reg.approve("sup-1", later);
        reg.approve("sup-1", soon);
        assert!(reg.active("sup-1", mid));
        reg.approve_record("sup-1", "ticket", pid, later);
        assert!(reg.record_approved("sup-1", "ticket", pid, now));
        reg.replace(HashMap::from([("sup-1".into(), past)]), HashMap::new());
        assert!(!reg.active("sup-1", now));
        assert!(!reg.record_approved("sup-1", "ticket", pid, now));
    }

    #[test]
    fn a_revocation_drops_everything_at_once_and_an_older_snapshot_cannot_put_it_back() {
        let reg = Registry::default();
        let now = crate::clock::now();
        let later = expiry(now, 30).expect("later expiry");
        let pid = Uuid::new_v4();
        let snapshot = || HashMap::from([("sup-1".to_string(), later)]);
        reg.approve("sup-1", later);
        reg.approve_record("sup-1", "ticket", pid, later);
        reg.approve("sup-2", later);
        let seen = reg.revocations();
        reg.revoke("sup-1");
        assert!(!reg.active("sup-1", now));
        assert!(!reg.record_approved("sup-1", "ticket", pid, now));
        assert!(reg.active("sup-2", now));
        reg.replace_after(seen, snapshot(), HashMap::new());
        assert!(!reg.active("sup-1", now));
        reg.replace_after(reg.revocations(), snapshot(), HashMap::new());
        assert!(reg.active("sup-1", now));
    }
}
