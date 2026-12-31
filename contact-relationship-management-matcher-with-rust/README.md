# Contact matcher

The probability that two contact records are the same person, with the reasons.

```rust
use contact_relationship_management_matcher::{Contact, Matcher, Verdict};

let matcher = Matcher::default();
let a = Contact::new().given_name("Robert").family_name("Smith")
    .email("rob.smith@example.com").organization("Acme Inc.");
let b = Contact::new().display_name("Bob Smith")
    .email("Rob.Smith@Example.com").organization("ACME");

let result = matcher.compare(&a, &b);
assert_eq!(result.verdict, Verdict::Match);
println!("{:.4}", result.probability);
for f in &result.fields {
    println!("{:?}: {:?} (weight {:+.2})", f.field, f.outcome, f.weight);
}
```

## How it works

Fellegi–Sunter record linkage. Every field is `Agree`, `Partial`, `Disagree` or
`Missing`. An agreement adds `ln(m / u)` to the log-odds of a match, a
disagreement adds `ln((1 - m) / (1 - u))`, a partial agreement lands in
between, and a missing field adds nothing. `m` is how often the field agrees
for the same person; `u` how often it agrees by coincidence. The log-odds start
from a `prior` and become the probability. Two thresholds turn that into a
`Verdict`: `Match`, `Review` or `NonMatch`.

| Field | Agrees when |
|---|---|
| Given name | equal, a known nickname (`Bob`/`Robert`), or close by Jaro–Winkler; an initial is a partial agreement. Only the first word counts. |
| Family name | equal or close, ignoring case, accents and apostrophes. |
| Email | any shared address; Gmail dots and `+tags` ignored. |
| Phone | any shared number; an unconfigured national-to-international suffix is partial evidence. |
| Organisation | equal after dropping `Inc`, `Ltd`, `GmbH` and the like. |
| Job title | close, or the same words in any order, with `VP`, `CTO`, `Sr` spelled out. |

Also: given and family names that match better swapped are swapped, and
`names_swapped` says so; a display name fills in a missing given or family name
(`Dr Ana Ruiz`, `Ruiz, Ana`, `Ana van der Berg`); a shared `person_ref` is a
certain match (`deterministic`); `compare(a, b)` equals `compare(b, a)`.

`compare_one_to_many` scores a query against candidates, and
`rank_one_to_many` returns them best first in a stable order, leaving out
non-matches.

## Configuration

`MatchConfig` holds the prior, thresholds, each field's `m` and `u`, and a few
options (`fold_gmail`, `default_calling_code`, extra `nicknames`). It loads from
JSON, every key is optional, and `Matcher::new` refuses values that make no
sense (a probability outside `(0, 1)`, an `m` not above its `u`, thresholds out
of order). The refusal is a `ConfigError`, an enum that says which setting.

**The defaults are checked against synthetic pairs, not fitted to your data.**
Tune them on pairs you have already reviewed before you act on a `Match`
automatically.

## Tuning

The matcher authors labelled the synthetic pairs in `tests/fixtures/pairs.json`. They include nicknames,
initials, changed surnames, job changes, sparse records, shared contact details and similar names at one employer.
Both runs below use the same pairs and preserve any shared person reference. The second run removes email
and phone from both records, as in the service's first comparison.

Precision gives the share of pairs at or above a threshold that were labelled as the same person. Recall
gives the share of all same-person pairs that reached that threshold. In the calibration tables, compare
the mean score with the share actually labelled as the same person in that band. A dash means the rate
has no denominator.

From the matcher directory, run `cargo test --locked --test main tuning::measure -- --exact --nocapture`.
The test prints the Markdown between the calibration markers and checks it against this README. When a
fixture or scoring change moves the figures, review the changed verdicts and replace the marked section
with the printed report. The precision and recall floors run independently of this comparison.

<!-- matcher-calibration:start -->

Matcher 0.2.6 with default settings. The fixture contains 47 pairs labelled as the same person and 63 labelled as different people.

### Full records

| Score at or above | Precision | Recall |
|---|---|---|
| 0.3 | 0.535 | 0.979 |
| 0.5 | 0.622 | 0.979 |
| 0.7 | 0.648 | 0.979 |
| 0.8 | 0.688 | 0.936 |
| 0.9 | 0.705 | 0.915 |
| 0.95 | 0.729 | 0.915 |
| 0.99 | 0.872 | 0.872 |
| 0.999 | 0.941 | 0.681 |

| Score band | Pairs | Labelled same | Mean score | Observed share same |
|---|---|---|---|---|
| [0.00, 0.10) | 14 | 0 | 0.015 | 0.000 |
| [0.10, 0.30) | 10 | 1 | 0.170 | 0.100 |
| [0.30, 0.50) | 12 | 0 | 0.392 | 0.000 |
| [0.50, 0.70) | 3 | 0 | 0.604 | 0.000 |
| [0.70, 0.90) | 10 | 3 | 0.781 | 0.300 |
| [0.90, 0.99) | 14 | 2 | 0.974 | 0.143 |
| [0.99, 1.00] | 47 | 41 | 0.998 | 0.872 |

### Email and phone withheld

| Score at or above | Precision | Recall |
|---|---|---|
| 0.3 | 0.519 | 0.894 |
| 0.5 | 0.600 | 0.894 |
| 0.7 | 0.600 | 0.894 |
| 0.8 | 0.649 | 0.787 |
| 0.9 | 0.660 | 0.745 |
| 0.95 | 0.688 | 0.702 |
| 0.99 | 0.848 | 0.596 |
| 0.999 | 0.818 | 0.191 |

| Score band | Pairs | Labelled same | Mean score | Observed share same |
|---|---|---|---|---|
| [0.00, 0.10) | 18 | 1 | 0.014 | 0.056 |
| [0.10, 0.30) | 11 | 4 | 0.203 | 0.364 |
| [0.30, 0.50) | 11 | 0 | 0.341 | 0.000 |
| [0.50, 0.70) | 0 | 0 | — | — |
| [0.70, 0.90) | 17 | 7 | 0.769 | 0.412 |
| [0.90, 0.99) | 20 | 7 | 0.968 | 0.350 |
| [0.99, 1.00] | 33 | 28 | 0.995 | 0.848 |

<!-- matcher-calibration:end -->

### Interpreting the results

- The default match threshold was raised from 0.9 to 0.99 to reduce false matches. The original
  parameter sweep retained the field weights, prior and review threshold of 0.5.
- At the high end, the mean score exceeds the observed share of true matches. Names, employers and
  job titles can agree together for different people. Withholding email and phone also makes matches
  involving surname or job changes easier to miss.
- To explore other settings, run `cargo test --locked --test main tuning::sweep -- --exact --ignored --nocapture`.
- **An unconfigured national-to-international suffix is ambiguous.** Six
  labelled same-line and six different-line suffix pairs across six calling-code
  plans gave the suffix alone 50% precision by construction: both labels had
  exactly the same phone evidence. Full phone agreement would move every
  phone-only pair to `Review` and every same-name pair to `Match`; partial
  evidence leaves those groups at `NonMatch` and `Review`. The corpus measures
  the ambiguity, not real-world prevalence; see `tests/phone_suffix.rs`.

**Limits of this evidence.** The pairs are synthetic and were written by the
people who wrote the matcher, which flatters it even with the hard cases in. They
show how the matcher treats the cases someone thought of, not how it performs on
real contacts. Real tuning needs pairs a person has reviewed, drawn from your
own data, under the same data-protection rules as that data.

## Limits

- Fields are treated as independent, which over-states confidence when they
  are correlated (the same name and the same employer, say).
- The nickname classes, honorifics, name suffixes and legal-form words are
  per-language data (`src/nicknames.rs`, `src/words.rs`): English and a dozen
  other languages, including Arabic, Hindi, Russian, Chinese, Japanese and Korean
  forms, all applied to every contact. They were drafted without a speaker of
  each language checking them. The name particles are still European. A name
  written without spaces (Chinese, Japanese, Korean) is not split into given and
  family names, and Jaro–Winkler suits Latin scripts best.
- Accents are ignored in Latin, Greek and Cyrillic, as are Hebrew points and Arabic vowel signs. In every
  other script marks are part of the name, so `राम` and `रोमा` differ. Two names that differ
  by one mark can still agree as a close spelling, as `Jon` and `John` do.
- A single word after a title such as `Mr`, `Dr` or `Frau` is read as the family name, and after `Sir` or
  no title as the given name. `M`, `Pan`, `Pani`, `San` and `Kun` are also initials or names, so they are set
  aside as titles only beside a whole name: `M. Jean Dupont` loses the `M`, `M. Dupont` does not.
- Phones are compared as digits (typed in any Unicode decimal digit set or in full width). Exact
  numbers in the same scope agree. With no configured calling code, a national number that is the
  suffix of an international one is only partial evidence because its numbering plan is unknown.
  There is no country-code database beyond a table of which calling codes' plans have a trunk
  prefix (`0`, `8` or `06`) to drop from a national number, or from brackets after the calling code
  (`+44 (0)20 …`), and a code not in it drops nothing.
  With default code `1`, ten digits gain the `1`, and eleven starting with `1` are read as carrying it.
  A phone needs seven digits, and a default code does not count towards them: `12345` is no phone with or without one.
- No date of birth or address.
- It is advice. It merges and deletes nothing.

## Changing the API

`Field`, `Outcome`, `Verdict` and `ConfigError` are `#[non_exhaustive]`, so a new
variant is not a breaking change; match them with a wildcard arm. So are the result
types `MatchResult` and `FieldScore`, which you read and do not build.
`Contact`, `MatchConfig` and `FieldParameters` are not: you build them with
`..Default::default()`, which `#[non_exhaustive]` would forbid. `Ranked` is not
either: the service builds it to re-sort and re-score candidates. Adding a field to
one of those is therefore a breaking change, and goes out in a new minor version
while the crate is 0.x.

## Privacy

Contact data is personal data. The crate stores nothing, logs nothing and does
no input or output: hand it what the comparison needs and drop it afterwards.
In the CRM, email addresses live on the person record and are fetched at
comparison time.

## Checks

```bash
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cargo semver-checks   # against the last published version
```

Traces to CRM-R23 and CRM-T60 in the repository's [spec](../spec/).
