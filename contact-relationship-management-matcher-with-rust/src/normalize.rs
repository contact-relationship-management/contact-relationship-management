//! Turning free text into comparable forms.

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// Whether a mark on `base` is an accent or an optional vowel sign, which people leave out when
/// typing: in the Latin, Greek, Cyrillic, Hebrew and Arabic blocks. In other scripts (Devanagari,
/// Thai, kana and the like) a mark is a vowel, a tone or a voicing and tells two names apart.
const fn marks_are_optional(base: char) -> bool {
    matches!(
        base,
        '\u{0000}'..='\u{06ff}'
            | '\u{0750}'..='\u{077f}'
            | '\u{0870}'..='\u{08ff}'
            | '\u{1c80}'..='\u{1c8f}'
            | '\u{1d00}'..='\u{1dbf}'
            | '\u{1e00}'..='\u{1fff}'
            | '\u{2c60}'..='\u{2c7f}'
            | '\u{a640}'..='\u{a69f}'
            | '\u{a720}'..='\u{a7ff}'
            | '\u{ab30}'..='\u{ab6f}'
            | '\u{fb00}'..='\u{fdff}'
            | '\u{fe70}'..='\u{feff}'
    )
}

/// Lower-case, strip accents (`Siân` → `sian`) but keep the marks that spell a word
/// ([`marks_are_optional`]), drop apostrophes (`O'Brien` → `obrien`), turn every other
/// non-alphanumeric run into one space, and trim.
pub(crate) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // Whether the marks after the last letter are kept; one with no letter before it is dropped.
    let mut keep_marks = false;
    for c in text.nfd() {
        if is_combining_mark(c) {
            if keep_marks {
                out.push(c);
            }
            continue;
        }
        keep_marks = c.is_alphanumeric() && !marks_are_optional(c);
        if c == '\'' || c == '\u{2019}' {
            continue;
        }
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with(' ') && !out.is_empty() {
            out.push(' ');
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

use crate::words::{
    ALSO_NAMES, FAMILY_NAME_TITLES, HONORIFIC_SET, JOINED_HONORIFIC_LIST, JOINED_LEGAL_LIST,
    LEGAL_SET, SUFFIX_SET, strip_joined,
};

/// A name split into the two parts the matcher compares, both folded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Name {
    /// First word of the given name.
    pub given: String,
    /// The whole family name.
    pub family: String,
}

/// Work out the given and family names of a contact, from the explicit
/// fields first and the display name for whatever is missing.
pub(crate) fn name_of(given: Option<&str>, family: Option<&str>, display: Option<&str>) -> Name {
    let first_word = |s: &str| fold(s).split(' ').next().unwrap_or("").to_string();
    let mut name = Name {
        given: given.map_or_default(first_word),
        family: family.map_or_default(fold),
    };
    if (name.given.is_empty() || name.family.is_empty())
        && let Some(display) = display
    {
        let from_display = split_display(display);
        if name.given.is_empty() {
            name.given = from_display.given;
        }
        if name.family.is_empty() {
            name.family = from_display.family;
        }
    }
    name
}

fn split_display(display: &str) -> Name {
    // "Ruiz, Ana" is family first.
    if let Some((family, given)) = display.split_once(',') {
        let (given, _) = strip_titles(&fold(given));
        return Name {
            given: given.first().cloned().unwrap_or_default(),
            family: strip_titles(&fold(family)).0.join(" "),
        };
    }
    let (words, title) = strip_titles(&fold(display));
    match words.as_slice() {
        [] => Name::default(),
        // "Mr Smith" is a family name; "Cher" and "Sir Elton" are given names.
        [only] if title.is_some_and(|t| FAMILY_NAME_TITLES.contains(&t.as_str())) => Name {
            given: String::new(),
            family: only.clone(),
        },
        [only] => Name {
            given: only.clone(),
            family: String::new(),
        },
        [first, ..] => Name {
            given: first.clone(),
            // A particle starts the family name: "ana van der berg".
            family: words[family_start(&words)..].join(" "),
        },
    }
}

const PARTICLES: &[&str] = &[
    "van", "von", "de", "del", "della", "der", "den", "di", "da", "la", "le", "bin", "al",
];

/// Index where the family name starts: the last word, or the earliest
/// particle (`van`, `de`, …) after the first word.
fn family_start(words: &[String]) -> usize {
    words
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, w)| PARTICLES.contains(&w.as_str()))
        .map_or(words.len() - 1, |(i, _)| i)
}

/// The words of a folded name without honorifics before it and suffixes after it, in any of the
/// languages of [`crate::words`]; a title joined to the end of a word (`王芳女士`) comes off too.
/// With them, the honorific that stood next to the name, if there was one. A word that is also an
/// initial or a name ([`ALSO_NAMES`]) comes off only when two words are left without it.
fn strip_titles(folded: &str) -> (Vec<String>, Option<String>) {
    let least = |word: &str| if ALSO_NAMES.contains(&word) { 2 } else { 1 };
    let mut words: Vec<String> = folded
        .split_whitespace()
        .map(|w| strip_joined(w, &JOINED_HONORIFIC_LIST, false))
        .collect();
    let mut title = None;
    while let Some(first) = words.first()
        && words.len() > least(first)
        && HONORIFIC_SET.contains(first)
    {
        title = Some(words.remove(0));
    }
    while let Some(last) = words.last()
        && words.len() > least(last)
        && SUFFIX_SET.contains(last)
    {
        words.pop();
    }
    (words, title)
}

/// Canonical form of an email address, or `None` if it is not one.
pub(crate) fn email(raw: &str, fold_gmail: bool) -> Option<String> {
    let trimmed = raw.trim();
    let trimmed = trimmed
        .strip_prefix("mailto:")
        .unwrap_or(trimmed)
        .trim()
        .to_lowercase();
    let (local, domain) = trimmed.rsplit_once('@')?;
    // An empty domain has no dot, and an empty local part is refused below, after Gmail's folding.
    if !domain.contains('.') || trimmed.chars().any(char::is_whitespace) {
        return None;
    }
    let (local, domain) = if fold_gmail && (domain == "gmail.com" || domain == "googlemail.com") {
        let local = local.split('+').next().unwrap_or(local).replace('.', "");
        (local, "gmail.com".to_string())
    } else {
        (local.to_string(), domain.to_string())
    };
    if local.is_empty() {
        return None;
    }
    Some(format!("{local}@{domain}"))
}

/// Unicode 18.0 decimal zeros in code-point order, from ICU 79.1
/// (`u_charDigitValue(c) == 0`). Each starts a sequence of ten decimal digits.
const DIGIT_ZEROS: &[u32] = &[
    0x0030, 0x0660, 0x06f0, 0x07c0, 0x0966, 0x09e6, 0x0a66, 0x0ae6, 0x0b66, 0x0be6, 0x0c66, 0x0ce6,
    0x0d66, 0x0de6, 0x0e50, 0x0ed0, 0x0f20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80,
    0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0,
    0xff10, 0x104a0, 0x10d30, 0x10d40, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450,
    0x114d0, 0x11650, 0x116c0, 0x116d0, 0x116da, 0x11730, 0x118e0, 0x11950, 0x11bf0, 0x11c50,
    0x11d50, 0x11da0, 0x11de0, 0x11f50, 0x16130, 0x16a60, 0x16ac0, 0x16b50, 0x16d70, 0x1ccf0,
    0x1d7ce, 0x1d7d8, 0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0, 0x1e5f1, 0x1e950,
    0x1fbf0,
];

/// A full-width form (`＋`, `８`, `（`) as its ASCII one, and the ideographic space as a space, as an
/// East Asian keyboard types them; any other character unchanged.
fn fold_width(c: char) -> char {
    match u32::from(c) {
        0x3000 => ' ',
        code @ 0xff01..=0xff5e => char::from_u32(code - 0xfee0).unwrap_or(c),
        _ => c,
    }
}

/// Map a Unicode decimal digit to its ASCII value.
fn ascii_digit(c: char) -> Option<char> {
    if c.is_ascii() {
        return c.is_ascii_digit().then_some(c);
    }
    let code = u32::from(c);
    let end = DIGIT_ZEROS.partition_point(|&zero| zero <= code);
    let zero = DIGIT_ZEROS[..end].last()?;
    char::from_digit(code - zero, 10)
}

/// The trunk prefix a national number starts with, by country calling code, where the plan has
/// one: `Some("0")` for most, `Some("8")` (Russia and Kazakhstan, Belarus) or `Some("06")`
/// (Hungary) for a few, and `None` for a plan with no trunk prefix, where a leading `0` is part of
/// the number (Italy, San Marino and the Vatican; Spain, Portugal, Greece, Poland, Czechia, the
/// Nordic plans of Denmark, Norway and Iceland; Luxembourg, Malta, Cyprus, Estonia, Latvia, Monaco
/// and Andorra; Qatar, Kuwait, Bahrain and Oman; Singapore, Hong Kong and Macao; Mexico and the
/// Central American plans). From the ITU-T E.164 national numbering plans as summarised in public
/// references, **not checked against each regulator**. A code not listed is treated as having no
/// trunk prefix, so nothing is dropped that may be part of the number. The North American plan
/// (`1`) is handled on its own: a ten-digit national number gets the `1`.
pub(crate) const TRUNK_PREFIXES: &[(&str, Option<&str>)] = &[
    ("20", Some("0")),
    ("212", Some("0")),
    ("213", Some("0")),
    ("216", Some("0")),
    ("233", Some("0")),
    ("234", Some("0")),
    ("251", Some("0")),
    ("254", Some("0")),
    ("255", Some("0")),
    ("256", Some("0")),
    ("27", Some("0")),
    ("30", None),
    ("31", Some("0")),
    ("32", Some("0")),
    ("33", Some("0")),
    ("34", None),
    ("351", None),
    ("352", None),
    ("353", Some("0")),
    ("354", None),
    ("356", None),
    ("357", None),
    ("358", Some("0")),
    ("359", Some("0")),
    ("36", Some("06")),
    ("371", None),
    ("372", None),
    ("375", Some("8")),
    ("376", None),
    ("377", None),
    ("378", None),
    ("379", None),
    ("380", Some("0")),
    ("381", Some("0")),
    ("385", Some("0")),
    ("386", Some("0")),
    ("39", None),
    ("40", Some("0")),
    ("41", Some("0")),
    ("420", None),
    ("421", Some("0")),
    ("43", Some("0")),
    ("44", Some("0")),
    ("45", None),
    ("46", Some("0")),
    ("47", None),
    ("48", None),
    ("49", Some("0")),
    ("501", None),
    ("502", None),
    ("503", None),
    ("504", None),
    ("505", None),
    ("506", None),
    ("507", None),
    ("51", Some("0")),
    ("52", None),
    ("54", Some("0")),
    ("55", Some("0")),
    ("60", Some("0")),
    ("61", Some("0")),
    ("62", Some("0")),
    ("63", Some("0")),
    ("64", Some("0")),
    ("65", None),
    ("66", Some("0")),
    ("7", Some("8")),
    ("81", Some("0")),
    ("82", Some("0")),
    ("84", Some("0")),
    ("852", None),
    ("853", None),
    ("86", Some("0")),
    ("880", Some("0")),
    ("886", Some("0")),
    ("90", Some("0")),
    ("91", Some("0")),
    ("92", Some("0")),
    ("94", Some("0")),
    ("961", Some("0")),
    ("962", Some("0")),
    ("965", None),
    ("966", Some("0")),
    ("968", None),
    ("971", Some("0")),
    ("972", Some("0")),
    ("973", None),
    ("974", None),
    ("98", Some("0")),
];

/// The trunk prefix of the plan for `code`, if it has one (see [`TRUNK_PREFIXES`]).
pub(crate) fn trunk_prefix(code: &str) -> Option<&'static str> {
    TRUNK_PREFIXES
        .iter()
        .find(|(c, _)| *c == code)
        .and_then(|(_, trunk)| *trunk)
}

/// A phone number reduced to digits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Phone {
    pub digits: String,
    /// Starts with a country calling code.
    pub international: bool,
}

const MIN_PHONE_DIGITS: usize = 7;

/// Find the start of a trailing extension marker (`ext` or `x`) without matching letters inside
/// a prefix word like `"fax: +44..."`. A marker starts only when preceded by a non-alphabetic
/// character (whitespace, digit, punctuation) and followed by a non-alphabetic character or digit.
fn extension_start(lower: &str) -> Option<usize> {
    let bytes = lower.as_bytes();
    for (i, ch) in lower.char_indices() {
        let prev_ok = lower[..i]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_alphabetic());
        if !prev_ok {
            continue;
        }
        if lower[i..].starts_with("ext") {
            let after = bytes.get(i + 3).copied();
            if after.is_none_or(|b| !b.is_ascii_alphabetic()) {
                return Some(i);
            }
        } else if ch == 'x' {
            let after = bytes.get(i + 1).copied();
            if after.is_none_or(|b| !b.is_ascii_alphabetic()) {
                return Some(i);
            }
        }
    }
    None
}

/// The digits of `main`, without a trunk prefix in brackets straight after the calling code of an
/// international number (`+44 (0)20 …`): it is dialled only inside the country. It is dropped only
/// where that code's plan has it ([`trunk_prefix`]), so `+39 (0)6 …` keeps its `0`.
fn dialled_digits(main: &str, plus: bool) -> String {
    let digits_of = |s: &str| s.chars().filter_map(ascii_digit).collect::<String>();
    for (open, _) in main.match_indices('(') {
        let (before, bracket) = main.split_at(open);
        let Some((inside, after)) = bracket.split_once(')') else {
            break;
        };
        let before = digits_of(before);
        let code = if plus {
            Some(before.as_str())
        } else {
            before.strip_prefix("00")
        };
        if code
            .and_then(trunk_prefix)
            .is_some_and(|trunk| digits_of(inside) == trunk)
        {
            return before + &digits_of(after);
        }
    }
    digits_of(main)
}

/// Reduce a phone number to ASCII digits, dropping punctuation, an extension
/// (`x123`, `ext. 123`) and a bracketed trunk prefix after a calling code (`+44 (0)20`).
/// Digits may be typed in any Unicode decimal digit set in [`DIGIT_ZEROS`] or in full width (`＋８１`). With a default calling code, a national number
/// loses its trunk prefix only where that code's plan has one ([`trunk_prefix`]): `020…` with `44`
/// drops the `0`, `06…` with `39` keeps it. Returns `None` when too few digits remain: the default code does not
/// count towards the minimum.
pub(crate) fn phone(raw: &str, default_code: Option<&str>) -> Option<Phone> {
    let lower: String = raw
        .trim()
        .chars()
        .map(fold_width)
        .collect::<String>()
        .to_lowercase();
    let main = extension_start(&lower).map_or(lower.as_str(), |i| &lower[..i]);
    let plus = main.contains('+');
    let mut digits = dialled_digits(main, plus);
    let mut international = plus;
    if !plus && digits.starts_with("00") {
        digits.drain(..2);
        international = true;
    }
    if !international && let Some(code) = default_code {
        // The configured code is not one of the number's own digits: an extension too short to be a phone without a
        // code is not made into one by adding it.
        if digits.len() < MIN_PHONE_DIGITS {
            return None;
        }
        if code == "1" {
            // Ten digits are the national number; eleven starting with 1 already carry the code
            // (no area code starts with 1).
            if digits.len() == 10 {
                digits.insert(0, '1');
                international = true;
            } else if digits.len() == 11 && digits.starts_with('1') {
                international = true;
            }
        } else {
            if let Some(trunk) = trunk_prefix(code)
                && let Some(rest) = digits.strip_prefix(trunk)
            {
                digits = rest.to_string();
            }
            digits.insert_str(0, code);
            international = true;
        }
    }
    (digits.len() >= MIN_PHONE_DIGITS).then_some(Phone {
        digits,
        international,
    })
}

/// Strength of the evidence that two reduced phone numbers describe the same line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PhoneMatch {
    /// The numbers differ.
    None,
    /// A national number is the suffix of an international one, but its calling code is unknown.
    Suffix,
    /// The numbers are exactly equal in the same national or international scope.
    Exact,
}

/// Compare two reduced phone numbers.
pub(crate) fn phone_match(a: &Phone, b: &Phone) -> PhoneMatch {
    if a.international == b.international {
        return if a.digits == b.digits {
            PhoneMatch::Exact
        } else {
            PhoneMatch::None
        };
    }
    let (international, national) = if a.international { (a, b) } else { (b, a) };
    let national = national.digits.trim_start_matches('0');
    if national.len() >= MIN_PHONE_DIGITS && international.digits.ends_with(national) {
        PhoneMatch::Suffix
    } else {
        PhoneMatch::None
    }
}

/// An organisation name without punctuation or legal-form words, in any of the languages of
/// [`crate::words`]; a legal form joined to the start or end of a word (`株式会社`, `有限公司`)
/// comes off too.
pub(crate) fn organization(raw: &str) -> String {
    let folded = fold(&raw.replace('&', " and "));
    let joined: Vec<String> = folded
        .split_whitespace()
        .map(|w| strip_joined(w, &JOINED_LEGAL_LIST, true))
        .collect();
    let words: Vec<&str> = joined
        .iter()
        .map(String::as_str)
        .filter(|w| !LEGAL_SET.contains(*w))
        .collect();
    if words.is_empty() {
        folded
    } else {
        words.join(" ")
    }
}

/// A job title with common abbreviations spelled out.
pub(crate) fn job_title(raw: &str) -> String {
    fold(raw)
        .split_whitespace()
        .map(|w| match w {
            "vp" => "vice president",
            "svp" => "senior vice president",
            "ceo" => "chief executive officer",
            "cto" => "chief technology officer",
            "cfo" => "chief financial officer",
            "coo" => "chief operating officer",
            "cmo" => "chief marketing officer",
            "mgr" => "manager",
            "dir" => "director",
            "eng" => "engineer",
            "sr" => "senior",
            "jr" => "junior",
            "asst" => "assistant",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ideographic_space_is_a_space_and_full_width_forms_are_ascii() {
        assert_eq!(fold_width('\u{3000}'), ' ');
        assert_eq!(fold_width('\u{ff0b}'), '+');
        assert_eq!(fold_width('\u{ff18}'), '8');
        assert_eq!(fold_width('a'), 'a');
        let n = name_of(None, None, Some("王\u{3000}芳"));
        assert_eq!((n.given.as_str(), n.family.as_str()), ("王", "芳"));
    }

    #[test]
    fn folds_case_accents_and_apostrophes() {
        assert_eq!(fold("  Siân  O'Brien-Smith "), "sian obrien smith");
        assert_eq!(fold("José"), "jose");
        assert_eq!(fold("   "), "");
    }

    // A mark is part of the spelling in Indic, Thai and Japanese text, so names that differ only by
    // marks stay different (CRM-T425).
    #[test]
    fn marks_are_dropped_only_where_they_are_accents() {
        for (a, b) in [
            ("राम", "रोमा"),
            ("सीमा", "सोम"),
            ("แก้ว", "แกว"),
            ("がく", "かく"),
            ("ரவி", "ரவ"),
        ] {
            assert_ne!(fold(a), fold(b), "{a} {b}");
        }
        // The word is kept whole, and is the same however its marks are encoded.
        assert_eq!(fold("राम शर्मा"), "राम शर्मा");
        assert_eq!(fold("แก้ว"), "แก้ว");
        assert_eq!(fold("が"), fold("か\u{3099}"));
        // Accents, Arabic vowel signs and Hebrew points still go.
        assert_eq!(fold("Nguyễn"), "nguyen");
        assert_eq!(fold("Άννα"), "αννα");
        assert_eq!(fold("Андрей"), fold("Андреи"));
        assert_eq!(fold("مُحَمَّد"), "محمد");
        assert_eq!(fold("أحمد"), "احمد");
        assert_eq!(fold("דָּוִד"), "דוד");
        // A mark with no letter to sit on is dropped.
        assert_eq!(fold("\u{0301}\u{093e} ana"), "ana");
        assert_eq!(fold("ana - \u{093e}ruiz"), "ana ruiz");
    }

    #[test]
    fn a_lone_name_after_a_courtesy_title_is_the_family_name() {
        let parts = |s| {
            let n = name_of(None, None, Some(s));
            (n.given, n.family)
        };
        let pair = |g: &str, f: &str| (g.to_string(), f.to_string());
        assert_eq!(parts("Mr Smith"), pair("", "smith"));
        assert_eq!(parts("Prof. Dr. Schmidt"), pair("", "schmidt"));
        assert_eq!(parts("Frau Schmidt"), pair("", "schmidt"));
        assert_eq!(parts("Mrs Smith Jr"), pair("", "smith"));
        // A title used with the given name, or a bare name, still gives the given name.
        assert_eq!(parts("Sir Elton"), pair("elton", ""));
        assert_eq!(parts("Prof Sir Elton"), pair("elton", ""));
        assert_eq!(parts("Smith"), pair("smith", ""));
        assert_eq!(parts("Dr"), pair("dr", ""));
        // An explicit given name is kept beside it.
        let n = name_of(Some("Ann"), None, Some("Ms Smith"));
        assert_eq!((n.given, n.family), pair("ann", "smith"));
    }

    // An initial, or a name that is also a title somewhere, is not set aside.
    #[test]
    fn an_initial_or_a_name_is_not_taken_for_a_title() {
        let parts = |s| {
            let n = name_of(None, None, Some(s));
            (n.given, n.family)
        };
        let pair = |g: &str, f: &str| (g.to_string(), f.to_string());
        assert_eq!(parts("M Smith"), pair("m", "smith"));
        assert_eq!(parts("Pan Wei"), pair("pan", "wei"));
        assert_eq!(parts("Li Kun"), pair("li", "kun"));
        assert_eq!(parts("Aung San"), pair("aung", "san"));
        // Beside a whole name, the same words are titles.
        assert_eq!(parts("M. Jean Dupont"), pair("jean", "dupont"));
        assert_eq!(parts("Pani Anna Nowak"), pair("anna", "nowak"));
        assert_eq!(parts("Taro Tanaka-san"), pair("taro", "tanaka"));
    }

    #[test]
    fn a_bracketed_trunk_prefix_after_a_calling_code_is_dropped() {
        let p = |s| phone(s, None).unwrap().digits;
        for s in [
            "+44 (0)20 7946 0958",
            "+44(0)20 7946 0958",
            "+44 (0) 20 7946 0958",
            "0044 (0)20 7946 0958",
            "(+44) (0)20 7946 0958",
            "＋４４（０）２０ ７９４６ ０９５８",
        ] {
            assert_eq!(p(s), "442079460958", "{s}");
        }
        assert_eq!(p("+36 (06) 1 234 5678"), "3612345678");
        // Italy has no trunk prefix: the 0 is part of the number.
        assert_eq!(p("+39 (0)6 1234 5678"), "390612345678");
        // An area code in brackets, a bracket later in the number, and an unlisted plan are kept.
        assert_eq!(p("+44 (20) 7946 0958"), "442079460958");
        assert_eq!(p("+44 20 (0)7946 0958"), "4420079460958");
        assert_eq!(p("+999 (0)123 4567"), "99901234567");
        // A national number is read as before.
        assert_eq!(
            phone("(0)20 7946 0958", None).unwrap().digits,
            "02079460958"
        );
    }

    #[test]
    fn a_default_calling_code_does_not_make_a_short_number_a_phone() {
        for code in ["1", "44", "39", "7", "358"] {
            for s in ["12345", "ext. 12345", "012345", "123456"] {
                assert_eq!(phone(s, Some(code)), None, "{s} with {code}");
            }
        }
        // Seven digits as typed are a phone with or without a code.
        assert_eq!(phone("0123456", Some("44")).unwrap().digits, "44123456");
        assert_eq!(phone("1234567", Some("44")).unwrap().digits, "441234567");
    }

    #[test]
    fn names_come_from_fields_or_display() {
        let n = name_of(Some("Ana Maria"), Some("Ruiz"), None);
        assert_eq!((n.given.as_str(), n.family.as_str()), ("ana", "ruiz"));
        let n = name_of(None, None, Some("Dr Ana Ruiz Jr"));
        assert_eq!((n.given.as_str(), n.family.as_str()), ("ana", "ruiz"));
        let n = name_of(None, None, Some("Ruiz, Ana"));
        assert_eq!((n.given.as_str(), n.family.as_str()), ("ana", "ruiz"));
        let n = name_of(None, None, Some("Ana van der Berg"));
        assert_eq!(
            (n.given.as_str(), n.family.as_str()),
            ("ana", "van der berg")
        );
        // An explicit field wins over the display name.
        let n = name_of(Some("Anna"), None, Some("Ana Ruiz"));
        assert_eq!((n.given.as_str(), n.family.as_str()), ("anna", "ruiz"));
        // Honorifics and suffixes in other languages (CRM-T169).
        let n = name_of(None, None, Some("Frau Anna Schmidt"));
        assert_eq!((n.given.as_str(), n.family.as_str()), ("anna", "schmidt"));
        let n = name_of(None, None, Some("Mme Claire Dubois"));
        assert_eq!((n.given.as_str(), n.family.as_str()), ("claire", "dubois"));
        let n = name_of(None, None, Some("Sra. Lucía Pérez"));
        assert_eq!((n.given.as_str(), n.family.as_str()), ("lucia", "perez"));
        let n = name_of(None, None, Some("João Silva Filho"));
        assert_eq!((n.given.as_str(), n.family.as_str()), ("joao", "silva"));
        let n = name_of(None, None, Some("श्रीमती प्रिया शर्मा"));
        assert_eq!(n.family, fold("शर्मा"));
        let n = name_of(None, None, Some("السيد نور حداد"));
        assert_eq!((n.given, n.family), (fold("نور"), fold("حداد")));
        let n = name_of(None, None, Some("王芳女士"));
        assert_eq!(n.given, "王芳");
        // A single word is a given name.
        let n = name_of(None, None, Some("Cher"));
        assert_eq!((n.given.as_str(), n.family.as_str()), ("cher", ""));
        // With no particle, the family name is the last word only.
        let n = name_of(None, None, Some("Mary Ann Smith"));
        assert_eq!((n.given.as_str(), n.family.as_str()), ("mary", "smith"));
        // A name that is only a title, or only a suffix, keeps it rather than becoming empty.
        let n = name_of(None, None, Some("Dr"));
        assert_eq!((n.given.as_str(), n.family.as_str()), ("dr", ""));
        let n = name_of(None, None, Some("Jr"));
        assert_eq!((n.given.as_str(), n.family.as_str()), ("jr", ""));
    }

    #[test]
    fn emails() {
        assert_eq!(
            email(" Ana@Example.COM ", true).as_deref(),
            Some("ana@example.com")
        );
        assert_eq!(
            email("mailto:ana@example.com", true).as_deref(),
            Some("ana@example.com")
        );
        assert_eq!(
            email("a.n.a+news@gmail.com", true).as_deref(),
            Some("ana@gmail.com")
        );
        assert_eq!(
            email("a.n.a@googlemail.com", true).as_deref(),
            Some("ana@gmail.com")
        );
        assert_eq!(
            email("a.n.a@gmail.com", false).as_deref(),
            Some("a.n.a@gmail.com")
        );
        // Dots count outside Gmail.
        assert_eq!(
            email("a.n.a@example.com", true).as_deref(),
            Some("a.n.a@example.com")
        );
        for bad in [
            "",
            "ana",
            "@example.com",
            "ana@",
            "ana@localhost",
            "a b@x.com",
        ] {
            assert_eq!(email(bad, true), None, "{bad}");
        }
    }

    #[test]
    fn phones() {
        let p = |s| phone(s, None).unwrap();
        assert_eq!(p("+44 20 7946 0958").digits, "442079460958");
        assert_eq!(p("0044 20 7946 0958").digits, "442079460958");
        assert!(p("+1 (415) 555-0100 x22").international);
        assert_eq!(p("(415) 555-0100 ext. 9").digits, "4155550100");
        assert_eq!(phone("12345", None), None);
        assert_eq!(
            phone("020 7946 0958", Some("44")).unwrap().digits,
            "442079460958"
        );
        assert_eq!(
            phone("415 555 0100", Some("1")).unwrap().digits,
            "14155550100"
        );
        // A prefix word containing 'x' ("fax:") must not truncate the number.
        let fax = phone("fax: +44 20 7946 0958", None).unwrap();
        assert_eq!(fax.digits, "442079460958");
        assert!(fax.international);
        // A 7-digit US local number is not prefixed with "1" and stays national (so suffix match works).
        let local = phone("555-0100", Some("1")).unwrap();
        assert_eq!(local.digits, "5550100");
        assert!(!local.international);
        assert_eq!(
            phone_match(&local, &phone("+1 415 555 0100", None).unwrap()),
            PhoneMatch::Suffix
        );
    }

    #[test]
    fn with_default_code_1_a_number_typed_with_the_1_is_the_same_line() {
        let with_code = phone("+1 415 555 0100", Some("1")).unwrap();
        for typed in ["415 555 0100", "1 415 555 0100", "1 (415) 555-0100"] {
            let read = phone(typed, Some("1")).unwrap();
            assert_eq!(read.digits, "14155550100", "{typed}");
            assert_eq!(phone_match(&read, &with_code), PhoneMatch::Exact, "{typed}");
        }
        // Eleven digits that do not start with the code are left as typed.
        assert!(!phone("2 415 555 0100", Some("1")).unwrap().international);
    }

    #[test]
    fn phone_digits_may_be_typed_in_any_script() {
        let p = |s| phone(s, None).unwrap().digits;
        assert_eq!(p("+٩٦٦ ٥٠ ١٢٣ ٤٥٦٧"), "966501234567"); // Arabic-Indic
        assert_eq!(p("+۹۲ ۳۰۰ ۱۲۳۴۵۶۷"), "923001234567"); // Extended Arabic-Indic
        assert_eq!(p("+९१ ९८७६५ ४३२१०"), "919876543210"); // Devanagari
        assert_eq!(p("+৮৮০ ১৭১১ ২৩৪৫৬৭"), "8801711234567"); // Bengali
        assert_eq!(p("＋８１ ９０-１２３４-５６７８"), "819012345678"); // full width
        assert_eq!(p("+66 ๘๑ ๒๓๔ ๕๖๗๘"), "66812345678"); // Thai digits after ASCII
        assert!(
            phone("+٩٦٦ ٥٠", None).is_none(),
            "five digits are too few in any script"
        );
        assert!(
            phone("²³⁴⁵⁶⁷⁸⁹", None).is_none(),
            "superscripts are not digits"
        );
        // The same line typed in two scripts is one line.
        assert_eq!(
            phone_match(
                &phone("+٩٦٦ ٥٠ ١٢٣ ٤٥٦٧", None).unwrap(),
                &phone("+966 50 123 4567", None).unwrap()
            ),
            PhoneMatch::Exact
        );
    }

    #[test]
    fn phone_digit_values_cover_unicode_18_decimal_numbers() {
        use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

        assert_eq!(unicode_properties::UNICODE_VERSION, (18, 0, 0));
        // Decimal sets run from zero to nine. Several mathematical sets are adjacent.
        let mut next = 0;
        for c in char::MIN..=char::MAX {
            let expected = if c.general_category() == GeneralCategory::DecimalNumber {
                let digit = char::from_digit(next, 10);
                next = (next + 1) % 10;
                digit
            } else {
                assert_eq!(next, 0);
                None
            };
            assert_eq!(ascii_digit(c), expected, "U+{:04X}", u32::from(c));
        }
    }

    #[test]
    fn a_trunk_prefix_is_dropped_only_where_the_plan_has_one() {
        let national = |s, code| phone(s, Some(code)).unwrap().digits;
        // The UK, Germany, Japan, India: a 0 trunk prefix.
        assert_eq!(national("020 7946 0958", "44"), "442079460958");
        assert_eq!(national("030 123456", "49"), "4930123456");
        assert_eq!(national("090-1234-5678", "81"), "819012345678");
        assert_eq!(national("098765 43210", "91"), "919876543210");
        // Italy and Spain: no trunk prefix, the 0 is part of the number.
        assert_eq!(national("06 1234 5678", "39"), "390612345678");
        assert_eq!(national("912 345 678", "34"), "34912345678");
        // Russia: the trunk prefix is 8; Hungary: 06.
        assert_eq!(national("8 495 123 45 67", "7"), "74951234567");
        assert_eq!(national("06 1 234 5678", "36"), "3612345678");
        // A plan not in the table drops nothing.
        assert_eq!(national("0 123 4567", "999"), "99901234567");
        // A national Italian number matches the same number written internationally.
        assert_eq!(
            phone_match(
                &phone("06 1234 5678", Some("39")).unwrap(),
                &phone("+39 06 1234 5678", None).unwrap()
            ),
            PhoneMatch::Exact
        );
        // The table is sorted (as text), holds digits only, and names each code once.
        let codes: Vec<&str> = TRUNK_PREFIXES.iter().map(|(c, _)| *c).collect();
        let mut sorted = codes.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, codes, "sorted, each code once");
        assert!(codes.iter().all(|c| c.bytes().all(|b| b.is_ascii_digit())));
    }

    #[test]
    fn phones_compare_across_formats() {
        let p = |s| phone(s, None).unwrap();
        assert_eq!(
            phone_match(&p("+44 20 7946 0958"), &p("0044 2079 460958")),
            PhoneMatch::Exact
        );
        // National against international: the national digits end the other, but the national
        // number's plan is unknown.
        assert_eq!(
            phone_match(&p("+44 20 7946 0958"), &p("020 7946 0958")),
            PhoneMatch::Suffix
        );
        assert_eq!(
            phone_match(&p("+44 20 7946 0958"), &p("020 7946 0959")),
            PhoneMatch::None
        );
        // Two different countries with overlapping digits do not collide.
        assert_eq!(
            phone_match(&p("+44 20 7946 0958"), &p("+49 20 7946 0958")),
            PhoneMatch::None
        );
    }

    #[test]
    fn organizations_and_titles() {
        assert_eq!(organization("The Acme Widgets, Inc."), "acme widgets");
        assert_eq!(organization("Smith & Sons Ltd"), "smith and sons");
        assert_eq!(organization("Inc"), "inc"); // never empty
        // Other languages' legal forms (CRM-T169).
        assert_eq!(
            organization("Müller Maschinenbau GmbH & Co. KG"),
            "muller maschinenbau and"
        );
        assert_eq!(organization("Tata Consultancy Pvt Ltd"), "tata consultancy");
        assert_eq!(organization("Petronas Sdn Bhd"), "petronas");
        assert_eq!(organization("ООО Ромашка"), "ромашка");
        assert_eq!(organization("株式会社山田製作所"), "山田製作所");
        assert_eq!(organization("北京王芳科技有限公司"), "北京王芳科技");
        assert_eq!(organization("Kabushiki KK"), "kabushiki");
        assert_eq!(job_title("Sr. Eng Mgr"), "senior engineer manager");
        assert_eq!(job_title("VP, Sales"), "vice president sales");
        assert_eq!(
            job_title("SVP CFO CMO Dir Jr Asst"),
            "senior vice president chief financial officer chief marketing officer director junior assistant"
        );
    }

    #[test]
    fn name_fallbacks_and_phone_extensions() {
        let n = name_of(Some("Ada"), None, Some("Ada Lovelace"));
        assert_eq!((n.given.as_str(), n.family.as_str()), ("ada", "lovelace"));
        let family_only = name_of(None, Some("Lovelace"), Some("Ada Lovelace"));
        assert_eq!(
            (family_only.given.as_str(), family_only.family.as_str()),
            ("ada", "lovelace")
        );
        let blank_display = name_of(None, None, Some("---"));
        assert_eq!(
            (blank_display.given.as_str(), blank_display.family.as_str()),
            ("", "")
        );
        assert_eq!(
            phone("+44 20 7946 0958 ext. 42", None),
            phone("+44 20 7946 0958", None)
        );
        assert_eq!(
            phone("+44 20 7946 0958 x99", None),
            phone("+44 20 7946 0958", None)
        );
        // Non-extension words starting with "ext" or "x" do not truncate the number.
        assert_eq!(
            phone("+44 20 7946 0958 extra 12", None).unwrap().digits,
            "44207946095812"
        );
        assert_eq!(
            phone("+44 20 7946 0958 xfoo 12", None).unwrap().digits,
            "44207946095812"
        );
        // Non-ASCII non-digit characters below the lowest Unicode digit range are ignored.
        assert_eq!(
            phone("+44 20 7946 0958 é", None),
            phone("+44 20 7946 0958", None)
        );
    }
}
