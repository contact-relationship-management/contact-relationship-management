//! Business calendars (CRM-R45): counting an SLA target in working time.
//!
//! A calendar is a time zone, the working windows of each weekday and a list of holidays. A deadline
//! counted on it starts from the moment a ticket opens, skips the time outside the windows and the
//! days on the holiday list, and lands on the instant the target's working minutes have run out.
//! Pure and DB-free. Windows are local times, so they follow the zone's clock changes.

use std::collections::BTreeSet;

use jiff::civil::{Date, Time};
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

/// Most windows in one day.
pub const MAX_WINDOWS: usize = 4;
/// Most holidays in a calendar.
pub const MAX_HOLIDAYS: usize = 400;
/// How far ahead a deadline is searched for, in days (a calendar with some working time finds one
/// well inside this unless the target is years of working time).
const HORIZON_DAYS: i64 = 4000;

/// One working window: local start and end, written `HH:MM`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "WorkingWindow")]
#[serde(deny_unknown_fields)]
pub struct Hours {
    /// When work starts, `HH:MM`.
    pub start: String,
    /// When work ends, `HH:MM`, after the start; `24:00` is the end of the day.
    pub end: String,
}

/// The working windows of each weekday. A day with none is a day off.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "WorkingWeek")]
#[serde(deny_unknown_fields)]
pub struct Week {
    /// Monday.
    #[serde(default)]
    pub mon: Vec<Hours>,
    /// Tuesday.
    #[serde(default)]
    pub tue: Vec<Hours>,
    /// Wednesday.
    #[serde(default)]
    pub wed: Vec<Hours>,
    /// Thursday.
    #[serde(default)]
    pub thu: Vec<Hours>,
    /// Friday.
    #[serde(default)]
    pub fri: Vec<Hours>,
    /// Saturday.
    #[serde(default)]
    pub sat: Vec<Hours>,
    /// Sunday.
    #[serde(default)]
    pub sun: Vec<Hours>,
}

impl Week {
    fn days(&self) -> [(&'static str, &Vec<Hours>); 7] {
        [
            ("mon", &self.mon),
            ("tue", &self.tue),
            ("wed", &self.wed),
            ("thu", &self.thu),
            ("fri", &self.fri),
            ("sat", &self.sat),
            ("sun", &self.sun),
        ]
    }
}

/// When a window closes: a local time, or the end of the day (`24:00`), which is the next day's
/// midnight and later than any time (CRM-T442).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Close {
    At(Time),
    EndOfDay,
}

/// A calendar ready to count on.
#[derive(Debug, Clone)]
pub struct Calendar {
    tz: TimeZone,
    /// Monday first.
    windows: [Vec<(Time, Close)>; 7],
    holidays: BTreeSet<Date>,
}

/// `HH:MM`, read as `chrono`'s `NaiveTime::parse_from_str(text, "%H:%M")` read it, of five
/// bytes: one or two digits of hours and of minutes, each of which may follow a space (`" 9:05"`,
/// `"9: 05"`), from `00:00` to `23:59`.
fn time_of(text: &str) -> Option<Time> {
    (text.len() == 5).then_some(())?;
    let (hour, rest) = digits(text.trim_start())?;
    let (minute, rest) = digits(rest.strip_prefix(':')?.trim_start())?;
    rest.is_empty().then_some(())?;
    Time::new(hour, minute, 0, 0).ok()
}

/// A closing time: `24:00`, or a time as [`time_of`] reads it.
fn close_of(text: &str) -> Option<Close> {
    if text == "24:00" {
        return Some(Close::EndOfDay);
    }
    time_of(text).map(Close::At)
}

/// One or two ASCII digits at the start of `text`, and what follows them.
fn digits(text: &str) -> Option<(i8, &str)> {
    let count = text.bytes().take(2).take_while(u8::is_ascii_digit).count();
    let (head, tail) = text.split_at_checked(count)?;
    let value = head.bytes().try_fold(0_i8, |value, digit| {
        value
            .checked_mul(10)?
            .checked_add(i8::try_from(digit.checked_sub(b'0')?).ok()?)
    })?;
    (count > 0).then_some((value, tail))
}

impl Calendar {
    /// The opening windows on `date`'s weekday, none if the weekday has no slot.
    fn windows_on(&self, date: Date) -> std::slice::Iter<'_, (Time, Close)> {
        self.windows
            .get(weekday_index(date))
            .map_or([].iter(), |day| day.iter())
    }

    /// Build a calendar from what was stored or sent, or say what is wrong, as `(member, message)`.
    ///
    /// # Errors
    ///
    /// Every problem found: an unknown time zone, a window that is not `HH:MM` to a later `HH:MM`,
    /// windows that overlap or are more than [`MAX_WINDOWS`] in a day, too many holidays, or no
    /// working time at all.
    pub fn build(
        timezone: &str,
        week: &Week,
        holidays: &[Date],
    ) -> Result<Self, Vec<(String, String)>> {
        let mut problems = Vec::new();
        let tz = super::periods::named_zone(timezone).unwrap_or_else(|| {
            problems.push((
                "timezone".to_string(),
                format!("{timezone:?} is not a time zone name such as Europe/London"),
            ));
            TimeZone::UTC
        });
        let mut windows: [Vec<(Time, Close)>; 7] = Default::default();
        for (slot, (day, hours)) in windows.iter_mut().zip(week.days()) {
            if hours.len() > MAX_WINDOWS {
                problems.push((
                    format!("week.{day}"),
                    format!("has more than {MAX_WINDOWS} windows"),
                ));
                continue;
            }
            for window in hours {
                match (time_of(&window.start), close_of(&window.end)) {
                    (Some(start), Some(end)) if Close::At(start) < end => slot.push((start, end)),
                    _ => problems.push((
                        format!("week.{day}"),
                        "each window needs a start and a later end, written HH:MM (24:00 ends the day)".to_string(),
                    )),
                }
            }
            slot.sort();
            if slot
                .windows(2)
                .any(|pair| matches!(pair, [a, b] if a.1 > Close::At(b.0)))
            {
                problems.push((format!("week.{day}"), "windows overlap".to_string()));
            }
        }
        if windows.iter().all(Vec::is_empty) {
            problems.push((
                "week".to_string(),
                "needs at least one working window".to_string(),
            ));
        }
        if holidays.len() > MAX_HOLIDAYS {
            problems.push((
                "holidays".to_string(),
                format!("at most {MAX_HOLIDAYS} holidays"),
            ));
        }
        if problems.is_empty() {
            Ok(Self {
                tz,
                windows,
                holidays: holidays.iter().copied().collect(),
            })
        } else {
            Err(problems)
        }
    }

    /// The instant `minutes` of working time after `start`: time outside the windows, and holidays,
    /// do not count. `None` if the target is longer than the search horizon allows.
    #[must_use]
    pub fn add_working_minutes(&self, start: Timestamp, minutes: i64) -> Option<Timestamp> {
        self.add_working_seconds(start, minutes.checked_mul(60)?)
    }

    /// The instant `seconds` of working time after `start` (see [`Self::add_working_minutes`]).
    #[must_use]
    pub fn add_working_seconds(&self, start: Timestamp, seconds: i64) -> Option<Timestamp> {
        let mut remaining = SignedDuration::from_secs(seconds);
        let mut cursor = start;
        let mut date = self.tz.to_datetime(start).date();
        for _ in 0..HORIZON_DAYS {
            if !self.holidays.contains(&date) {
                for (from, to) in self.windows_on(date) {
                    let (Some(opens), Some(closes)) =
                        (self.instant(date, *from), self.closing(date, *to))
                    else {
                        continue;
                    };
                    let begin = opens.max(cursor);
                    if begin >= closes {
                        continue;
                    }
                    let room = closes.duration_since(begin);
                    if remaining <= room {
                        return begin.checked_add(remaining).ok();
                    }
                    remaining = remaining.checked_sub(room)?;
                }
            }
            date = date.tomorrow().ok()?;
            cursor = cursor.max(self.instant(date, Time::midnight()).unwrap_or(cursor));
        }
        None
    }

    /// The seconds of working time between two instants (zero when `to` is not after `from`).
    /// Counted over at most the search horizon, so a longer span is cut short rather than refused.
    #[must_use]
    pub fn working_seconds_between(&self, from: Timestamp, to: Timestamp) -> Option<i64> {
        let mut total = SignedDuration::ZERO;
        let mut date = self.tz.to_datetime(from).date();
        let last = self.tz.to_datetime(to).date();
        for _ in 0..HORIZON_DAYS {
            if date > last {
                break;
            }
            if !self.holidays.contains(&date) {
                for (opens, closes) in self.windows_on(date) {
                    let (Some(opens), Some(closes)) =
                        (self.instant(date, *opens), self.closing(date, *closes))
                    else {
                        continue;
                    };
                    let (begin, end) = (opens.max(from), closes.min(to));
                    if end > begin {
                        total = total.checked_add(end.duration_since(begin))?;
                    }
                }
            }
            let Ok(next) = date.tomorrow() else { break };
            date = next;
        }
        Some(total.as_secs())
    }

    /// The instant a window on `date` closes.
    fn closing(&self, date: Date, close: Close) -> Option<Timestamp> {
        match close {
            Close::At(time) => self.instant(date, time),
            Close::EndOfDay => self.instant(date.tomorrow().ok()?, Time::midnight()),
        }
    }

    /// The instant a local clock time on `date` names: the earlier of two when the clock goes back
    /// and that hour happens twice, and the moment the clock goes forward when it skips that time,
    /// so a window that starts or ends there counts the part of it that happens. `None` only outside
    /// `jiff`'s range.
    fn instant(&self, date: Date, time: Time) -> Option<Timestamp> {
        let local = self.tz.to_ambiguous_timestamp(date.to_datetime(time));
        match local.offset() {
            // The earlier reading of a skipped time falls before the change, which comes next.
            AmbiguousOffset::Gap { .. } => {
                let before = local.earlier().ok()?;
                self.tz.following(before).next().map(|t| t.timestamp())
            }
            AmbiguousOffset::Unambiguous { .. } | AmbiguousOffset::Fold { .. } => {
                local.earlier().ok()
            }
        }
    }
}

/// Monday 0 to Sunday 6, the index of a day's windows.
fn weekday_index(date: Date) -> usize {
    usize::try_from(date.weekday().to_monday_zero_offset()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // CRM-T259: an hour with no digits is not midnight.
    #[test]
    fn a_window_time_needs_a_digit_before_the_colon() {
        assert_eq!(time_of("  :00"), None);
        assert_eq!(time_of(" 9:05"), Time::new(9, 5, 0, 0).ok());
    }

    fn hours(start: &str, end: &str) -> Hours {
        Hours {
            start: start.to_string(),
            end: end.to_string(),
        }
    }

    fn office(zone: &str, holidays: &[&str]) -> Calendar {
        let day = vec![hours("09:00", "17:00")];
        let week = Week {
            mon: day.clone(),
            tue: day.clone(),
            wed: day.clone(),
            thu: day.clone(),
            fri: day,
            ..Week::default()
        };
        let holidays: Vec<Date> = holidays.iter().map(|d| d.parse().unwrap()).collect();
        Calendar::build(zone, &week, &holidays).unwrap()
    }

    fn utc(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn fractions_survive_a_window_boundary() {
        let c = office("UTC", &[]);
        let start = utc("2026-12-21T16:59:30.500Z");
        let end = utc("2026-12-22T09:00:30.500Z");
        assert_eq!(c.add_working_minutes(start, 1), Some(end));
        assert_eq!(c.working_seconds_between(start, end), Some(60));
    }

    #[test]
    fn a_target_inside_the_day_lands_in_the_day() {
        let c = office("UTC", &[]);
        // Monday 6 July 2026.
        assert_eq!(
            c.add_working_minutes(utc("2026-07-06T10:00:00Z"), 90),
            Some(utc("2026-07-06T11:30:00Z"))
        );
        // Exactly to the close of the day.
        assert_eq!(
            c.add_working_minutes(utc("2026-07-06T16:00:00Z"), 60),
            Some(utc("2026-07-06T17:00:00Z"))
        );
    }

    #[test]
    fn time_outside_the_windows_does_not_count() {
        let c = office("UTC", &[]);
        // Before opening: the clock starts at 09:00.
        assert_eq!(
            c.add_working_minutes(utc("2026-07-06T07:00:00Z"), 30),
            Some(utc("2026-07-06T09:30:00Z"))
        );
        // After closing: next morning.
        assert_eq!(
            c.add_working_minutes(utc("2026-07-06T18:00:00Z"), 30),
            Some(utc("2026-07-07T09:30:00Z"))
        );
        // Over a weekend: opened Friday 16:00, two hours = one on Friday, one on Monday.
        assert_eq!(
            c.add_working_minutes(utc("2026-07-10T16:00:00Z"), 120),
            Some(utc("2026-07-13T10:00:00Z"))
        );
        // Opened on a Saturday.
        assert_eq!(
            c.add_working_minutes(utc("2026-07-11T10:00:00Z"), 60),
            Some(utc("2026-07-13T10:00:00Z"))
        );
        // A target of several working days.
        assert_eq!(
            c.add_working_minutes(utc("2026-07-06T09:00:00Z"), 8 * 60 * 3),
            Some(utc("2026-07-08T17:00:00Z"))
        );
    }

    #[test]
    fn a_holiday_is_a_day_off() {
        let c = office("UTC", &["2026-07-13"]);
        assert_eq!(
            c.add_working_minutes(utc("2026-07-10T16:00:00Z"), 120),
            Some(utc("2026-07-14T10:00:00Z"))
        );
    }

    #[test]
    fn a_lunch_break_is_not_counted() {
        let day = vec![hours("09:00", "12:00"), hours("13:00", "17:00")];
        let week = Week {
            mon: day,
            ..Week::default()
        };
        let c = Calendar::build("UTC", &week, &[]).unwrap();
        // 11:00 + 120 minutes: one hour before lunch, one after.
        assert_eq!(
            c.add_working_minutes(utc("2026-07-06T11:00:00Z"), 120),
            Some(utc("2026-07-06T14:00:00Z"))
        );
        // A target longer than the week wraps to the next Monday.
        assert_eq!(
            c.add_working_minutes(utc("2026-07-06T16:00:00Z"), 120),
            Some(utc("2026-07-13T10:00:00Z"))
        );
    }

    #[test]
    fn the_windows_follow_the_zones_clock() {
        // New York changes to summer time on Sunday 8 March 2026. 09:00 local is 14:00Z before,
        // 13:00Z after.
        let c = office("America/New_York", &[]);
        let friday_4pm_est = utc("2026-03-06T21:00:00Z");
        assert_eq!(
            c.add_working_minutes(friday_4pm_est, 120),
            Some(utc("2026-03-09T14:00:00Z"))
        );
    }

    #[test]
    fn a_clock_time_twice_is_the_earlier_and_one_skipped_is_when_the_clocks_resume() {
        let c = office("America/New_York", &[]);
        let at = |h, m| Time::new(h, m, 0, 0).unwrap();
        // 01:30 on Sunday 1 November 2026 happens in summer time and again in winter time.
        assert_eq!(
            c.instant(jiff::civil::date(2026, 11, 1), at(1, 30)),
            Some(utc("2026-11-01T05:30:00Z"))
        );
        // 02:30 on Sunday 8 March 2026 does not happen: the clock goes from 02:00 to 03:00.
        for skipped in [at(2, 0), at(2, 30), at(2, 59), at(3, 0)] {
            assert_eq!(
                c.instant(jiff::civil::date(2026, 3, 8), skipped),
                Some(utc("2026-03-08T07:00:00Z")),
                "{skipped}"
            );
        }
    }

    #[test]
    fn a_window_reads_as_chrono_read_hh_mm() {
        assert_eq!(time_of("09:05"), Time::new(9, 5, 0, 0).ok());
        assert_eq!(time_of("23:59"), Time::new(23, 59, 0, 0).ok());
        // `chrono` let a field follow a space, so these five-byte forms were accepted.
        for spaced in [" 9:05", "9: 05", "\t9:05"] {
            assert_eq!(time_of(spaced), Time::new(9, 5, 0, 0).ok(), "{spaced}");
        }
        assert_eq!(time_of("  1:2"), Time::new(1, 2, 0, 0).ok());
        for bad in [
            "9:05",
            "09:5",
            "0905",
            "24:00",
            "09:60",
            "+9:05",
            "-9:05",
            "9:05 ",
            "9 :05",
            "09:05:00",
            "٠٩:٠٥",
        ] {
            assert_eq!(time_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_bad_calendar_says_what_is_wrong() {
        let bad = |zone: &str, week: &Week, holidays: &[Date]| {
            Calendar::build(zone, week, holidays).unwrap_err()
        };
        let none = Week::default();
        assert!(bad("UTC", &none, &[]).iter().any(|(m, _)| m == "week"));
        assert!(
            bad(
                "Mars/Olympus",
                &Week {
                    mon: vec![hours("09:00", "17:00")],
                    ..Week::default()
                },
                &[]
            )
            .iter()
            .any(|(m, _)| m == "timezone")
        );
        for window in [
            hours("9:00", "17:00"),
            hours("17:00", "09:00"),
            hours("09:00", "09:00"),
            hours("09:00", "25:00"),
        ] {
            let week = Week {
                mon: vec![window],
                ..Week::default()
            };
            assert!(bad("UTC", &week, &[]).iter().any(|(m, _)| m == "week.mon"));
        }
        let overlap = Week {
            mon: vec![hours("09:00", "12:00"), hours("11:00", "13:00")],
            ..Week::default()
        };
        assert!(
            bad("UTC", &overlap, &[])
                .iter()
                .any(|(_, text)| text.contains("overlap"))
        );
        let many = Week {
            mon: (0..=MAX_WINDOWS)
                .map(|i| hours(&format!("{:02}:00", i * 2), &format!("{:02}:30", i * 2)))
                .collect(),
            ..Week::default()
        };
        assert!(!bad("UTC", &many, &[]).is_empty());
        let days: Vec<Date> = (0..=i64::try_from(MAX_HOLIDAYS).unwrap())
            .map(|i| jiff::civil::date(2026, 1, 1) + SignedDuration::from_hours(24 * i))
            .collect();
        let one = Week {
            mon: vec![hours("09:00", "17:00")],
            ..Week::default()
        };
        assert!(bad("UTC", &one, &days).iter().any(|(m, _)| m == "holidays"));
    }

    #[test]
    fn the_limits_are_inclusive_and_windows_may_touch() {
        // Exactly the most windows in a day, and as many holidays as allowed, are accepted.
        let four: Vec<Hours> = (0..MAX_WINDOWS)
            .map(|i| hours(&format!("{:02}:00", i * 4), &format!("{:02}:30", i * 4)))
            .collect();
        let week = Week {
            mon: four,
            ..Week::default()
        };
        let days: Vec<Date> = (0..i64::try_from(MAX_HOLIDAYS).unwrap())
            .map(|i| jiff::civil::date(2026, 1, 1) + SignedDuration::from_hours(24 * i))
            .collect();
        assert!(Calendar::build("UTC", &week, &days).is_ok());
        // One window ending where the next starts is not an overlap.
        let touching = Week {
            mon: vec![hours("09:00", "12:00"), hours("12:00", "13:00")],
            ..Week::default()
        };
        assert!(Calendar::build("UTC", &touching, &[]).is_ok());
    }

    #[test]
    fn working_time_between_two_instants_skips_nights_weekends_and_holidays() {
        let c = office("UTC", &["2026-07-08"]);
        let between = |a, b| c.working_seconds_between(utc(a), utc(b)).unwrap();
        // Inside one day.
        assert_eq!(
            between("2026-07-06T10:00:00Z", "2026-07-06T11:30:00Z"),
            90 * 60
        );
        // Monday 16:00 to Tuesday 10:00: one hour and one hour.
        assert_eq!(
            between("2026-07-06T16:00:00Z", "2026-07-07T10:00:00Z"),
            2 * 3600
        );
        // Across Wednesday's holiday: Tuesday 16:00 to Thursday 10:00 is 1h + 0 + 1h.
        assert_eq!(
            between("2026-07-07T16:00:00Z", "2026-07-09T10:00:00Z"),
            2 * 3600
        );
        // Friday 16:00 to Monday 10:00 skips the weekend.
        assert_eq!(
            between("2026-07-10T16:00:00Z", "2026-07-13T10:00:00Z"),
            2 * 3600
        );
        // Backwards or empty is zero.
        assert_eq!(between("2026-07-06T11:00:00Z", "2026-07-06T10:00:00Z"), 0);
        assert_eq!(between("2026-07-06T11:00:00Z", "2026-07-06T11:00:00Z"), 0);
    }

    #[test]
    fn adding_and_measuring_working_time_agree() {
        let c = office("Europe/London", &["2026-07-08"]);
        let start = utc("2026-07-06T15:00:00Z");
        for seconds in [60, 3600, 5 * 3600, 20 * 3600, 33 * 3600 + 17] {
            let end = c.add_working_seconds(start, seconds).unwrap();
            assert_eq!(
                c.working_seconds_between(start, end).unwrap(),
                seconds,
                "{seconds}"
            );
        }
    }

    #[test]
    fn a_window_starting_in_a_skipped_hour_counts_from_when_the_clocks_resume() {
        // 2026-03-29 is Europe/London spring forward (01:00 -> 02:00), so 01:30 does not exist and
        // the window is 02:00..03:00 BST (01:00..02:00 UTC).
        let week = Week {
            mon: vec![hours("09:00", "10:00")],
            sun: vec![hours("01:30", "03:00")],
            ..Week::default()
        };
        let cal = Calendar::build("Europe/London", &week, &[]).unwrap();
        let start = utc("2026-03-29T00:00:00Z");
        let end = cal.add_working_seconds(start, 1800).unwrap();
        assert_eq!(end, utc("2026-03-29T01:30:00Z"));
        assert_eq!(cal.working_seconds_between(start, end), Some(1800));
        // The hour that is left of Sunday, then Monday 09:00 BST (08:00 UTC).
        assert_eq!(
            cal.add_working_seconds(start, 5400),
            Some(utc("2026-03-30T08:30:00Z"))
        );
        assert_eq!(
            cal.working_seconds_between(start, utc("2026-03-30T08:30:00Z")),
            Some(5400)
        );
    }

    #[test]
    fn a_window_ending_in_or_inside_a_skipped_hour_counts_only_the_time_that_happens() {
        let sunday = |windows| {
            let week = Week {
                sun: windows,
                ..Week::default()
            };
            Calendar::build("Europe/London", &week, &[]).unwrap()
        };
        let (start, monday) = (utc("2026-03-29T00:00:00Z"), utc("2026-03-30T00:00:00Z"));
        // 00:30..01:30 stops when the clocks go forward at 01:00.
        let ends = sunday(vec![hours("00:30", "01:30")]);
        assert_eq!(ends.working_seconds_between(start, monday), Some(1800));
        // 01:15..01:45 never happens that day; the next one is a week later.
        let inside = sunday(vec![hours("01:15", "01:45")]);
        assert_eq!(inside.working_seconds_between(start, monday), Some(0));
        assert_eq!(
            inside.add_working_minutes(start, 10),
            Some(utc("2026-04-05T00:25:00Z"))
        );
    }

    #[test]
    fn a_day_whose_midnight_is_skipped_keeps_its_window() {
        // Santiago goes from 00:00 to 01:00 on Sunday 5 September 2027.
        let week = Week {
            sun: vec![hours("00:00", "23:59")],
            ..Week::default()
        };
        let cal = Calendar::build("America/Santiago", &week, &[]).unwrap();
        assert_eq!(
            cal.add_working_minutes(utc("2027-09-05T04:00:00Z"), 60),
            Some(utc("2027-09-05T05:00:00Z"))
        );
    }

    #[test]
    fn a_target_past_the_search_horizon_has_no_deadline() {
        let cal = office("Europe/London", &[]);
        let start = utc("2026-03-29T00:00:00Z");
        assert_eq!(cal.add_working_seconds(start, 3600 * 100_000), None);
    }

    // CRM-T442: a window may run to the end of its day.
    #[test]
    fn round_the_clock_counts_every_second_whatever_the_clocks_do() {
        let all = vec![hours("00:00", "24:00")];
        let week = Week {
            mon: all.clone(),
            tue: all.clone(),
            wed: all.clone(),
            thu: all.clone(),
            fri: all.clone(),
            sat: all.clone(),
            sun: all,
        };
        // Midnight is skipped (Santiago, Havana in spring), happens twice (Havana in autumn), or
        // the hour before it does (Santiago in autumn); the last two change at another hour.
        for (zone, start) in [
            ("UTC", "2026-07-06T10:00:00Z"),
            ("America/Santiago", "2027-09-04T10:00:00Z"),
            ("America/Santiago", "2027-04-03T10:00:00Z"),
            ("America/Havana", "2026-03-07T10:00:00Z"),
            ("America/Havana", "2026-10-31T10:00:00Z"),
            ("Europe/London", "2026-03-28T10:00:00Z"),
            ("Australia/Lord_Howe", "2026-04-04T10:00:00Z"),
        ] {
            let c = Calendar::build(zone, &week, &[]).unwrap();
            let start = utc(start);
            for seconds in [1, 12 * 3600, 14 * 3600, 24 * 3600, 72 * 3600 + 17] {
                let end = start + SignedDuration::from_secs(seconds);
                assert_eq!(c.add_working_seconds(start, seconds), Some(end), "{zone}");
                assert_eq!(
                    c.working_seconds_between(start, end),
                    Some(seconds),
                    "{zone}"
                );
            }
        }
    }

    #[test]
    fn an_evening_shift_runs_to_midnight_and_on_into_the_next_day() {
        let week = Week {
            fri: vec![hours("18:00", "24:00")],
            sat: vec![hours("00:00", "02:00")],
            ..Week::default()
        };
        let c = Calendar::build("UTC", &week, &[]).unwrap();
        // Friday 10 July 2026, 23:00: an hour before midnight, and half an hour after.
        assert_eq!(
            c.add_working_minutes(utc("2026-07-10T23:00:00Z"), 60),
            Some(utc("2026-07-11T00:00:00Z"))
        );
        assert_eq!(
            c.add_working_minutes(utc("2026-07-10T23:00:00Z"), 90),
            Some(utc("2026-07-11T00:30:00Z"))
        );
        // A holiday on the Saturday takes only the part after midnight.
        let c = Calendar::build("UTC", &week, &["2026-07-11".parse().unwrap()]).unwrap();
        assert_eq!(
            c.working_seconds_between(utc("2026-07-10T23:00:00Z"), utc("2026-07-12T00:00:00Z")),
            Some(3600)
        );
    }

    #[test]
    fn only_an_end_is_midnight_and_nothing_follows_it() {
        let monday = |windows| {
            let week = Week {
                mon: windows,
                ..Week::default()
            };
            Calendar::build("UTC", &week, &[])
        };
        assert!(monday(vec![hours("23:59", "24:00")]).is_ok());
        assert!(monday(vec![hours("24:00", "24:00")]).is_err());
        assert!(monday(vec![hours("09:00", "24:01")]).is_err());
        assert!(monday(vec![hours("09:00", "00:00")]).is_err());
        for order in [
            vec![hours("18:00", "24:00"), hours("22:00", "23:00")],
            vec![hours("22:00", "23:00"), hours("18:00", "24:00")],
            vec![hours("18:00", "24:00"), hours("18:00", "19:00")],
        ] {
            let found = monday(order).unwrap_err();
            assert!(found.iter().any(|(_, text)| text.contains("overlap")));
        }
    }
}
