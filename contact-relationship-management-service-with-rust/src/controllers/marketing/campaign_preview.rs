//! Pre-run email consent counts (CRM-R8). No address lookup or delivery claims.

use std::collections::BTreeMap;

use axa::prelude::*;
use schemars::JsonSchema;
use serde::Serialize;

use super::{campaign, segment, unprocessable};
use crate::arith::Tally;
use crate::auth::MaybeAuthUser;
use crate::controllers::{PidPath, organization};
use crate::models::{deliveries, rows};
use crate::rules::{consent_regime as regime, periods};
use crate::{clock, consent_profiles, db};

#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct CampaignPreview {
    as_of: crate::time::Date,
    time_zone: String,
    purpose: String,
    /// Visible segment members after both suppression checks.
    count: usize,
    suppressed: usize,
    groups: Vec<ConsentGroup>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct ConsentGroup {
    consent_jurisdiction: Option<String>,
    basis: &'static str,
    regime: &'static str,
    profile_code: Option<String>,
    profile_seq: Option<i64>,
    profile_status: Option<&'static str>,
    unacknowledged_regime: Option<&'static str>,
    missing_sender_setting: Option<&'static str>,
    count: usize,
}

/// Resolve each jurisdiction and consent basis once under the campaign's purpose and
/// jurisdiction profile (CRM-D21).
#[debug_handler]
pub(super) async fn preview(
    State(ctx): State<AppContext>,
    caller: MaybeAuthUser,
    PidPath(pid): PidPath,
) -> Result<Response> {
    let pool = db::pool(&ctx);
    let campaign = campaign::find_campaign(pool, pid).await?;
    if !matches!(campaign.status.as_str(), "draft" | "scheduled")
        || campaign::audience_fixed(pool, pid).await?
    {
        return Err(unprocessable(
            "preview is available only before the first run",
        ));
    }
    let segment_pid = campaign
        .segment_pid
        .ok_or_else(|| unprocessable("campaign has no segment"))?;
    let segment = rows::segment(pool, segment_pid)
        .await?
        .ok_or(Error::NotFound)?;
    let audience = segment::preview_contacts_with_decisions(
        pool,
        &segment,
        &campaign.purpose,
        campaign.consent_jurisdiction.as_deref(),
        &caller,
    )
    .await?;
    let contacts_only: Vec<_> = audience.iter().map(|(c, _)| c.clone()).collect();
    let suppressed = deliveries::suppressed_among(pool, &contacts_only).await?;
    let profiles = consent_profiles::load(&mut *pool.acquire().await?).await?;
    let (calendar, sender) = organization::mail_settings(pool).await?;
    let day = periods::today_in(clock::now(), &calendar.zone);
    let mut counts: BTreeMap<(Option<String>, &'static str), usize> = BTreeMap::new();
    let mut count = 0_usize;
    for (contact, decision) in &audience {
        let Ok(basis) = &decision.outcome else {
            continue;
        };
        // Sender requirements apply to the whole initial selection, even if
        // a particular code's contacts are all suppressed (see check_sender).
        let n = counts
            .entry((decision.code.clone(), basis.as_str()))
            .or_insert(0_usize);
        if !suppressed.contains(&contact.pid) {
            *n = n.tally(1);
            count = count.tally(1);
        }
    }
    let groups = counts
        .into_iter()
        .map(|((code, basis), count)| {
            let rules = profiles.rules(regime::SEND_CHANNEL, code.as_deref(), day);
            let profile = rules.regime_from.as_ref();
            ConsentGroup {
                consent_jurisdiction: code.clone(),
                basis,
                regime: rules.regime.as_str(),
                profile_code: profile.map(|row| row.code.clone()),
                profile_seq: profile.map(|row| row.seq),
                profile_status: profile.map(|row| row.status.as_str()),
                unacknowledged_regime: rules.unacknowledged.map(regime::Regime::as_str),
                missing_sender_setting: sender
                    .missing(&profiles.message_rules(code.as_deref(), day)),
                count,
            }
        })
        .collect();
    format::json(CampaignPreview {
        as_of: day,
        time_zone: periods::zone_name(&calendar.zone).to_owned(),
        purpose: campaign.purpose,
        count,
        suppressed: suppressed.len(),
        groups,
    })
}
