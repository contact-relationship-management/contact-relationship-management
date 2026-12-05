//! Hostile input for tests (CRM-T373): a seeded generator that mutates good examples into
//! nearly-good ones, which is where parsers go wrong. The same seed gives the same inputs, so a
//! failure repeats. It is not coverage-guided fuzzing, and it does not shrink a failing input.

/// Pieces that parsers tend to treat specially.
const TOKENS: &[&str] = &[
    "",
    ",",
    ";",
    ":",
    ".",
    "..",
    "-",
    "+",
    "=",
    "\"",
    "\"\"",
    "\n",
    "\r\n",
    "\t",
    "\0",
    " ",
    "\u{a0}",
    "\u{feff}",
    "\u{202e}",
    "é",
    "e\u{301}",
    "١",
    "１",
    "𝟙",
    "/",
    "\\",
    "%",
    "%00",
    "@",
    "..@",
    "{",
    "}",
    "[",
    "]",
    "null",
    "true",
    "-0",
    "0",
    "9",
    "00000000000000000000",
    "9223372036854775807",
    "9223372036854775808",
    "-9223372036854775809",
    "1e309",
    "NaN",
    "T",
    "Z",
    "+99:99",
    "t=",
    "v1=",
    "enc:",
    "person:",
    "https://",
    "http://",
    "[::1]",
    "127.0.0.1",
    "😀",
];

/// A repeatable source of numbers (xorshift64).
#[derive(Debug, Clone)]
pub struct Hostile(u64);

impl Hostile {
    /// A generator for `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    /// The next number.
    pub fn number(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13_u32;
        x ^= x >> 7_u32;
        x ^= x << 17_u32;
        self.0 = x;
        x
    }

    /// A number below `bound`, or 0 when `bound` is 0.
    pub fn below(&mut self, bound: usize) -> usize {
        let Ok(bound) = u64::try_from(bound) else {
            return 0;
        };
        match self.number().checked_rem(bound).map(usize::try_from) {
            Some(Ok(n)) => n,
            _ => 0,
        }
    }

    fn token(&mut self) -> &'static str {
        TOKENS.get(self.below(TOKENS.len())).copied().unwrap_or("")
    }

    /// A place in a text of `len` characters, now and then its end.
    fn place(&mut self, len: usize) -> usize {
        if self.below(8) == 0 {
            len
        } else {
            self.below(len)
        }
    }

    /// One of `seeds` (or, now and then, nothing) with up to six characters or tokens inserted,
    /// removed, cut off or replaced.
    pub fn text(&mut self, seeds: &[&str]) -> String {
        let seed = if self.below(8) == 0 {
            ""
        } else {
            seeds.get(self.below(seeds.len())).copied().unwrap_or("")
        };
        let mut chars: Vec<char> = seed.chars().collect();
        for _ in 0..self.below(7) {
            let at = self.place(chars.len());
            match self.below(4) {
                0 => {
                    let token = self.token();
                    chars.splice(at..at, token.chars());
                }
                1 if at < chars.len() => {
                    chars.remove(at);
                }
                2 => chars.truncate(at),
                _ => {
                    let c = match u32::try_from(self.below(0x500)).map(char::from_u32) {
                        Ok(Some(c)) => c,
                        _ => 'x',
                    };
                    match chars.get_mut(at) {
                        Some(slot) => *slot = c,
                        None => chars.push(c),
                    }
                }
            }
        }
        chars.into_iter().collect()
    }

    /// Like [`Self::text`], as bytes, with up to three bytes overwritten, so the result need not
    /// be UTF-8.
    pub fn bytes(&mut self, seeds: &[&str]) -> Vec<u8> {
        let mut bytes = self.text(seeds).into_bytes();
        for _ in 0..self.below(4) {
            let at = self.below(bytes.len());
            let [value, ..] = self.number().to_le_bytes();
            if let Some(slot) = bytes.get_mut(at) {
                *slot = value;
            }
        }
        bytes
    }
}
