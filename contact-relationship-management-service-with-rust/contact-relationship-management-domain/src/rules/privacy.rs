//! Pure rules for subject rights & retention (CRM-R20 / CRM-D14):
//! when erasure is allowed, how the retention horizon is read, and
//! which tables the sweep covers. No I/O.

/// A contact is erasable when it holds no **live commercial
/// engagement**: no open deal naming it primary contact, no open
/// support ticket, and no active nurture enrolment.
///
/// This deliberately does **not** gate on `Contact::status`
/// (`active`/`inactive`), unlike WPM's analogous `erasable(status)`
/// over the employee's employment status. WPM's `status` genuinely
/// transitions through an offboarding lifecycle and is the real
/// lawful-basis signal; CRM's `Contact::status` is set once at
/// creation (always `"active"`) and no endpoint in this crate ever
/// transitions it, so gating on it would refuse erasure forever. The
/// signals below — an open deal, an open ticket, an active nurture
/// enrolment — are the ones that actually change over a contact's
/// lifetime, so they are the real lawful-basis check: each represents
/// live business activity that still needs the contact's identity.
#[must_use]
pub fn erasable(has_open_deal: bool, has_open_ticket: bool, has_active_nurture: bool) -> bool {
    !has_open_deal && !has_open_ticket && !has_active_nurture
}

/// Default retention horizon (days) when `CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS` is unset.
pub const RETENTION_DEFAULT_DAYS: i64 = 365;

/// Horizon floor: a sweep that could run at 0 days would silently turn
/// every soft-delete into a hard-delete (CRM-D14, mirroring WPM-D22).
pub const RETENTION_FLOOR_DAYS: i64 = 30;

/// The retention horizon from the raw setting: the default when it is not set at all, the value when
/// it is a whole number of days at or above the floor, and `None` otherwise. A setting that is blank,
/// not a number or under the floor is invalid and is never raised to the floor (RCA-IN-2).
#[must_use]
pub fn retention_days(raw: Option<&str>) -> Option<i64> {
    horizon(raw, RETENTION_DEFAULT_DAYS, RETENTION_FLOOR_DAYS)
}

/// Default horizon (days) for the event outbox and webhook deliveries, when `CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS`
/// is unset (CRM-R81). They are working records of delivery, not evidence.
pub const EVENT_DEFAULT_DAYS: i64 = 30;
/// Floor for it: a week, so a receiver that was down for a few days can still be retried and
/// investigated before the record of the attempt is gone.
pub const EVENT_FLOOR_DAYS: i64 = 7;

/// Default horizon (days) for email deliveries and events, when `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS` is unset.
pub const MAIL_DEFAULT_DAYS: i64 = 730;
/// Floor for it. An open or click is a touch for attribution, which looks back at most 365 days
/// from a deal's close, so events must outlive that window with room to spare.
pub const MAIL_FLOOR_DAYS: i64 = 400;

/// Whether a supplied retention setting is a whole number of days at or above `floor`. A value that
/// is not is invalid configuration, and start-up refuses it (RCA-IN-4); it is never raised to the floor.
#[must_use]
pub fn valid_horizon(raw: &str, floor: i64) -> bool {
    raw.trim().parse::<i64>().is_ok_and(|days| days >= floor)
}

fn horizon(raw: Option<&str>, default: i64, floor: i64) -> Option<i64> {
    match raw {
        None => Some(default),
        Some(value) => value
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|days| *days >= floor),
    }
}

/// The horizon for the event outbox and webhook deliveries, read as [`retention_days`] is.
#[must_use]
pub fn event_retention_days(raw: Option<&str>) -> Option<i64> {
    horizon(raw, EVENT_DEFAULT_DAYS, EVENT_FLOOR_DAYS)
}

/// The horizon for email deliveries and events, read the same way.
#[must_use]
pub fn mail_retention_days(raw: Option<&str>) -> Option<i64> {
    horizon(raw, MAIL_DEFAULT_DAYS, MAIL_FLOOR_DAYS)
}

/// Whose a retention default is (CRM-T165, CRM-D19): the shape of the workforce planning app's
/// `default_from` (WPM-T384), so the three apps say it alike. `regime` is a jurisdiction code when
/// a default is taken from one jurisdiction's law, and `None` when it is no jurisdiction's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub struct DefaultFrom {
    /// The jurisdiction whose value it is; absent when it is no jurisdiction's.
    pub regime: Option<&'static str>,
    /// What the value rests on.
    pub reference: &'static str,
    /// `read` (checked against the whole text of its source), `unverified` (modelled on a source
    /// not checked in full), `example` (a worked case in one regime's shape) or `starting_point`
    /// (no regime's value: the deployer sets its own).
    pub status: &'static str,
}

/// One retention setting, its default and floor, and whose the default is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionDefault {
    /// The environment setting.
    pub setting: &'static str,
    /// The default when it is unset, in days.
    pub default_days: i64,
    /// The least value a setting may have, in days; start-up refuses a lower one (RCA-IN-4).
    pub floor_days: i64,
    /// Whose the default is.
    pub default_from: DefaultFrom,
}

/// The three retention settings. None of the defaults is any jurisdiction's value: each is a
/// starting point the project chose, and a deployer sets its own from its retention schedule and
/// the law that applies to it (`spec/regulatory.md`, the register by region).
pub const RETENTION_DEFAULTS: [RetentionDefault; 3] = [
    RetentionDefault {
        setting: "CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS",
        default_days: RETENTION_DEFAULT_DAYS,
        floor_days: RETENTION_FLOOR_DAYS,
        default_from: DefaultFrom {
            regime: None,
            reference: "a starting point chosen by the project (CRM-D14): soft-deleted rows are kept \
                        a year; the floor keeps a sweep from turning every soft-delete into a hard \
                        delete. No jurisdiction's retention period",
            status: "starting_point",
        },
    },
    RetentionDefault {
        setting: "CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS",
        default_days: EVENT_DEFAULT_DAYS,
        floor_days: EVENT_FLOOR_DAYS,
        default_from: DefaultFrom {
            regime: None,
            reference: "a starting point chosen by the project (CRM-R81): long enough to retry \
                        and investigate a delivery. No jurisdiction's retention period",
            status: "starting_point",
        },
    },
    RetentionDefault {
        setting: "CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS",
        default_days: MAIL_DEFAULT_DAYS,
        floor_days: MAIL_FLOOR_DAYS,
        default_from: DefaultFrom {
            regime: None,
            reference: "a starting point chosen by the project (CRM-R81): the floor outlives the \
                        longest attribution window (365 days). No jurisdiction's retention period",
            status: "starting_point",
        },
    },
];

/// Which of the two horizons a log table is held to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Horizon {
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS`.
    Event,
    /// `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS`.
    Mail,
}

/// A delivery or event table the sweep prunes, and what makes a row **finished with** (CRM-R81).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRule {
    /// The table.
    pub table: &'static str,
    /// Which horizon applies.
    pub horizon: Horizon,
    /// The rows that may go once they are older than the horizon; `{days}` is the horizon. A row
    /// that something may still act on (a pending delivery, an unpublished event, a delivery of a
    /// running campaign) is never matched.
    pub condition: String,
}

/// The tables pruned by age rather than by a soft-delete: delivery and event logs. `max_attempts`
/// is how many sends a failed delivery gets, after which it is final.
#[must_use]
pub fn log_rules(max_attempts: i32) -> Vec<LogRule> {
    vec![
        LogRule {
            table: "email_deliveries",
            horizon: Horizon::Mail,
            // Of a campaign that cannot run again, any delivery, whatever state it ended in: none
            // will be sent (CRM-T426). Of a nurture step, one that was sent, suppressed or failed
            // for good: a sweep may still act on another. A running campaign may still send or retry.
            condition: format!(
                "(state IN ('sent', 'suppressed') \
                  OR (state = 'failed' AND (attempts >= {max_attempts} OR failure_kind IN ('permanent', 'unknown_final'))) \
                  OR NOT EXISTS (SELECT 1 FROM nurture_steps s \
                                 WHERE s.pid = email_deliveries.campaign_pid AND s.deleted_at IS NULL)) \
                 AND COALESCE(sent_at, updated_at) < now() - interval '{{days}} days' \
                 AND NOT EXISTS (SELECT 1 FROM campaigns c WHERE c.pid = email_deliveries.campaign_pid \
                                 AND c.status NOT IN ('completed', 'cancelled'))"
            ),
        },
        LogRule {
            table: "email_events",
            horizon: Horizon::Mail,
            condition: "received_at < now() - interval '{days} days'".to_string(),
        },
        LogRule {
            table: "event_outbox",
            horizon: Horizon::Event,
            // Only an event that has been published and handed to the webhooks: an unpublished one
            // is still owed to a subscriber.
            condition: "published_at IS NOT NULL AND webhook_fanned_out_at IS NOT NULL \
                        AND NOT EXISTS (SELECT 1 FROM webhook_deliveries w \
                          WHERE w.event_id = event_outbox.event_id AND w.status = 'pending') \
                        AND published_at < now() - interval '{days} days'"
                .to_string(),
        },
        LogRule {
            table: "webhook_deliveries",
            horizon: Horizon::Event,
            condition: "status <> 'pending' AND updated_at < now() - interval '{days} days'"
                .to_string(),
        },
        // The ids of the worker service's events (CRM-R92): needed only while WPM may still retry
        // one, which it stops doing within two days, and the floor is seven.
        LogRule {
            table: "wpm_events",
            horizon: Horizon::Event,
            condition: "received_at < now() - interval '{days} days'".to_string(),
        },
        // The last hire or leave per person and organization (CRM-R93): a leave is needed only
        // while a retry of an older hire may still arrive, and a hire only while a live contact, or
        // one merged into another, carries the person (the employment it ordered is theirs).
        LogRule {
            table: "employment_last_events",
            horizon: Horizon::Event,
            condition: "applied_at < now() - interval '{days} days' AND (kind = 'left' \
                        OR NOT EXISTS (SELECT 1 FROM contacts c \
                        WHERE c.person_ref = employment_last_events.person_ref \
                        AND (c.deleted_at IS NULL OR c.merged_into_pid IS NOT NULL)))"
                .to_string(),
        },
    ]
}

/// Every table with a `deleted_at` column, for the retention sweep.
/// Kept in one place so a new soft-deleting table is added here (the
/// sweep test counts this list against the entity modules). Unlike
/// WPM's 41-table list this is **not** scoped to one subject — it is
/// every soft-deleting table in the CRM schema, including account-only
/// tables (`memberships`, `partnerships`) that carry no `contact_pid`
/// at all. `consent_events` and `working_group_members` are excluded
/// on purpose: the former is append-only compliance evidence with no
/// `deleted_at` column (CRM-D6), the latter is a plain roster join row
/// with no soft-delete of its own.
pub const SOFT_DELETED_TABLES: &[&str] = &[
    "accounts",
    "activities",
    "articles",
    "campaigns",
    "contacts",
    "deals",
    "forecast_snapshots",
    "leads",
    "memberships",
    "nurture_enrollments",
    "nurture_sequences",
    "nurture_steps",
    "partnerships",
    "pipeline_stages",
    "pipelines",
    "segments",
    "sla_policies",
    "tickets",
    "working_groups",
];

/// Parse per-table retention overrides from `CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_OVERRIDES`
/// (a JSON object mapping a table in [`SOFT_DELETED_TABLES`] to a whole number of days >=
/// [`RETENTION_FLOOR_DAYS`]; CRM-R109, CRM-T285).
///
/// # Errors
///
/// Returns an explanation when the JSON is malformed, names an unknown table, or sets a horizon
/// below [`RETENTION_FLOOR_DAYS`].
pub fn parse_table_overrides(
    raw: Option<&str>,
) -> Result<std::collections::BTreeMap<String, i64>, String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(std::collections::BTreeMap::new());
    };
    let parsed: std::collections::BTreeMap<String, i64> =
        serde_json::from_str(raw).map_err(|_| {
            "must be a JSON object mapping soft-deleted table names to whole days".to_string()
        })?;
    for (table, days) in &parsed {
        if !SOFT_DELETED_TABLES.contains(&table.as_str()) {
            return Err(format!("unknown retention table `{table}`"));
        }
        if *days < RETENTION_FLOOR_DAYS {
            return Err(format!(
                "retention override for `{table}` must be at least {RETENTION_FLOOR_DAYS} days"
            ));
        }
    }
    Ok(parsed)
}

/// Effective retention horizon (days) for `table`, using its per-table override when configured
/// or `default_days` otherwise (CRM-R109).
#[must_use]
pub fn horizon_for_table(
    table: &str,
    default_days: i64,
    overrides: &std::collections::BTreeMap<String, i64>,
) -> i64 {
    overrides.get(table).copied().unwrap_or(default_days)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Erasure requires no live engagement in any of the three forms;
    /// any one of them refuses it.
    #[test]
    fn a_supplied_horizon_is_valid_or_refused_never_raised_to_the_floor() {
        assert!(valid_horizon("30", RETENTION_FLOOR_DAYS));
        assert!(valid_horizon(" 730 ", RETENTION_FLOOR_DAYS));
        for bad in ["29", "0", "-5", "junk", "", " ", "30.5"] {
            assert!(!valid_horizon(bad, RETENTION_FLOOR_DAYS), "{bad:?}");
        }
        assert!(valid_horizon("7", EVENT_FLOOR_DAYS) && !valid_horizon("6", EVENT_FLOOR_DAYS));
        assert!(valid_horizon("400", MAIL_FLOOR_DAYS) && !valid_horizon("399", MAIL_FLOOR_DAYS));
    }

    #[test]
    fn erasure_requires_no_live_engagement() {
        assert!(erasable(false, false, false));
        assert!(!erasable(true, false, false), "open deal blocks erasure");
        assert!(!erasable(false, true, false), "open ticket blocks erasure");
        assert!(
            !erasable(false, false, true),
            "active nurture enrolment blocks erasure"
        );
        assert!(!erasable(true, true, true));
    }

    #[test]
    fn per_table_retention_overrides_validate_tables_and_floor() {
        assert!(parse_table_overrides(None).unwrap().is_empty());
        assert!(parse_table_overrides(Some("   ")).unwrap().is_empty());
        assert!(parse_table_overrides(Some("{}")).unwrap().is_empty());
        let ok = parse_table_overrides(Some(r#"{"tickets": 30, "leads": 180}"#)).unwrap();
        assert_eq!(horizon_for_table("tickets", 365, &ok), 30);
        assert_eq!(horizon_for_table("leads", 365, &ok), 180);
        assert_eq!(horizon_for_table("contacts", 365, &ok), 365);
        for bad in [
            r#"{"unknown_table": 90}"#,
            r#"{"tickets": 29}"#,
            r#"{"tickets": -10}"#,
            "[]",
            "42",
            "not json",
        ] {
            assert!(
                parse_table_overrides(Some(bad)).is_err(),
                "expected error for {bad:?}"
            );
        }
    }

    /// The horizon: the default when not set, a valid value passes through, and anything else is
    /// `None`: never the default and never raised to the floor.
    #[test]
    fn retention_horizon_is_the_default_when_absent_and_none_when_invalid() {
        assert_eq!(retention_days(None), Some(RETENTION_DEFAULT_DAYS));
        assert_eq!(retention_days(Some("730")), Some(730));
        assert_eq!(retention_days(Some("30")), Some(30));
        for bad in ["", "junk", "0", "-5", "29"] {
            assert_eq!(
                retention_days(Some(bad)),
                None,
                "{bad:?} (0 would hard-delete)"
            );
        }
    }

    /// Each retention default says whose it is, and the table cannot drift from the constants the
    /// horizons are read with (CRM-T165). None names a jurisdiction: all are starting points.
    #[test]
    fn each_retention_default_says_whose_it_is_and_matches_its_constant() {
        let [soft_deleted, event, mail] = RETENTION_DEFAULTS;
        assert_eq!(
            (
                soft_deleted.setting,
                soft_deleted.default_days,
                soft_deleted.floor_days
            ),
            (
                "CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS",
                RETENTION_DEFAULT_DAYS,
                RETENTION_FLOOR_DAYS
            )
        );
        assert_eq!(
            (event.setting, event.default_days, event.floor_days),
            (
                "CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS",
                EVENT_DEFAULT_DAYS,
                EVENT_FLOOR_DAYS
            )
        );
        assert_eq!(
            (mail.setting, mail.default_days, mail.floor_days),
            (
                "CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS",
                MAIL_DEFAULT_DAYS,
                MAIL_FLOOR_DAYS
            )
        );
        for entry in RETENTION_DEFAULTS {
            assert_eq!(entry.default_from.regime, None, "{}", entry.setting);
            assert_eq!(
                entry.default_from.status, "starting_point",
                "{}",
                entry.setting
            );
            assert!(
                entry.default_from.reference.contains("No jurisdiction's"),
                "{}",
                entry.setting
            );
        }
    }

    /// The sweep list is sorted and duplicate-free (each table swept
    /// exactly once), and covers the known soft-deleting tables —
    /// while excluding the two tables that structurally cannot be
    /// swept this way.
    #[test]
    fn sweep_table_list_is_sound() {
        let mut sorted = SOFT_DELETED_TABLES.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, SOFT_DELETED_TABLES, "sorted and unique");
        assert_eq!(SOFT_DELETED_TABLES.len(), 19);
        for table in ["contacts", "accounts", "deals", "tickets", "leads"] {
            assert!(SOFT_DELETED_TABLES.contains(&table));
        }
        for table in ["consent_events", "working_group_members"] {
            assert!(
                !SOFT_DELETED_TABLES.contains(&table),
                "{table} has no deleted_at column"
            );
        }
    }

    #[test]
    fn the_log_horizons_default_when_absent_and_are_none_when_below_their_floors() {
        assert_eq!(event_retention_days(None), Some(EVENT_DEFAULT_DAYS));
        assert_eq!(event_retention_days(Some("90")), Some(90));
        assert_eq!(event_retention_days(Some("7")), Some(EVENT_FLOOR_DAYS));
        for bad in ["junk", "", "1", "6"] {
            assert_eq!(event_retention_days(Some(bad)), None, "{bad:?}");
        }
        assert_eq!(mail_retention_days(None), Some(MAIL_DEFAULT_DAYS));
        assert_eq!(mail_retention_days(Some(" 1000 ")), Some(1000));
        assert_eq!(mail_retention_days(Some("400")), Some(MAIL_FLOOR_DAYS));
        for bad in ["30", "-1", "399", "x"] {
            assert_eq!(mail_retention_days(Some(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn the_mail_floor_outlives_the_longest_attribution_window() {
        // Attribution looks back at most 365 days from a deal's close.
        // Checked when the code is built, not when the test runs.
        const {
            assert!(MAIL_FLOOR_DAYS > 365);
            assert!(MAIL_DEFAULT_DAYS >= MAIL_FLOOR_DAYS);
            assert!(EVENT_DEFAULT_DAYS >= EVENT_FLOOR_DAYS);
        }
    }

    #[test]
    fn each_log_rule_names_its_table_and_uses_the_horizon_and_never_matches_pending_work() {
        let rules = log_rules(5);
        let tables: Vec<&str> = rules.iter().map(|r| r.table).collect();
        assert_eq!(
            tables,
            [
                "email_deliveries",
                "email_events",
                "event_outbox",
                "webhook_deliveries",
                "wpm_events",
                "employment_last_events"
            ]
        );
        for rule in &rules {
            assert!(rule.condition.contains("{days}"), "{}", rule.table);
        }
        let by = |t: &str| {
            rules
                .iter()
                .find(|r| r.table == t)
                .unwrap()
                .condition
                .clone()
        };
        // A delivery that may still be sent, retried or claimed is not matched: one of a campaign
        // that can run, or of a nurture step.
        assert!(by("email_deliveries").contains("state IN ('sent', 'suppressed')"));
        assert!(by("email_deliveries").contains("attempts >= 5"));
        assert!(by("email_deliveries").contains("failure_kind IN ('permanent', 'unknown_final')"));
        assert!(by("email_deliveries").contains("NOT EXISTS (SELECT 1 FROM nurture_steps"));
        assert!(by("email_deliveries").contains("NOT IN ('completed', 'cancelled')"));
        assert!(!by("email_deliveries").contains("'pending'"));
        // An event not yet published and fanned out is still owed.
        assert!(by("event_outbox").contains("published_at IS NOT NULL"));
        assert!(by("event_outbox").contains("webhook_fanned_out_at IS NOT NULL"));
        assert!(by("webhook_deliveries").contains("status <> 'pending'"));
        // The order of a live contact's employment is kept while they are employed.
        assert!(by("employment_last_events").contains("kind = 'left'"));
        assert!(by("employment_last_events").contains("c.deleted_at IS NULL"));
        assert_eq!(rules[0].horizon, Horizon::Mail);
        assert_eq!(rules[2].horizon, Horizon::Event);
    }
}
