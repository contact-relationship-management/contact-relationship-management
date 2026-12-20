import { json } from "@sveltejs/kit";
import {
  BRIEF_LOCALES,
  EVALUATE_LOCALES,
  briefsOf,
  hasHome,
  hasPrivacyPage,
  hasProductionPage,
} from "#lib/site.js";
import { entry } from "#lib/server/search-index.js";
import type { EntryGenerator, RequestHandler } from "./$types";

// Per-locale search index, written at build time: only this locale's pages.
export const prerender = true;

export const entries: EntryGenerator = () => BRIEF_LOCALES.map((locale) => ({ locale }));

export const GET: RequestHandler = ({ params }) => {
  const locale = params.locale;
  return json([
    ...(hasHome(locale) ? [entry(`locales/${locale}/index.md`, `/${locale}/`, locale)] : []),
    ...(hasProductionPage(locale)
      ? [entry(`locales/${locale}/path-to-production/index.md`, `/${locale}/path-to-production/`, locale)]
      : []),
    ...(hasPrivacyPage(locale) ? [entry(`locales/${locale}/privacy/index.md`, `/${locale}/privacy/`, locale)] : []),
    ...(EVALUATE_LOCALES.includes(locale)
      ? [entry(`locales/${locale}/evaluate/index.md`, `/${locale}/evaluate/`, locale)]
      : []),
    ...briefsOf(locale).map((b) =>
      entry(`locales/${locale}/for/${b.slug}/index.md`, `/${locale}/for/${b.slug}/`, locale),
    ),
  ]);
};
