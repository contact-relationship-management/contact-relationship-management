//! Exchange rates (CRM-R50): reading a rate, choosing the one in force on a day, and converting an
//! amount with it.
//!
//! Pure and DB-free, and free of floating point: a rate is a whole number of billionths, and an
//! amount is converted with integer arithmetic, scaled by the two currencies' own minor units
//! (ISO 4217, [`super::currency`]) and rounded half to even.

use crate::time::Date;

/// Billionths in one: a rate is held as `rate * 1_000_000_000`.
pub const ONE: i64 = 1_000_000_000;
/// Decimal places a rate may have.
const PLACES: usize = 9;
/// Largest rate (exclusive), as whole units.
const MAX_WHOLE: i64 = 1_000_000;
/// Longest source.
pub const MAX_SOURCE: usize = 80;

/// A currency code: an ISO 4217 code the [`super::currency`] table holds (CRM-T168).
///
/// # Errors
///
/// The reason, when it is not.
pub fn currency(code: &str) -> Result<String, String> {
    super::currency::check(code)
}

/// A source, tidied: it must say where the rate came from.
///
/// # Errors
///
/// The reason, when it is empty or too long.
pub fn source(raw: &str) -> Result<String, String> {
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() || text.chars().count() > MAX_SOURCE || text.chars().any(char::is_control) {
        Err(format!(
            "a rate needs a source in words, up to {MAX_SOURCE} characters"
        ))
    } else {
        Ok(text)
    }
}

/// A decimal rate such as `1.27` as billionths.
///
/// # Errors
///
/// The reason, when it is not a positive decimal below 1,000,000 with at most 9 places.
pub fn parse_rate(text: &str) -> Result<i64, String> {
    let bad = || {
        format!(
            "a rate is a positive decimal below {MAX_WHOLE} with at most {PLACES} decimal places"
        )
    };
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty()
        || !digits(whole)
        || !digits(fraction)
        || fraction.len() > PLACES
        || (text.contains('.') && fraction.is_empty())
    {
        return Err(bad());
    }
    let whole: i64 = whole.parse().map_err(|_| bad())?;
    if whole >= MAX_WHOLE {
        return Err(bad());
    }
    let padded = format!("{fraction:0<PLACES$}");
    let parts: i64 = padded.parse().map_err(|_| bad())?;
    let ppb = whole
        .checked_mul(ONE)
        .and_then(|scaled| scaled.checked_add(parts))
        .ok_or_else(bad)?;
    if ppb <= 0 { Err(bad()) } else { Ok(ppb) }
}

/// A rate in billionths as a decimal, trailing zeros dropped (`1270000000` is `1.27`).
#[must_use]
pub fn format_rate(ppb: i64) -> String {
    #[expect(
        clippy::integer_division,
        clippy::modulo_arithmetic,
        reason = "RCA-EXC-2: ONE is the constant 1_000_000_000, nonzero and not -1, so neither can fail"
    )]
    let (whole, parts) = (ppb / ONE, ppb % ONE);
    if parts == 0 {
        return whole.to_string();
    }
    let fraction = format!("{parts:09}");
    format!("{whole}.{}", fraction.trim_end_matches('0'))
}

/// One recorded rate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rate {
    /// The currency being bought with.
    pub from: String,
    /// The currency it buys.
    pub to: String,
    /// Billionths of `to` per one `from`.
    pub ppb: i64,
    /// The day it takes effect.
    pub effective_on: Date,
    /// Where it came from.
    pub source: String,
}

/// A rate chosen for a conversion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picked {
    /// The recorded rate used.
    pub rate: Rate,
    /// Whether the conversion runs the other way, by dividing.
    pub inverted: bool,
}

/// The rate to turn `from` into `to` on `day`: the latest taking effect on or before it, the
/// pair's own or the inverse of the reverse pair's, the pair's own on a tie. `None` when there is
/// none (nothing later than `day` is ever used, and no third currency is gone through).
#[must_use]
pub fn pick(rates: &[Rate], from: &str, to: &str, day: Date) -> Option<Picked> {
    let latest = |a: &str, b: &str| {
        rates
            .iter()
            .filter(|r| r.from == a && r.to == b && r.effective_on <= day)
            .max_by_key(|r| r.effective_on)
    };
    match (latest(from, to), latest(to, from)) {
        (Some(own), Some(reverse)) if reverse.effective_on > own.effective_on => Some(Picked {
            rate: reverse.clone(),
            inverted: true,
        }),
        (Some(own), _) => Some(Picked {
            rate: own.clone(),
            inverted: false,
        }),
        (None, Some(reverse)) => Some(Picked {
            rate: reverse.clone(),
            inverted: true,
        }),
        (None, None) => None,
    }
}

/// `numerator / denominator` rounded half to even; `None` for a zero denominator or an overflow.
pub(crate) fn divide(numerator: i128, denominator: i128) -> Option<i128> {
    let quotient = numerator.checked_div(denominator)?;
    let remainder = numerator.checked_rem(denominator)?;
    let twice = remainder.checked_abs()?.checked_mul(2)?;
    // The step is only taken when there is a remainder, so the numerator is never zero then.
    let step = numerator.signum();
    if twice > denominator || (twice == denominator && quotient % 2 != 0) {
        quotient.checked_add(step)
    } else {
        Some(quotient)
    }
}

/// `amount_minor` converted with a picked rate, to a minor unit of the other currency, half to even.
///
/// The rate is between whole units (1 `from` buys `rate` `to`), so the amount is scaled by the two
/// currencies' own exponents (CRM-T167): USD 1.00 (100 minor) at 150 is JPY 150 (150 minor), not
/// 15,000. The scaling and the rate are applied in one division, so the result is rounded once.
/// A code the table does not hold (stored before CRM-T168) counts as exponent 2.
///
/// `None` when the amount does not fit the other currency's `i64`, or a power or product overflows.
#[must_use]
pub fn convert(amount_minor: i64, picked: &Picked) -> Option<i64> {
    use super::currency::stored_exponent;
    let (amount, ppb, one) = (
        i128::from(amount_minor),
        i128::from(picked.rate.ppb),
        i128::from(ONE),
    );
    let (from, to) = (
        stored_exponent(&picked.rate.from),
        stored_exponent(&picked.rate.to),
    );
    // The currency the amount is in, and the one it becomes.
    let (source, target) = if picked.inverted {
        (to, from)
    } else {
        (from, to)
    };
    let (up, down) = (10_i128.checked_pow(target)?, 10_i128.checked_pow(source)?);
    // |amount| < 2^63, ppb and ONE < 2^50, 10^4 < 2^14: every product fits in an i128.
    let converted = if picked.inverted {
        divide(
            amount.checked_mul(one)?.checked_mul(up)?,
            ppb.checked_mul(down)?,
        )?
    } else {
        divide(
            amount.checked_mul(ppb)?.checked_mul(up)?,
            one.checked_mul(down)?,
        )?
    };
    i64::try_from(converted).ok()
}

/// Sums in one currency that could not be converted, because no rate was in force.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    /// The currency.
    pub currency: String,
    /// How many group sums were left out.
    pub groups: usize,
    /// Their total, in that currency's minor units.
    pub amount_minor: i64,
}

/// A report's rows after conversion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Converted {
    /// `(group, value in the target currency)`, largest first, then by group.
    pub rows: Vec<(String, i64)>,
    /// The rate used for each currency that was converted, by currency.
    pub used: Vec<(String, Picked)>,
    /// What had no rate, by currency.
    pub left_out: Vec<LeftOut>,
}

/// Convert `(group, currency, sum)` rows into `target` with the rates in force on `day`.
///
/// Each sum is converted **once**, so the rounding is at most half a minor unit per group and
/// currency; a sum already in the target is kept as it is; a sum with no rate is left out and
/// counted, never dropped quietly and never taken at one-to-one. Groups then merge.
///
/// `None` when a conversion or a sum overflows, so no figure is shown that is not the real one.
#[must_use]
pub fn convert_rows(
    rows: &[(String, String, i64)],
    target: &str,
    day: Date,
    rates: &[Rate],
) -> Option<Converted> {
    use std::collections::BTreeMap;
    let mut chosen: BTreeMap<&str, Option<Picked>> = BTreeMap::new();
    let mut merged: BTreeMap<&str, i64> = BTreeMap::new();
    let mut left: BTreeMap<&str, (usize, i64)> = BTreeMap::new();
    for (group, currency, value) in rows {
        let converted = if currency == target {
            Some(*value)
        } else {
            match chosen
                .entry(currency.as_str())
                .or_insert_with(|| pick(rates, currency, target, day))
                .as_ref()
            {
                Some(picked) => Some(convert(*value, picked)?),
                None => None,
            }
        };
        if let Some(value) = converted {
            let total = merged.entry(group.as_str()).or_default();
            *total = total.checked_add(value)?;
        } else {
            let entry = left.entry(currency.as_str()).or_default();
            entry.0 = entry.0.checked_add(1)?;
            entry.1 = entry.1.checked_add(*value)?;
        }
    }
    let mut rows: Vec<(String, i64)> = merged
        .into_iter()
        .map(|(group, value)| (group.to_string(), value))
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let used = chosen
        .into_iter()
        .filter_map(|(currency, picked)| picked.map(|p| (currency.to_string(), p)))
        .collect();
    let left_out = left
        .into_iter()
        .map(|(currency, (groups, amount_minor))| LeftOut {
            currency: currency.to_string(),
            groups,
            amount_minor,
        })
        .collect();
    Some(Converted {
        rows,
        used,
        left_out,
    })
}

/// Convert `(group, day, currency, sum)` rows into `target`, **each at the rate in force on its own
/// day** (CRM-R83), then merge the groups. Each row is one group's sum for one currency on one
/// closing day, converted once, so the rounding is at most half a minor unit per such row (not per
/// deal, which the database has already added up). A sum already in the target is kept; one with
/// no rate on its day is left out and counted, never taken at one-to-one; a group with nothing
/// converted has no row, as in [`convert_rows`].
/// `None` when a conversion or a sum overflows.
#[must_use]
pub fn convert_rows_dated(
    rows: &[(String, Date, String, i64)],
    target: &str,
    rates: &[Rate],
) -> Option<Converted> {
    use std::collections::BTreeMap;
    let mut used: BTreeMap<(String, Date, bool), Picked> = BTreeMap::new();
    let mut merged: BTreeMap<&str, i64> = BTreeMap::new();
    let mut left: BTreeMap<&str, (usize, i64)> = BTreeMap::new();
    for (group, day, currency, value) in rows {
        let converted = if currency == target {
            Some(*value)
        } else if let Some(picked) = pick(rates, currency, target, *day) {
            let value = convert(*value, &picked)?;
            used.insert(
                (currency.clone(), picked.rate.effective_on, picked.inverted),
                picked,
            );
            Some(value)
        } else {
            None
        };
        if let Some(value) = converted {
            let total = merged.entry(group.as_str()).or_default();
            *total = total.checked_add(value)?;
        } else {
            let entry = left.entry(currency.as_str()).or_default();
            entry.0 = entry.0.checked_add(1)?;
            entry.1 = entry.1.checked_add(*value)?;
        }
    }
    let mut rows: Vec<(String, i64)> = merged
        .into_iter()
        .map(|(group, value)| (group.to_string(), value))
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Some(Converted {
        rows,
        used: used
            .into_iter()
            .map(|((currency, _, _), picked)| (currency, picked))
            .collect(),
        left_out: left
            .into_iter()
            .map(|(currency, (groups, amount_minor))| LeftOut {
                currency: currency.to_string(),
                groups,
                amount_minor,
            })
            .collect(),
    })
}

/// Deals converted each at the rate in force on its own day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatedConverted {
    /// Every converted amount added, in minor units of the target.
    pub total: i64,
    /// Each distinct rate used, by currency then the day it took effect.
    pub used: Vec<(String, Picked)>,
    /// What had no rate in force on its day, by currency.
    pub left_out: Vec<LeftOut>,
}

/// Convert `(day, currency, amount)` deals into `target`, **each at the rate in force on its own
/// day** (CRM-R70) and rounded once per deal, then add them. An amount already in the target is
/// kept as it is; one with no rate on its day is left out and counted, never taken at one-to-one.
/// `None` when a conversion or the total overflows.
#[must_use]
pub fn convert_dated(
    deals: &[(Date, String, i64)],
    target: &str,
    rates: &[Rate],
) -> Option<DatedConverted> {
    use std::collections::BTreeMap;
    let mut total = 0_i64;
    let mut used: BTreeMap<(String, Date, bool), Picked> = BTreeMap::new();
    let mut left: BTreeMap<&str, (usize, i64)> = BTreeMap::new();
    for (day, currency, amount) in deals {
        if currency == target {
            total = total.checked_add(*amount)?;
        } else if let Some(picked) = pick(rates, currency, target, *day) {
            total = total.checked_add(convert(*amount, &picked)?)?;
            used.insert(
                (currency.clone(), picked.rate.effective_on, picked.inverted),
                picked,
            );
        } else {
            let entry = left.entry(currency.as_str()).or_default();
            entry.0 = entry.0.checked_add(1)?;
            entry.1 = entry.1.checked_add(*amount)?;
        }
    }
    Some(DatedConverted {
        total,
        used: used
            .into_iter()
            .map(|((currency, _, _), picked)| (currency, picked))
            .collect(),
        left_out: left
            .into_iter()
            .map(|(currency, (groups, amount_minor))| LeftOut {
                currency: currency.to_string(),
                groups,
                amount_minor,
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // The conversions answer `None` on overflow; most of these tests are about the figures.
    fn convert(amount: i64, picked: &Picked) -> i64 {
        super::convert(amount, picked).unwrap()
    }
    fn convert_rows(
        rows: &[(String, String, i64)],
        target: &str,
        day: Date,
        rates: &[Rate],
    ) -> Converted {
        super::convert_rows(rows, target, day, rates).unwrap()
    }
    fn convert_rows_dated(
        rows: &[(String, Date, String, i64)],
        target: &str,
        rates: &[Rate],
    ) -> Converted {
        super::convert_rows_dated(rows, target, rates).unwrap()
    }
    fn convert_dated(
        deals: &[(Date, String, i64)],
        target: &str,
        rates: &[Rate],
    ) -> DatedConverted {
        super::convert_dated(deals, target, rates).unwrap()
    }

    #[test]
    fn arithmetic_that_does_not_fit_is_none_not_a_panic_or_a_wrap() {
        assert_eq!(divide(1, 0), None, "a zero denominator");
        assert_eq!(
            divide(i128::MIN, -1),
            None,
            "the one quotient that does not fit"
        );
        assert_eq!(divide(7, 2), Some(4), "3.5 rounds to the even 4");
        assert_eq!(divide(5, 2), Some(2), "2.5 rounds to the even 2");
        assert_eq!(parse_rate("999999.999999999").map(|ppb| ppb > 0), Ok(true));
    }

    // CRM-T259: a sign is not a digit, before the point or after it, though the integer parser
    // would take one.
    #[test]
    fn a_rate_with_a_sign_is_refused() {
        for bad in ["+1.5", "-1", "1.+5", "1.-5", "+0.5"] {
            assert!(parse_rate(bad).is_err(), "{bad}");
        }
        assert_eq!(parse_rate("1.5"), Ok(1_500_000_000));
    }

    fn day(m: i8, d: i8) -> Date {
        Date::from_ymd(2026, m, d).unwrap()
    }

    fn rate(from: &str, to: &str, text: &str, on: Date) -> Rate {
        Rate {
            from: from.to_string(),
            to: to.to_string(),
            ppb: parse_rate(text).unwrap(),
            effective_on: on,
            source: "test".to_string(),
        }
    }

    #[test]
    fn a_rate_is_read_exactly() {
        assert_eq!(parse_rate("1"), Ok(1_000_000_000));
        assert_eq!(parse_rate("1.27"), Ok(1_270_000_000));
        assert_eq!(parse_rate("0.000000001"), Ok(1));
        assert_eq!(parse_rate("999999.999999999"), Ok(999_999_999_999_999));
        for bad in [
            "",
            ".",
            "1.",
            ".5",
            "0",
            "0.0",
            "-1",
            "1e3",
            "1,5",
            " 1",
            "1.0000000001",
            "1000000",
            "abc",
            "1.2.3",
        ] {
            assert!(parse_rate(bad).is_err(), "{bad:?} should be refused");
        }
    }

    #[test]
    fn a_rate_reads_back_as_written_without_trailing_zeros() {
        for text in ["1", "1.27", "0.000000001", "0.5", "123.456789012"] {
            assert_eq!(format_rate(parse_rate(text).unwrap()), text);
        }
        assert_eq!(format_rate(parse_rate("1.2700").unwrap()), "1.27");
    }

    #[test]
    fn currencies_and_sources_are_checked() {
        for good in ["GBP", "JPY", "KWD", "CLF", "INR"] {
            assert!(currency(good).is_ok(), "{good:?}");
        }
        for bad in ["gbp", "GB", "GBPP", "G2P", "", "£££", "ZZZ", "XAU"] {
            assert!(currency(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            source("  ECB   reference rate "),
            Ok("ECB reference rate".to_string())
        );
        assert!(source("   ").is_err());
        assert!(source(&"x".repeat(MAX_SOURCE)).is_ok());
        assert!(source(&"x".repeat(MAX_SOURCE + 1)).is_err());
        assert!(source("a\u{7}b").is_err());
    }

    #[test]
    fn the_latest_rate_on_or_before_the_day_is_chosen() {
        let rates = [
            rate("USD", "GBP", "0.78", day(1, 1)),
            rate("USD", "GBP", "0.80", day(3, 1)),
            rate("USD", "GBP", "0.90", day(9, 1)),
        ];
        let at = |d| pick(&rates, "USD", "GBP", d).map(|p| format_rate(p.rate.ppb));
        assert_eq!(at(day(2, 1)).as_deref(), Some("0.78"));
        assert_eq!(
            at(day(3, 1)).as_deref(),
            Some("0.8"),
            "the day itself counts"
        );
        assert_eq!(at(day(8, 31)).as_deref(), Some("0.8"));
        assert_eq!(at(day(12, 31)).as_deref(), Some("0.9"));
        assert!(
            at(Date::from_ymd(2025, 12, 31).unwrap()).is_none(),
            "none before the first"
        );
    }

    #[test]
    fn the_reverse_pair_is_used_inverted_when_it_is_later_or_alone() {
        let alone = [rate("GBP", "USD", "1.25", day(1, 1))];
        let picked = pick(&alone, "USD", "GBP", day(6, 1)).unwrap();
        assert!(picked.inverted);
        // 125 USD at 1 GBP = 1.25 USD is 100 GBP.
        assert_eq!(convert(12_500, &picked), 10_000);

        let both = [
            rate("USD", "GBP", "0.80", day(1, 1)),
            rate("GBP", "USD", "1.25", day(4, 1)),
        ];
        assert!(
            pick(&both, "USD", "GBP", day(6, 1)).unwrap().inverted,
            "the later one wins"
        );
        assert!(
            !pick(&both, "USD", "GBP", day(2, 1)).unwrap().inverted,
            "the other is not yet in force"
        );

        let tie = [
            rate("USD", "GBP", "0.80", day(4, 1)),
            rate("GBP", "USD", "1.30", day(4, 1)),
        ];
        assert!(
            !pick(&tie, "USD", "GBP", day(4, 1)).unwrap().inverted,
            "a tie goes to the pair's own"
        );
    }

    #[test]
    fn there_is_no_conversion_through_a_third_currency_and_none_from_the_future() {
        let rates = [
            rate("USD", "EUR", "0.9", day(1, 1)),
            rate("EUR", "GBP", "0.85", day(1, 1)),
            rate("USD", "JPY", "150", day(9, 1)),
        ];
        assert!(pick(&rates, "USD", "GBP", day(6, 1)).is_none());
        assert!(pick(&rates, "USD", "JPY", day(6, 1)).is_none());
        assert!(pick(&rates, "USD", "USD", day(6, 1)).is_none());
    }

    #[test]
    fn conversion_rounds_half_to_even() {
        let at = |text: &str| Picked {
            rate: rate("A", "B", text, day(1, 1)),
            inverted: false,
        };
        assert_eq!(convert(10_000, &at("0.8")), 8_000);
        // 5 minor units at 0.5 is 2.5: to the even 2; 7 at 0.5 is 3.5: to the even 4.
        assert_eq!(convert(5, &at("0.5")), 2);
        assert_eq!(convert(7, &at("0.5")), 4);
        // Not at a half, it rounds to nearest.
        assert_eq!(convert(3, &at("0.4")), 1);
        assert_eq!(convert(4, &at("0.4")), 2);
        assert_eq!(convert(0, &at("1.5")), 0);
        assert_eq!(
            convert(-5, &at("0.5")),
            -2,
            "the same on the other side of zero"
        );
        assert_eq!(convert(-7, &at("0.5")), -4);
    }

    #[test]
    fn a_large_amount_does_not_overflow_the_arithmetic() {
        let big = Picked {
            rate: rate("A", "B", "999999.999999999", day(1, 1)),
            inverted: false,
        };
        assert_eq!(
            super::convert(i64::MAX, &big),
            None,
            "it is None, not a wrapped or clamped figure"
        );
        let back = Picked {
            rate: rate("A", "B", "0.000000001", day(1, 1)),
            inverted: true,
        };
        assert_eq!(super::convert(i64::MAX, &back), None);
        let ordinary = Picked {
            rate: rate("A", "B", "1.5", day(1, 1)),
            inverted: false,
        };
        assert_eq!(
            convert(9_000_000_000_000_000, &ordinary),
            13_500_000_000_000_000
        );
    }

    fn picked(from: &str, to: &str, text: &str, inverted: bool) -> Picked {
        Picked {
            rate: rate(from, to, text, day(1, 1)),
            inverted,
        }
    }

    #[test]
    fn conversion_scales_by_each_currencys_own_minor_unit() {
        // USD 1.00 (100 cents) at 150 yen is ¥150 (150 minor; the yen has no minor unit), not ¥15,000.
        assert_eq!(convert(100, &picked("USD", "JPY", "150", false)), 150);
        // ¥150 back through the same rate, inverted, is USD 1.00.
        assert_eq!(convert(150, &picked("USD", "JPY", "150", true)), 100);
        // EUR 10.00 (1,000 cents) at 0.33 is KWD 3.300 (3,300 fils; three places).
        assert_eq!(convert(1_000, &picked("EUR", "KWD", "0.33", false)), 3_300);
        // KWD 1.000 (1,000 fils) at 3.03 is EUR 3.03 (303 cents).
        assert_eq!(convert(1_000, &picked("KWD", "EUR", "3.03", false)), 303);
        // KWD 1.000 at 490 yen is ¥490.
        assert_eq!(convert(1_000, &picked("KWD", "JPY", "490", false)), 490);
        // CLF 1.0000 (10,000 minor; four places) at 39,000 Chilean pesos (no minor unit) is CLP 39,000.
        assert_eq!(
            convert(10_000, &picked("CLF", "CLP", "39000", false)),
            39_000
        );
        // USD 100.00 at 0.025 is CLF 2.5000 (25,000 minor).
        assert_eq!(
            convert(10_000, &picked("USD", "CLF", "0.025", false)),
            25_000
        );
        // CLF 2.5000 back, inverted, is USD 100.00.
        assert_eq!(
            convert(25_000, &picked("USD", "CLF", "0.025", true)),
            10_000
        );
        // Same exponent on both sides: unchanged from before (EUR 100.00 at 0.85 is GBP 85.00).
        assert_eq!(convert(10_000, &picked("EUR", "GBP", "0.85", false)), 8_500);
    }

    #[test]
    fn conversion_between_exponents_rounds_once_half_to_even_in_the_target_unit() {
        // USD 0.50 at 1 is ¥0.5: half, to the even ¥0; USD 1.50 is ¥1.5: to the even ¥2.
        assert_eq!(convert(50, &picked("USD", "JPY", "1", false)), 0);
        assert_eq!(convert(150, &picked("USD", "JPY", "1", false)), 2);
        // USD 0.01 at 150 is ¥1.5: to ¥2; USD 0.03 is ¥4.5: to ¥4.
        assert_eq!(convert(1, &picked("USD", "JPY", "150", false)), 2);
        assert_eq!(convert(3, &picked("USD", "JPY", "150", false)), 4);
        // ¥1 at 1 USD = 150 JPY is USD 0.00666…: to the nearest cent, USD 0.01.
        assert_eq!(convert(1, &picked("USD", "JPY", "150", true)), 1);
        // JPY 1 at 0.0025 KWD is KWD 0.0025: half of a fils, to the even 2 fils; JPY 3 is 7.5 fils, to 8.
        assert_eq!(convert(1, &picked("JPY", "KWD", "0.0025", false)), 2);
        assert_eq!(convert(3, &picked("JPY", "KWD", "0.0025", false)), 8);
        // KWD 0.001 (1 fils) at 3.25 EUR is EUR 0.00325: under half a cent, to EUR 0.00.
        assert_eq!(convert(1, &picked("KWD", "EUR", "3.25", false)), 0);
        // CLF 0.0001 at 39,000 is CLP 3.9: to CLP 4; negative amounts round the same way.
        assert_eq!(convert(1, &picked("CLF", "CLP", "39000", false)), 4);
        assert_eq!(convert(-150, &picked("USD", "JPY", "1", false)), -2);
    }

    #[test]
    fn a_large_amount_into_a_four_place_currency_is_none_rather_than_wrapped() {
        let big = picked("JPY", "CLF", "999999.999999999", false);
        assert_eq!(super::convert(i64::MAX, &big), None);
        assert_eq!(super::convert(i64::MIN + 1, &big), None);
    }

    fn row(group: &str, currency: &str, value: i64) -> (String, String, i64) {
        (group.to_string(), currency.to_string(), value)
    }

    #[test]
    fn rows_are_converted_once_merged_and_what_has_no_rate_is_counted() {
        let rates = [
            rate("USD", "GBP", "0.8", day(1, 1)),
            rate("EUR", "GBP", "0.85", day(1, 1)),
        ];
        let rows = [
            row("open", "GBP", 10_000),
            row("open", "USD", 5_000),
            row("won", "EUR", 2_000),
            row("won", "JPY", 777),
            row("lost", "JPY", 223),
        ];
        let done = convert_rows(&rows, "GBP", day(6, 1), &rates);
        // open: 10,000 + 4,000; won: 1,700 (the yen left out); lost has nothing left.
        assert_eq!(
            done.rows,
            [("open".to_string(), 14_000), ("won".to_string(), 1_700)]
        );
        assert_eq!(
            done.left_out,
            [LeftOut {
                currency: "JPY".to_string(),
                groups: 2,
                amount_minor: 1_000
            }]
        );
        let used: Vec<&str> = done.used.iter().map(|(c, _)| c.as_str()).collect();
        assert_eq!(
            used,
            ["EUR", "USD"],
            "by currency; GBP needed no rate, JPY had none"
        );
    }

    #[test]
    fn a_sum_already_in_the_target_is_never_touched_and_ties_sort_by_group() {
        let rows = [row("b", "GBP", 5), row("a", "GBP", 5), row("c", "GBP", 9)];
        let done = convert_rows(&rows, "GBP", day(6, 1), &[]);
        assert_eq!(
            done.rows,
            [
                ("c".to_string(), 9),
                ("a".to_string(), 5),
                ("b".to_string(), 5)
            ]
        );
        assert!(done.used.is_empty() && done.left_out.is_empty());
    }

    #[test]
    fn the_date_decides_which_rate_a_report_uses() {
        let rates = [
            rate("USD", "GBP", "0.80", day(1, 1)),
            rate("USD", "GBP", "0.90", day(6, 1)),
        ];
        let rows = [row("g", "USD", 1_000)];
        assert_eq!(
            convert_rows(&rows, "GBP", day(5, 31), &rates).rows[0].1,
            800
        );
        assert_eq!(convert_rows(&rows, "GBP", day(6, 1), &rates).rows[0].1, 900);
        let before = convert_rows(&rows, "GBP", Date::from_ymd(2025, 1, 1).unwrap(), &rates);
        assert!(before.rows.is_empty());
        assert_eq!(
            before.left_out.len(),
            1,
            "before any rate, nothing is converted at one-to-one"
        );
    }

    #[test]
    fn each_deal_is_converted_at_the_rate_of_its_own_day() {
        let rates = [
            rate("USD", "GBP", "0.80", day(1, 1)),
            rate("USD", "GBP", "0.50", day(6, 1)),
        ];
        let deals = [
            (day(2, 1), "USD".to_string(), 10_000),
            (day(7, 1), "USD".to_string(), 10_000),
            (day(7, 1), "GBP".to_string(), 1_000),
        ];
        let done = convert_dated(&deals, "GBP", &rates);
        // 8,000 at the January rate, 5,000 at the June rate, and the pounds as they are.
        assert_eq!(done.total, 14_000);
        assert_eq!(done.used.len(), 2);
        assert!(done.left_out.is_empty());
    }

    #[test]
    fn report_rows_are_converted_at_their_own_day_then_merged_by_group() {
        let rates = [
            rate("USD", "GBP", "0.80", day(1, 1)),
            rate("USD", "GBP", "0.50", day(6, 1)),
        ];
        let dated = |group: &str, on: Date, currency: &str, value: i64| {
            (group.to_string(), on, currency.to_string(), value)
        };
        let rows = [
            dated("ann", day(2, 1), "USD", 10_000),
            dated("ann", day(7, 1), "USD", 10_000),
            dated("ann", day(7, 1), "GBP", 1_000),
            dated("bob", day(7, 1), "USD", 4_000),
            // No rate on its day: left out, and the group that had only this has no row.
            dated("cat", day(7, 1), "JPY", 500),
        ];
        let done = convert_rows_dated(&rows, "GBP", &rates);
        // ann: 8,000 + 5,000 + 1,000; bob: 2,000.
        assert_eq!(
            done.rows,
            [("ann".to_string(), 14_000), ("bob".to_string(), 2_000)]
        );
        assert_eq!(done.used.len(), 2, "both USD rates were used");
        assert_eq!(
            done.left_out,
            [LeftOut {
                currency: "JPY".to_string(),
                groups: 1,
                amount_minor: 500
            }]
        );
        let before = [dated(
            "ann",
            day(1, 1) - crate::time::test_operators::test_days(1),
            "USD",
            100,
        )];
        let none = convert_rows_dated(&before, "GBP", &rates);
        assert!(
            none.rows.is_empty() && none.left_out.len() == 1,
            "never one-to-one"
        );
    }

    #[test]
    fn a_deal_before_any_rate_is_left_out_and_counted_never_taken_at_one() {
        let rates = [rate("USD", "GBP", "0.80", day(6, 1))];
        let deals = [
            (day(2, 1), "USD".to_string(), 10_000),
            (day(7, 1), "USD".to_string(), 10_000),
            (day(2, 1), "JPY".to_string(), 500),
        ];
        let done = convert_dated(&deals, "GBP", &rates);
        assert_eq!(done.total, 8_000);
        assert_eq!(
            done.left_out,
            vec![
                LeftOut {
                    currency: "JPY".into(),
                    groups: 1,
                    amount_minor: 500
                },
                LeftOut {
                    currency: "USD".into(),
                    groups: 1,
                    amount_minor: 10_000
                },
            ]
        );
    }

    #[test]
    fn a_reverse_rate_is_inverted_on_the_deals_day_and_each_deal_rounds_once() {
        let rates = [rate("GBP", "USD", "1.25", day(1, 1))];
        // 1 cent at 1/1.25 = 0.8 → 1; three such deals are 3, not 3 × 0.8 rounded once to 2.
        let deals = vec![(day(3, 1), "USD".to_string(), 1); 3];
        let done = convert_dated(&deals, "GBP", &rates);
        assert_eq!(done.total, 3);
        assert!(done.used[0].1.inverted);
        // Whole part overflowing i64 is refused with the same parse error.
        assert!(parse_rate("999999999999999999999999").is_err());
    }
}
