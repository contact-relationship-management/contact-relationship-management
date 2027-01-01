# Changelog

## Unreleased

### Changed

- Mutation tests run with cargo-nextest, which kills a test that a mutant makes hang.

## 0.2.7 — 2027-01-01

### Fixed

- With a default calling code, a number typed with fewer than seven digits, such as a short extension, is no longer read
  as a phone (CRM-T562). In a numbering plan that uses such short numbers, the national form no longer matches the
  international one.
- The library's API is unchanged. A test was adjusted for the Rust 1.101 lints.

## 0.2.6 — 2026-12-27

### Changed

- Updated the packaged lockfile to `cc` 1.16.0 and `proc-macro2` 1.0.112. Matching rules are unchanged (CRM-T477).

## 0.2.5 — 2026-12-26

### Changed

- `rust-version` is now `1.99` (up from `1.98`) to match the service workspace after upgrading to `axa` `0.31.0` (CRM-T451).

## 0.2.4 — 2026-12-23

- Vowel signs, tone marks and voicing marks in Indic, Thai, Japanese and other scripts are part of a name and are compared; accents in Latin, Greek and Cyrillic, Hebrew points and Arabic vowel signs are still ignored. Scores for names in those scripts change (CRM-T425).
- `+44 (0)20 7946 0958` is the same number as `+44 20 7946 0958`: a trunk prefix in brackets after the calling code is dropped where that code's plan has one (CRM-T425).
- A display name of a title and one word (`Mr Smith`, `Frau Schmidt`) gives the family name, not the given name. `M`, `Pan`, `Pani`, `San` and `Kun` come off as titles only beside a whole name, so `M Smith` keeps its initial (CRM-T425).
- The labelled fixture has 110 pairs, and the README's tables are regenerated (CRM-T425).

## 0.2.3 — 2026-12-20

- With default calling code `1`, an eleven-digit number starting with `1` is read as carrying the code, so
  `1 415 555 0100` agrees in full with `415 555 0100` and `+1 415 555 0100` instead of only by suffix
  (CRM-T370).
- The tuning test checks the README's precision, recall and calibration tables against the labelled
  fixture, with all fields and with email and phone withheld (CRM-T328).
- Optimized `[profile.dev.package."*"]`, `[profile.test]`, and `[profile.release]` overflow-check settings (CRM-T418).
- Updated `Cargo.lock` dependencies (`serde` 1.0.230, `cc` 1.14.0, `autocfg` 1.5.2, `find-msvc-tools` 0.1.18).

## 0.2.2

- Licence expression: `CC-BY-SA-4.0` replaces `CC-BY-NC-SA-4.0` (2026-11-24, at the owner's request). Releases already published keep the expression they were published with.
- Phone comparisons preserve all 770 Unicode 18.0 decimal digits, including Adlam and mixed-script numbers (CRM-T270).
- Two national phone numbers compared without a default calling code must agree on every digit, including a leading zero (CRM-T271).
- A national number matching only the suffix of an international number is partial evidence, not
  full agreement, unless a configured calling code normalizes both into the same international
  number. A labelled twelve-pair corpus records why and the effect on verdicts (CRM-T273).
- Mutation testing (CRM-T259): `.cargo/mutants.toml`, with one equivalent mutant named and why.
  New unit tests pin the probability as the prior plus the weights, a partial field's weight, a field
  on one side only, the single-letter initial, a tie that is not a swap, a title's word overlap, the
  family name of a three-word name, a name that is only a title or a suffix, the ideographic space,
  and the open bounds of `MatchConfig::validate`. `email` drops two checks that the rest of it
  already made (an empty domain has no dot; an empty local part is refused after Gmail's folding).

## 0.2.1

No change in behaviour or public API.

- `rust-version` is 1.98, down from 1.99 (CRM-T225; 1.97 until the toolchain moved to 1.100.0, `62dc845`). `cargo +1.98
  check --all-targets` passes.
- The dependency minimums are the versions in use: `strsim` 0.11.1, `unicode-normalization` 0.1.26 (and `criterion`
  0.8.2 for the benchmarks).
- rustfmt 1.100.0 layout, and `map_or_default` where clippy 1.100.0 asks for it.

## 0.2.0

Breaking. Published to crates.io on 2026-10-31 by the maintainer; the service depends on it from the same day.

- Words by language (CRM-T169): honorifics, name suffixes and legal-form words are per-language data in a new `words`
  module (English and a dozen other languages, in Latin, Cyrillic, Arabic and Devanagari), and a script without spaces
  has its joined honorifics (`女士`, `様`, `님`) and legal forms (`有限公司`, `株式会社`, `주식회사`) stripped from a word's end
  or start. The nickname table adds German, Spanish, French, Italian, Portuguese, Russian (Latin and Cyrillic), Polish
  and Dutch classes and the romanisations of some Arabic names. All lists apply to every contact. Drafted without a
  speaker of each language checking them. Behaviour change, not an API change.
- Phones in every script (CRM-T170): digits typed in ASCII, full width or any of 31 Unicode decimal digit sets (the
  workforce planning service's table, WPM-T382) are read, so the same line typed in Arabic-Indic and in ASCII digits
  agrees. With `default_calling_code`, a national number's trunk prefix is dropped only where the code's plan has one
  (`TRUNK_PREFIXES`: `0`, `8` or `06`, or none for Italy, Spain, Portugal, Greece, Poland, Czechia, Denmark, Norway and
  the other closed plans listed); a code not in the table drops nothing (it dropped a leading `0` for every code). The
  table is from public summaries of national plans and was not checked against each regulator. Behaviour change, not an
  API change.
- `ConfigError` is now a `#[non_exhaustive]` enum (`OutOfRange`, `ThresholdsOutOfOrder`,
  `SimilarityBandsOutOfOrder`, `NotDiscriminating`, `CallingCode`), where it was a tuple struct holding a
  `String`. Its `Display` text is unchanged.
- `Field`, `Outcome`, `Verdict`, `MatchResult` and `FieldScore` are `#[non_exhaustive]`, so later
  additions are not breaking. Code that matches them exhaustively needs a wildcard arm; nothing else changes
  for code that reads them.
- `Contact`, `MatchConfig`, `FieldParameters` and `Ranked` stay constructible (see the README, "Changing the API").
- A criterion benchmark (`cargo bench`, `benches/matching.rs`); results are in the repository's `BENCHMARKS.md`.
- Lints: `clippy::pedantic`, `unwrap_used` and `expect_used` are on; the library needed no change.

## 0.1.2

- `Matcher::config` is now a `const fn`. No behaviour change.
  Published to crates.io on 2026-10-20.

## 0.1.1

- Default `match_threshold` raised from 0.9 to 0.99, from a labelled set of
  105 synthetic pairs (`tests/fixtures/pairs.json`): different pairs called
  `Match` fell from 17 to 5 at the cost of one true match. Other defaults
  unchanged. Probabilities are over-confident; see the README's "Tuning".
  Behaviour change: contacts scoring 0.90 to 0.99 are now `Review`, not `Match`.
  Published to crates.io on 2026-10-20.

## 0.1.0

- First version: Fellegi–Sunter matching of two contacts (given and family
  name, email, phone, organisation, job title), nicknames, initials, swapped
  names, a certain match on a shared `person_ref`, batch scoring and ranking,
  and a validated configuration that loads from JSON. Published to crates.io
  on 2026-10-19; used by the service's duplicates endpoint.
