//! Counts of activities that leave out those on records the caller may not read (CRM-T321; the
//! owner's decision of 2026-11-26 on counts), as the activity feed does.

use std::collections::BTreeMap;

use axa::prelude::*;
use sqlx::PgPool;

use crate::arith::OrOverflow;
use crate::auth::{self, MaybeAuthUser};
use crate::time::Timestamp;

/// The live activities from `from` up to `to` (or without end), counted by kind.
///
/// Counted by the few columns the decisions read, so one statement and one decision per
/// combination serve however many activities there are. An activity whose record is gone is left
/// out, as no decision can be made on it. With enforcement off every activity counts.
///
/// # Errors
///
/// When the statement fails or a count does not fit.
pub async fn by_kind(
    pool: &PgPool,
    caller: &MaybeAuthUser,
    from: Timestamp,
    to: Option<Timestamp>,
) -> Result<BTreeMap<String, i64>> {
    let rows = sqlx::query!(
        "SELECT a.kind, \
           (c.pid IS NOT NULL OR d.pid IS NOT NULL OR l.pid IS NOT NULL OR t.pid IS NOT NULL \
             OR o.pid IS NOT NULL) AS \"found!\", \
           COALESCE(c.owner_ref, d.owner_ref, l.owner_ref, t.assignee_ref, o.owner_ref) AS owner_ref, \
           COALESCE(c.status, l.status, t.status, CASE WHEN d.pid IS NULL THEN NULL \
             WHEN d.closed_at IS NULL THEN 'open' WHEN d.won THEN 'won' ELSE 'lost' END) AS status, \
           l.source AS \"source?\", t.priority AS \"priority?\", t.channel AS \"channel?\", \
           t.team AS \"team?\", o.tier AS \"tier?\", \
           count(*) AS \"n!\" \
         FROM activities a \
         LEFT JOIN contacts c ON a.subject_kind = 'contact' AND c.pid = a.subject_pid \
           AND c.deleted_at IS NULL \
         LEFT JOIN deals d ON a.subject_kind = 'deal' AND d.pid = a.subject_pid \
           AND d.deleted_at IS NULL \
         LEFT JOIN leads l ON a.subject_kind = 'lead' AND l.pid = a.subject_pid \
           AND l.deleted_at IS NULL \
         LEFT JOIN tickets t ON a.subject_kind = 'ticket' AND t.pid = a.subject_pid \
           AND t.deleted_at IS NULL \
         LEFT JOIN accounts o ON a.subject_kind = 'account' AND o.pid = a.subject_pid \
           AND o.deleted_at IS NULL \
         WHERE a.deleted_at IS NULL AND a.occurred_at >= $1 \
           AND ($2::timestamptz IS NULL OR a.occurred_at <= $2) \
         GROUP BY 1, 2, 3, 4, 5, 6, 7, 8, 9",
        from,
        to as _,
    )
    .fetch_all(pool)
    .await?;
    let enforced = auth::require_auth();
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    for row in rows {
        if enforced {
            let attrs = auth::record_attrs_of(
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
            let may_read = row.found
                && auth::authorize_record(caller, authentication_verifier::Action::Read, &attrs)
                    .is_ok();
            if !may_read {
                continue;
            }
        }
        let slot = counts.entry(row.kind).or_insert(0);
        *slot = slot.checked_add(row.n).or_overflow("activity_count")?;
    }
    Ok(counts)
}
