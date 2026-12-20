// The site's search. A static site has no server to ask, so the unlocalized English pages are prerendered into
// /search-index.json and each locale's pages into /<locale>/search-index.json. This runs in the reader's browser.
// Safe for the browser: no server-only import.

/** One searchable page. `locale` is null on a document, which is English. */
export type Entry = { route: string; title: string; locale: string | null; text: string };

/** One result: the page and a short passage around the first match. */
export type Hit = { entry: Entry; snippet: string };

const SNIPPET_BEFORE = 60;
const SNIPPET_AFTER = 140;

const SCRIPT_LOCALES: readonly { pattern: RegExp; locales: readonly string[] }[] = [
  { pattern: /\p{Script=Arabic}/u, locales: ["ar-001", "ar-dz", "ar-eg", "ur-001"] },
  { pattern: /\p{Script=Han}/u, locales: ["zh-001", "zh-cn", "zh-tw", "zh-th", "ja-001", "ja-jp"] },
  { pattern: /[\p{Script=Hiragana}\p{Script=Katakana}]/u, locales: ["ja-001", "ja-jp"] },
  { pattern: /\p{Script=Hangul}/u, locales: ["ko-001", "ko-kr"] },
  { pattern: /\p{Script=Devanagari}/u, locales: ["hi-001", "hi-in", "hi-np"] },
  { pattern: /\p{Script=Bengali}/u, locales: ["bn-001", "bn-bd", "bn-in"] },
  { pattern: /\p{Script=Cyrillic}/u, locales: ["ru-001", "ru-ru", "ru-by"] },
];

/** The per-locale search indexes to fetch alongside `/search-index.json` for `query` from `locale`. */
export function indexLocalesForQuery(locale: string | null, query: string): string[] {
  const locales = new Set<string>();
  if (locale) locales.add(locale);
  let matchedScript = false;
  for (const rule of SCRIPT_LOCALES) {
    if (rule.pattern.test(query)) {
      matchedScript = true;
      for (const code of rule.locales) locales.add(code);
    }
  }
  if (!locale && !matchedScript) locales.add("en-001");
  return [...locales];
}

function count(haystack: string, term: string): number {
  let n = 0;
  for (let at = haystack.indexOf(term); at !== -1; at = haystack.indexOf(term, at + term.length)) n += 1;
  return n;
}

function snippet(text: string, lower: string, term: string): string {
  const at = lower.indexOf(term);
  if (at === -1) return text.slice(0, SNIPPET_BEFORE + SNIPPET_AFTER);
  const start = Math.max(0, at - SNIPPET_BEFORE);
  const end = Math.min(text.length, at + SNIPPET_AFTER);
  return `${start > 0 ? "…" : ""}${text.slice(start, end)}${end < text.length ? "…" : ""}`;
}

/** The pages that hold every word of `query`, those with a word in the title first, then by how often they occur. */
export function search(entries: readonly Entry[], query: string): Hit[] {
  const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (terms.length === 0) return [];
  const scored: { hit: Hit; score: number }[] = [];
  for (const entry of entries) {
    const title = entry.title.toLowerCase();
    const text = entry.text.toLowerCase();
    if (!terms.every((term) => title.includes(term) || text.includes(term))) continue;
    const inTitle = terms.filter((term) => title.includes(term)).length;
    const score = inTitle * 1000 + terms.reduce((sum, term) => sum + count(text, term), 0);
    scored.push({ hit: { entry, snippet: snippet(entry.text, text, terms[0]!) }, score });
  }
  return scored.sort((a, b) => b.score - a.score).map((s) => s.hit);
}
