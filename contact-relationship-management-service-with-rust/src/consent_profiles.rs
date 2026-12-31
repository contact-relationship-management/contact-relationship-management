//! Consent profiles in the database (CRM-T166, CRM-D21): loading the codes, rows and acknowledgements, the evidence
//! a looser regime rests on, the purposes, and the one decision every send path makes. The rules themselves are the
//! pure `rules::consent_regime`; this module only reads what they need.
//!
//! **No profile is today's rule.** When no row applies to a recipient the decision is opt-in, and no evidence is
//! read: only `granted` sends.
//!
//! On `sqlx` since CRM-T215 (CRM-D24).

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::time::{Date, Timestamp};
use serde::Serialize;
use sqlx::{PgConnection, PgExecutor, PgPool};
use uuid::Uuid;

use crate::models::_entities::contacts;
use crate::rules::consent_regime::{
    self as regime, Acknowledgement, Basis, Blocked, Layer, Link, MessageRules, Regime, Row, Rules,
    Status, Step,
};

/// A write transaction keeps the selected code registered until commit.
pub(crate) async fn registered_jurisdiction<'e>(
    db: impl PgExecutor<'e>,
    code: &str,
) -> Result<bool, sqlx::Error> {
    if !regime::valid_code(code) {
        return Ok(false);
    }
    Ok(sqlx::query_scalar!(
        "SELECT code FROM consent_jurisdictions WHERE code = $1 FOR KEY SHARE",
        code,
    )
    .fetch_optional(db)
    .await?
    .is_some())
}

/// Everything the resolver needs, read once per send or preview.
#[derive(Debug, Clone, Default)]
pub struct Loaded {
    /// The codes the organization keeps.
    pub links: Vec<Link>,
    /// Every profile row.
    pub rows: Vec<Row>,
    /// Every acknowledgement.
    pub acks: Vec<Acknowledgement>,
}

/// Read the codes, rows and acknowledgements. A stored row whose value no longer fits the registry is skipped.
///
/// # Errors
///
/// A database error.
pub async fn load(db: &mut PgConnection) -> Result<Loaded, sqlx::Error> {
    let mut loaded = Loaded::default();
    for row in sqlx::query!("SELECT code, layer, parent FROM consent_jurisdictions ORDER BY code")
        .fetch_all(&mut *db)
        .await?
    {
        loaded.links.push(Link {
            code: row.code,
            layer: Layer::parse(&row.layer).unwrap_or(Layer::National),
            parent: row.parent,
        });
    }
    for row in sqlx::query!(
        "SELECT id, code, key, value, effective_from, effective_to, source, status \
         FROM consent_profile_rows ORDER BY id"
    )
    .fetch_all(&mut *db)
    .await?
    {
        let (Ok(value), Some(status)) = (
            regime::validate(&row.key, &row.value),
            Status::parse(&row.status),
        ) else {
            continue;
        };
        loaded.rows.push(Row {
            code: row.code,
            key: row.key,
            value,
            effective_from: row.effective_from,
            effective_to: row.effective_to,
            source: row.source,
            status,
            seq: row.id,
        });
    }
    for row in sqlx::query!(
        "SELECT code, max(through_id) AS \"through_id!\" FROM consent_profile_acknowledgements \
         GROUP BY code"
    )
    .fetch_all(&mut *db)
    .await?
    {
        loaded.acks.push(Acknowledgement {
            code: row.code,
            through_seq: row.through_id,
        });
    }
    Ok(loaded)
}

impl Loaded {
    /// The chain under `code`. A chain the stored links cannot form (a cycle, a layer out of order) is the code
    /// alone, so its own rows still apply and no parent is guessed.
    #[must_use]
    pub fn chain_for(&self, code: Option<&str>) -> Option<Vec<Step>> {
        let code = code?;
        Some(regime::chain(code, &self.links).unwrap_or_else(|_| {
            vec![Step {
                code: code.to_string(),
                layer: regime::inferred_layer(code),
            }]
        }))
    }

    /// The rules for `channel` under `code` on `as_of`.
    #[must_use]
    pub fn rules(&self, channel: &str, code: Option<&str>, as_of: Date) -> Rules {
        let chain = self.chain_for(code);
        regime::rules_for(channel, chain.as_deref(), &self.rows, &self.acks, as_of)
    }

    /// The message rules under `code` on `as_of`.
    #[must_use]
    pub fn message_rules(&self, code: Option<&str>, as_of: Date) -> MessageRules {
        let chain = self.chain_for(code);
        regime::message_rules(chain.as_deref(), &self.rows, &self.acks, as_of)
    }
}

/// The evidence a looser regime may rest on for `contact` (decisions 5 and 6): won deals naming the contact as
/// primary contact (`won_deal`, at the close), web-form submissions the person confirmed (`inquiry`, for the form's
/// purpose) and tickets the contact is on (`inquiry`, any purpose, at the opening). Anyone can send a form with
/// someone else's address, so one nobody confirmed is no evidence (CRM-T426).
///
/// # Errors
///
/// A database error.
pub async fn evidence<'e>(
    db: impl PgExecutor<'e>,
    contact: Uuid,
) -> Result<Vec<regime::Evidence>, sqlx::Error> {
    Ok(sqlx::query!(
        "SELECT 'won_deal' AS \"kind!\", pid AS \"pid!\", closed_at AS \"at!\", \
           NULL::varchar AS purpose FROM deals \
           WHERE primary_contact_pid = $1 AND won AND closed_at IS NOT NULL AND deleted_at IS NULL \
         UNION ALL \
         SELECT 'inquiry', pid, created_at, purpose FROM form_submissions \
           WHERE contact_pid = $1 AND confirmed_at IS NOT NULL \
         UNION ALL \
         SELECT 'inquiry', pid, opened_at, NULL FROM tickets \
           WHERE contact_pid = $1 AND deleted_at IS NULL",
        contact,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|row| regime::Evidence {
        kind: row.kind,
        pid: row.pid.to_string(),
        at: row.at,
        purpose: row.purpose,
    })
    .collect())
}

/// A purpose, as an administrator keeps it (CRM-D21, "Purposes an administrator edits").
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConsentPurposeDefinition")]
pub struct Purpose {
    /// The key campaigns, sequences and consent name it by.
    pub key: String,
    /// Its place in the list, which a signed link names it by; never reused.
    pub position: i32,
    /// Its name per locale.
    pub names: BTreeMap<String, String>,
    /// Its description per locale.
    pub descriptions: BTreeMap<String, String>,
    /// Whether a new campaign, sequence or preference-page row may name it.
    pub active: bool,
    /// Whether a soft opt-in may apply to it (decision 5).
    pub soft_opt_in_eligible: bool,
}

/// The four built-in consent purposes returned when `consent_purposes` has not yet been
/// customised by an administrator (CRM-D21 / CRM-T166). Kept in code rather than a migration
/// because migrations never insert rows (CRM-R100).
#[must_use]
pub fn default_purposes() -> Vec<Purpose> {
    let mk = |key: &str, position: i32, name: &str, desc: &str| Purpose {
        key: key.to_string(),
        position,
        names: BTreeMap::from([("en".to_string(), name.to_string())]),
        descriptions: BTreeMap::from([("en".to_string(), desc.to_string())]),
        active: true,
        soft_opt_in_eligible: false,
    };
    vec![
        mk(
            "marketing",
            0,
            "Marketing",
            "Promotional and campaign messages",
        ),
        mk("newsletter", 1, "Newsletter", "Periodic news and updates"),
        mk("events", 2, "Events", "Event invitations and announcements"),
        mk(
            "product_updates",
            3,
            "Product updates",
            "Release notes and product changes",
        ),
    ]
}

/// Every purpose, in position order. Falls back to [`default_purposes`] when the table is empty.
///
/// # Errors
///
/// A database error.
pub async fn purposes<'e>(db: impl PgExecutor<'e>) -> Result<Vec<Purpose>, sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT key, position, names, descriptions, active, soft_opt_in_eligible \
         FROM consent_purposes ORDER BY position"
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|row| {
        // Stored text that does not read is corrupt data (RCA-IN-6), not an empty set of words.
        let unreadable = |field: &str| {
            sqlx::Error::Decode(format!("the stored purpose {field} could not be read").into())
        };
        Ok(Purpose {
            key: row.key,
            position: row.position,
            names: serde_json::from_value(row.names).map_err(|_| unreadable("names"))?,
            descriptions: serde_json::from_value(row.descriptions)
                .map_err(|_| unreadable("descriptions"))?,
            active: row.active,
            soft_opt_in_eligible: row.soft_opt_in_eligible,
        })
    })
    .collect::<Result<Vec<_>, sqlx::Error>>()?;
    if rows.is_empty() {
        return Ok(default_purposes());
    }
    Ok(rows)
}

/// The purpose named `key`, if it exists.
///
/// # Errors
///
/// A database error.
pub async fn purpose<'e>(
    db: impl PgExecutor<'e>,
    key: &str,
) -> Result<Option<Purpose>, sqlx::Error> {
    Ok(purposes(db).await?.into_iter().find(|p| p.key == key))
}

/// The purpose at `position` (a signed link's), if it exists.
///
/// # Errors
///
/// A database error.
pub async fn purpose_at<'e>(
    db: impl PgExecutor<'e>,
    position: i32,
) -> Result<Option<Purpose>, sqlx::Error> {
    Ok(purposes(db)
        .await?
        .into_iter()
        .find(|p| p.position == position))
}

/// One send decision: the code and rules it was taken under and its outcome.
#[derive(Debug, Clone)]
pub struct Decision {
    /// The code the recipient is under, if any.
    pub code: Option<String>,
    /// The rules in force.
    pub rules: Rules,
    /// The basis, or why there is none.
    pub outcome: Result<Basis, Blocked>,
}

impl Decision {
    /// Whether the message may be sent.
    #[must_use]
    pub const fn sends(&self) -> bool {
        self.outcome.is_ok()
    }

    /// What a delivery records (CRM-R6): the basis, the code, the regime and the row it came from (with its status
    /// and source), and a regime that could not apply for want of an acknowledgement.
    ///
    /// # Errors
    ///
    /// When a value of the record will not serialize; the record is then not made, and is not
    /// written as `null`.
    pub fn record(&self) -> Result<serde_json::Value, serde_json::Error> {
        let mut out = match &self.outcome {
            Ok(basis) => serde_json::to_value(basis)?,
            Err(blocked) => serde_json::json!({ "blocked": blocked }),
        };
        if let Some(map) = out.as_object_mut() {
            map.insert("consent_jurisdiction".into(), self.code.clone().into());
            map.insert("regime".into(), self.rules.regime.as_str().into());
            map.insert(
                "profile".into(),
                serde_json::to_value(&self.rules.regime_from)?,
            );
            match self.rules.regime {
                Regime::SoftOptIn => {
                    map.insert("window_days".into(), self.rules.window_days.into());
                }
                Regime::Implied => {
                    map.insert(
                        "expiry_days".into(),
                        serde_json::to_value(&self.rules.expiry_days)?,
                    );
                }
                Regime::OptIn | Regime::OptOut => {}
            }
            if let Some(stated) = self.rules.unacknowledged {
                map.insert("unacknowledged_regime".into(), stated.as_str().into());
            }
        }
        Ok(out)
    }
}

/// The contact's state for `purpose` on `channel`. `email` is what [`crate::consents::state_of`] reads; another
/// channel is a `contact_consents` row, none meaning `never`.
///
/// # Errors
///
/// A database error.
pub async fn state_on<'e>(
    db: impl PgExecutor<'e>,
    contact: &contacts::Model,
    purpose: &str,
    channel: &str,
) -> Result<String, sqlx::Error> {
    if channel == regime::SEND_CHANNEL {
        return crate::consents::state_of(db, contact, purpose).await;
    }
    Ok(sqlx::query_scalar!(
        "SELECT state FROM contact_consents WHERE contact_pid = $1 AND purpose = $2 \
         AND channel = $3",
        contact.pid,
        purpose,
        channel,
    )
    .fetch_optional(db)
    .await?
    .unwrap_or_else(|| "never".to_string()))
}

/// Decide whether a message for `purpose` on `channel` may go to `contact`, sent under `send_code` (the campaign's
/// or sequence's), at `now` (`as_of` its day in the organization's zone). A purpose the person withdrew and has not
/// granted since counts as `withdrawn` whatever its state says, under every regime: before CRM-T426 a form or a staff
/// request turned a withdrawal into `pending`. Evidence is read only when the regime is looser than opt-in and the
/// state is one evidence can help.
///
/// # Errors
///
/// A database error.
#[expect(
    clippy::too_many_arguments,
    reason = "the decision's inputs, each named in the design"
)]
pub async fn decide(
    db: &mut PgConnection,
    loaded: &Loaded,
    contact: &contacts::Model,
    purpose: &str,
    channel: &str,
    send_code: Option<&str>,
    now: Timestamp,
    as_of: Date,
) -> Result<Decision, sqlx::Error> {
    let mut state = state_on(&mut *db, contact, purpose, channel).await?;
    if matches!(state.as_str(), "never" | "pending")
        && crate::consents::withdrawal_in_force(&mut *db, contact.pid, purpose, channel).await?
    {
        state = "withdrawn".to_string();
    }
    let code = regime::applicable_code(contact.consent_jurisdiction.as_deref(), send_code)
        .map(ToString::to_string);
    let rules = loaded.rules(channel, code.as_deref(), as_of);
    let needs_evidence = matches!(rules.regime, Regime::SoftOptIn | Regime::Implied)
        && matches!(state.as_str(), "never" | "pending");
    let (eligible, evidence) = if needs_evidence {
        (
            crate::consent_profiles::purpose(&mut *db, purpose)
                .await?
                .is_some_and(|p| p.soft_opt_in_eligible),
            evidence(&mut *db, contact.pid).await?,
        )
    } else {
        (false, Vec::new())
    };
    let outcome = regime::basis(&rules, &state, purpose, eligible, &evidence, now);
    Ok(Decision {
        code,
        rules,
        outcome,
    })
}

async fn load_evidence_many(
    pool: &PgPool,
    contact_pids: &[Uuid],
) -> Result<HashMap<Uuid, Vec<regime::Evidence>>, sqlx::Error> {
    let mut map: HashMap<Uuid, Vec<regime::Evidence>> = HashMap::new();
    for row in sqlx::query!(
        "SELECT primary_contact_pid AS \"contact_pid!\", 'won_deal' AS \"kind!\", \
           pid AS \"pid!\", closed_at AS \"at!\", NULL::varchar AS purpose \
         FROM deals \
         WHERE primary_contact_pid = ANY($1) AND won AND closed_at IS NOT NULL \
           AND deleted_at IS NULL \
         UNION ALL \
         SELECT contact_pid AS \"contact_pid!\", 'inquiry', pid, created_at, purpose \
         FROM form_submissions \
         WHERE contact_pid = ANY($1) AND confirmed_at IS NOT NULL \
         UNION ALL \
         SELECT contact_pid AS \"contact_pid!\", 'inquiry', pid, opened_at, NULL \
         FROM tickets \
         WHERE contact_pid = ANY($1) AND deleted_at IS NULL",
        contact_pids,
    )
    .fetch_all(pool)
    .await?
    {
        map.entry(row.contact_pid)
            .or_default()
            .push(regime::Evidence {
                kind: row.kind,
                pid: row.pid.to_string(),
                at: row.at,
                purpose: row.purpose,
            });
    }
    Ok(map)
}

async fn load_states_many(
    pool: &PgPool,
    contacts: &[contacts::Model],
    purpose: &str,
    channel: &str,
) -> Result<Vec<String>, sqlx::Error> {
    let pids: Vec<Uuid> = contacts.iter().map(|c| c.pid).collect();
    let use_contact_column =
        channel == regime::SEND_CHANNEL && purpose == crate::rules::tokens::DEFAULT_PURPOSE;
    let stored_states: HashMap<Uuid, String> = if use_contact_column {
        HashMap::new()
    } else {
        sqlx::query!(
            "SELECT contact_pid, state FROM contact_consents \
             WHERE contact_pid = ANY($1) AND purpose = $2 AND channel = $3",
            &pids,
            purpose,
            channel,
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| (row.contact_pid, row.state))
        .collect()
    };
    let mut states: Vec<String> = contacts
        .iter()
        .map(|c| {
            if use_contact_column {
                c.marketing_consent.clone()
            } else {
                stored_states
                    .get(&c.pid)
                    .cloned()
                    .unwrap_or_else(|| "never".to_string())
            }
        })
        .collect();

    let check_withdrawn_pids: Vec<Uuid> = contacts
        .iter()
        .zip(&states)
        .filter(|(_, state)| matches!(state.as_str(), "never" | "pending"))
        .map(|(c, _)| c.pid)
        .collect();
    if !check_withdrawn_pids.is_empty() {
        let withdrawn: HashSet<Uuid> = sqlx::query!(
            "SELECT DISTINCT ON (contact_pid) contact_pid, (action = 'withdrawn') AS \"withdrawn!\" \
             FROM consent_events \
             WHERE contact_pid = ANY($1) AND purpose = $2 AND channel = $3 \
               AND action IN ('granted', 'withdrawn') \
             ORDER BY contact_pid, occurred_at DESC, id DESC",
            &check_withdrawn_pids,
            purpose,
            channel,
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .filter(|row| row.withdrawn)
        .map(|row| row.contact_pid)
        .collect();
        for (contact, state) in contacts.iter().zip(&mut states) {
            if matches!(state.as_str(), "never" | "pending") && withdrawn.contains(&contact.pid) {
                *state = "withdrawn".to_string();
            }
        }
    }
    Ok(states)
}

/// Batch version of [`decide`] with a fixed query count regardless of audience size (CRM-T243).
/// Returns one [`Decision`] per contact in `contacts`, in the same order.
///
/// # Errors
///
/// A database error.
#[expect(
    clippy::too_many_arguments,
    reason = "matches decide's inputs, each named in the design"
)]
pub async fn decide_many(
    pool: &PgPool,
    loaded: &Loaded,
    contacts: &[contacts::Model],
    purpose: &str,
    channel: &str,
    send_code: Option<&str>,
    now: Timestamp,
    as_of: Date,
) -> Result<Vec<Decision>, sqlx::Error> {
    use crate::rules::absent::OrEmpty;
    if contacts.is_empty() {
        return Ok(Vec::new());
    }
    let states = load_states_many(pool, contacts, purpose, channel).await?;

    let resolved: Vec<(Option<String>, Rules)> = contacts
        .iter()
        .map(|contact| {
            let code = regime::applicable_code(contact.consent_jurisdiction.as_deref(), send_code)
                .map(ToString::to_string);
            let rules = loaded.rules(channel, code.as_deref(), as_of);
            (code, rules)
        })
        .collect();

    let needs_evidence_pids: Vec<Uuid> = contacts
        .iter()
        .zip(&states)
        .zip(&resolved)
        .filter(|((_, state), (_, rules))| {
            matches!(rules.regime, Regime::SoftOptIn | Regime::Implied)
                && matches!(state.as_str(), "never" | "pending")
        })
        .map(|((c, _), _)| c.pid)
        .collect();

    let (eligible, mut evidence_map) = if needs_evidence_pids.is_empty() {
        (false, HashMap::new())
    } else {
        let eligible = crate::consent_profiles::purpose(pool, purpose)
            .await?
            .is_some_and(|p| p.soft_opt_in_eligible);
        let map = load_evidence_many(pool, &needs_evidence_pids).await?;
        (eligible, map)
    };

    Ok(contacts
        .iter()
        .zip(states)
        .zip(resolved)
        .map(|((contact, state), (code, rules))| {
            let ev = evidence_map.remove(&contact.pid).or_empty();
            let outcome = regime::basis(&rules, &state, purpose, eligible, &ev, now);
            Decision {
                code,
                rules,
                outcome,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(code: &str, key: &str, value: &str, status: Status, from: &str, seq: i64) -> Row {
        let raw = if key.contains("days") {
            serde_json::json!(value.parse::<i64>().unwrap())
        } else {
            serde_json::json!(value)
        };
        Row {
            code: code.into(),
            key: key.into(),
            value: regime::validate(key, &raw).unwrap(),
            effective_from: Date::parse_ymd(from).unwrap(),
            effective_to: None,
            source: "test".into(),
            status,
            seq,
        }
    }

    /// CRM-T509: a row nobody has read or acknowledged can add a requirement or tighten a rule,
    /// never take one away.
    #[test]
    fn a_row_nobody_vouched_for_cannot_loosen_what_an_earlier_row_said() {
        let day = Date::parse_ymd("2026-12-31").unwrap();
        for status in [Status::Example, Status::Unverified] {
            for key in ["message.sender_identification", "message.postal_address"] {
                let mut loaded = Loaded {
                    rows: vec![
                        row("XA", key, "required", Status::Read, "2026-01-01", 1),
                        row("XA", key, "not_required", status, "2026-06-01", 2),
                    ],
                    ..Loaded::default()
                };
                let required = |loaded: &Loaded| {
                    let rules = loaded.message_rules(Some("XA"), day);
                    rules.sender_identification_required || rules.postal_address_required
                };
                assert!(required(&loaded), "{key} {status:?}");
                // Acknowledged, it counts.
                loaded.acks.push(Acknowledgement {
                    code: "XA".into(),
                    through_seq: 2,
                });
                assert!(!required(&loaded), "{key} {status:?} acknowledged");
            }
            // Across two layers, the stricter layer is not replaced by a looser row.
            let loaded = Loaded {
                links: vec![Link {
                    code: "XB-01".into(),
                    layer: Layer::Subnational,
                    parent: Some("XB".into()),
                }],
                rows: vec![
                    row(
                        "XB",
                        "consent.regime.email",
                        "soft_opt_in",
                        Status::Read,
                        "2026-01-01",
                        1,
                    ),
                    row(
                        "XB-01",
                        "consent.regime.email",
                        "opt_in",
                        Status::Read,
                        "2026-01-01",
                        2,
                    ),
                    row(
                        "XB-01",
                        "consent.regime.email",
                        "opt_out",
                        status,
                        "2026-06-01",
                        3,
                    ),
                ],
                ..Loaded::default()
            };
            assert_eq!(
                loaded.rules("email", Some("XB-01"), day).regime,
                Regime::OptIn,
                "{status:?}"
            );
        }
        // A read row may loosen.
        let loaded = Loaded {
            rows: vec![
                row(
                    "XA",
                    "message.postal_address",
                    "required",
                    Status::Read,
                    "2026-01-01",
                    1,
                ),
                row(
                    "XA",
                    "message.postal_address",
                    "not_required",
                    Status::Read,
                    "2026-06-01",
                    2,
                ),
            ],
            ..Loaded::default()
        };
        assert!(
            !loaded
                .message_rules(Some("XA"), day)
                .postal_address_required
        );
    }
}
