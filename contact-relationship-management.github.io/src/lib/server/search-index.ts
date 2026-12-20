// Shared server-only helpers for building the English and per-locale static search indexes.
import { href } from "#lib/href.js";
import type { Entry } from "#lib/search.js";
import { render } from "#lib/server/content.js";

export function plain(html: string): string {
  return html
    .replace(/<[^>]*>/g, " ")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&amp;/g, "&")
    .replace(/\s+/g, " ")
    .trim();
}

export function entry(path: string, route: string, locale: string | null): Entry {
  const { title, html } = render(path, href);
  return { route, title, locale, text: plain(html) };
}
