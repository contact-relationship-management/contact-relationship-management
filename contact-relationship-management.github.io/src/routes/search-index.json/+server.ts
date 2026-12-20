import { json } from "@sveltejs/kit";
import { COMPARE_PAGES, DOC_PAGES } from "#lib/site.js";
import { entry } from "#lib/server/search-index.js";

// Unlocalized English search index, written at build time.
// Per-locale pages live at /<locale>/search-index.json so each file stays small.
export const prerender = true;

export function GET(): Response {
  return json([
    entry("locales/en-001/index.md", "/", null),
    ...DOC_PAGES.map((d) => entry(d.path, `/${d.slug}/`, null)),
    ...COMPARE_PAGES.map((c) => entry(`docs/compare/${c}.md`, `/compare/${c}/`, null)),
  ]);
}
