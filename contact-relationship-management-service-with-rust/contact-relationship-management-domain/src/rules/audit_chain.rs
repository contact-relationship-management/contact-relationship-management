//! Tamper-evident audit chain (CRM-T31): each audit row carries the hash of
//! the row before it, so altering, deleting, or reordering any row breaks
//! every later link. Pure and DB-free.
//!
//! Limits, stated: a chain proves internal consistency. Deleting the newest
//! rows leaves a valid shorter chain, so operators should anchor the
//! reported `head` hash outside the database (log shipping, WORM storage).

use super::digest;

/// Before a stored hash, so that it names its algorithm. Rows hashed before this have none and are
/// SHA-256 too (CRM-R116).
const ALGORITHM: &str = "sha256:";

/// The fields of one audit row that the hash covers.
#[derive(Debug, Clone)]
pub struct Link<'a> {
    /// Row id.
    pub id: i64,
    /// Hash of the previous row, empty for the first chained row.
    pub prev_hash: &'a str,
    /// Entity kind.
    pub entity: &'a str,
    /// Entity pid, as text.
    pub entity_pid: &'a str,
    /// Action name.
    pub action: &'a str,
    /// Actor, if any.
    pub actor: Option<&'a str>,
    /// Snapshot as compact JSON text, if any.
    pub snapshot: Option<&'a str>,
    /// Creation time in microseconds since the epoch.
    pub created_micros: i64,
}

fn put(bytes: &mut Vec<u8>, field: &[u8]) {
    // Length-prefix every field so ("ab","c") and ("a","bc") differ.
    bytes.extend_from_slice(&super::bounds::len_u64(field.len()).to_be_bytes());
    bytes.extend_from_slice(field);
}

/// `sha256:` and the SHA-256 over the length-prefixed fields, lowercase hex.
#[must_use]
pub fn hash(link: &Link<'_>) -> String {
    let mut bytes = Vec::new();
    put(&mut bytes, &link.id.to_be_bytes());
    put(&mut bytes, link.prev_hash.as_bytes());
    put(&mut bytes, link.entity.as_bytes());
    put(&mut bytes, link.entity_pid.as_bytes());
    put(&mut bytes, link.action.as_bytes());
    put(&mut bytes, link.actor.map_or(&[][..], str::as_bytes));
    // Distinguish absent from empty.
    put(&mut bytes, &[u8::from(link.actor.is_some())]);
    put(&mut bytes, link.snapshot.map_or(&[][..], str::as_bytes));
    put(&mut bytes, &[u8::from(link.snapshot.is_some())]);
    put(&mut bytes, &link.created_micros.to_be_bytes());
    format!("{ALGORITHM}{}", digest::hex(&digest::sha256(&[&bytes])))
}

/// Whether `stored` is the hash of `link`. A value naming any other algorithm is not: it is
/// reported as a break, never passed.
#[must_use]
pub fn matches(link: &Link<'_>, stored: &str) -> bool {
    let named = hash(link);
    stored == named || Some(stored) == named.strip_prefix(ALGORITHM)
}

/// One stored row as the verifier sees it.
#[derive(Debug, Clone)]
pub struct Stored<'a> {
    /// The hashed fields.
    pub link: Link<'a>,
    /// The stored hash, `None` for rows written before the chain existed.
    pub hash: Option<&'a str>,
}

/// The verifier's verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// Rows examined.
    pub rows: usize,
    /// Rows written before the chain existed (leading, unchained).
    pub legacy_rows: usize,
    /// The newest verified hash, for external anchoring.
    pub head: Option<String>,
    /// The first broken row id and why, if any.
    pub first_break: Option<(i64, &'static str)>,
}

impl Verdict {
    /// Whether the chain is intact.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.first_break.is_none()
    }
}

/// Incremental verifier for audit rows ordered by ascending id, so callers can verify
/// arbitrarily large audit tables in constant memory by streaming batches.
#[derive(Debug, Clone)]
pub struct ChainVerifier {
    verdict: Verdict,
    expected_prev: String,
    chained: bool,
}

impl Default for ChainVerifier {
    fn default() -> Self {
        Self::new()
    }
}

impl ChainVerifier {
    /// Start verifying a chain from genesis.
    #[must_use]
    pub fn new() -> Self {
        Self {
            verdict: Verdict {
                rows: 0,
                legacy_rows: 0,
                head: None,
                first_break: None,
            },
            expected_prev: String::new(),
            chained: false,
        }
    }

    /// Feed the next row in ascending `id` order. Returns `Some(true)` to continue,
    /// `Some(false)` when a break was detected (further rows are ignored), or `None`
    /// on row-count overflow.
    #[must_use]
    pub fn feed(&mut self, row: &Stored<'_>) -> Option<bool> {
        if self.verdict.first_break.is_some() {
            return Some(false);
        }
        self.verdict.rows = self.verdict.rows.checked_add(1)?;
        let Some(stored) = row.hash else {
            if self.chained {
                self.verdict.first_break =
                    Some((row.link.id, "unchained row after the chain began"));
                return Some(false);
            }
            self.verdict.legacy_rows = self.verdict.legacy_rows.checked_add(1)?;
            return Some(true);
        };
        self.chained = true;
        if row.link.prev_hash != self.expected_prev {
            self.verdict.first_break = Some((
                row.link.id,
                "previous-hash link broken (row deleted or reordered)",
            ));
            return Some(false);
        }
        if !matches(&row.link, stored) {
            self.verdict.first_break = Some((row.link.id, "row content does not match its hash"));
            return Some(false);
        }
        self.expected_prev = stored.to_string();
        self.verdict.head = Some(self.expected_prev.clone());
        Some(true)
    }

    /// Finish verification and return the final [`Verdict`].
    #[must_use]
    pub fn finish(self) -> Verdict {
        self.verdict
    }
}

/// Verify rows ordered by ascending id.
#[must_use]
pub fn verify<'a>(rows: impl IntoIterator<Item = Stored<'a>>) -> Option<Verdict> {
    let mut verifier = ChainVerifier::new();
    for row in rows {
        if !verifier.feed(&row)? {
            break;
        }
    }
    Some(verifier.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    // The rules answer `None` on overflow; most tests are about the figures.
    fn verify<'a>(rows: impl IntoIterator<Item = Stored<'a>>) -> Verdict {
        super::verify(rows).unwrap()
    }

    struct Row {
        id: i64,
        prev: String,
        action: String,
        hash: Option<String>,
    }

    fn link(row: &Row) -> Link<'_> {
        Link {
            id: row.id,
            prev_hash: &row.prev,
            entity: "deal",
            entity_pid: "p",
            action: &row.action,
            actor: Some("a"),
            snapshot: Some("{}"),
            created_micros: 1,
        }
    }

    fn chain(n: i64) -> Vec<Row> {
        let mut rows: Vec<Row> = Vec::new();
        for id in 1..=n {
            let prev = rows.last().and_then(|r| r.hash.clone()).unwrap_or_default();
            let mut row = Row {
                id,
                prev,
                action: format!("act{id}"),
                hash: None,
            };
            row.hash = Some(hash(&link(&row)));
            rows.push(row);
        }
        rows
    }

    fn run(rows: &[Row]) -> Verdict {
        verify(rows.iter().map(|r| Stored {
            link: link(r),
            hash: r.hash.as_deref(),
        }))
    }

    #[test]
    fn intact_chain_verifies_and_reports_head() {
        let rows = chain(3);
        let v = run(&rows);
        assert!(v.ok());
        assert_eq!(v.rows, 3);
        assert_eq!(v.head, rows[2].hash);
    }

    #[test]
    fn empty_chain_is_ok() {
        assert!(run(&[]).ok());
    }

    #[test]
    fn altered_row_is_caught_at_that_row() {
        let mut rows = chain(3);
        rows[1].action = "tampered".into();
        assert_eq!(run(&rows).first_break.map(|b| b.0), Some(2));
    }

    #[test]
    fn deleted_row_is_caught_at_the_next_row() {
        let mut rows = chain(4);
        rows.remove(1);
        assert_eq!(run(&rows).first_break.map(|b| b.0), Some(3));
    }

    #[test]
    fn reordered_rows_are_caught() {
        let mut rows = chain(3);
        rows.swap(1, 2);
        assert!(!run(&rows).ok());
    }

    #[test]
    fn leading_unchained_rows_are_legacy_not_a_break() {
        let mut rows = chain(2);
        rows.insert(
            0,
            Row {
                id: 0,
                prev: String::new(),
                action: "old".into(),
                hash: None,
            },
        );
        let v = run(&rows);
        assert!(v.ok());
        assert_eq!(v.legacy_rows, 1);
    }

    #[test]
    fn unchained_row_after_the_chain_began_is_a_break() {
        let mut rows = chain(2);
        rows.push(Row {
            id: 3,
            prev: String::new(),
            action: "x".into(),
            hash: None,
        });
        assert_eq!(run(&rows).first_break.map(|b| b.0), Some(3));
    }

    #[test]
    fn field_boundaries_are_unambiguous() {
        let a = Link {
            id: 1,
            prev_hash: "",
            entity: "ab",
            entity_pid: "c",
            action: "x",
            actor: None,
            snapshot: None,
            created_micros: 0,
        };
        let b = Link {
            entity: "a",
            entity_pid: "bc",
            ..a.clone()
        };
        assert_ne!(hash(&a), hash(&b));
        let some_empty = Link {
            actor: Some(""),
            ..a.clone()
        };
        assert_ne!(hash(&a), hash(&some_empty));
    }

    #[test]
    fn streaming_verifier_stops_after_first_break() {
        fn to_stored(r: &Row) -> Stored<'_> {
            Stored {
                link: link(r),
                hash: r.hash.as_deref(),
            }
        }
        let mut rows = chain(3);
        rows[1].action = "tampered".into();
        let mut verifier = ChainVerifier::default();
        assert_eq!(verifier.feed(&to_stored(&rows[0])), Some(true));
        assert_eq!(verifier.feed(&to_stored(&rows[1])), Some(false));
        assert_eq!(verifier.feed(&to_stored(&rows[2])), Some(false));
        let verdict = verifier.finish();
        assert!(!verdict.ok());
        assert_eq!(verdict.first_break.map(|b| b.0), Some(2));
        assert_eq!(verdict.rows, 2);
    }

    /// CRM-R116: a hash names its algorithm; one from before it did still verifies, and one naming
    /// anything else is a break.
    #[test]
    fn a_hash_names_its_algorithm_and_an_unknown_one_is_a_break() {
        let link = Link {
            id: 1,
            prev_hash: "",
            entity: "contact",
            entity_pid: "p",
            action: "created",
            actor: None,
            snapshot: None,
            created_micros: 0,
        };
        let named = hash(&link);
        let bare = named.strip_prefix(ALGORITHM).unwrap();
        assert_eq!(bare.len(), 64);
        // Declared before the closure, which borrows them for as long as it borrows `named`.
        let unknown = [format!("sha512:{bare}"), format!("sha256:sha256:{bare}")];
        let stored = |hash| Stored {
            link: link.clone(),
            hash: Some(hash),
        };
        for good in [named.as_str(), bare] {
            assert!(verify([stored(good)]).ok(), "{good}");
        }
        for bad in &unknown {
            assert!(!verify([stored(bad)]).ok(), "{bad}");
        }
    }
}
