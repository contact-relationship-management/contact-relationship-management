// The site's pages and how a repository path maps to one. Safe for the browser: the brief index is small
// (`src/content/briefs.json`: locale, slug and peer id); the document text itself is read only on the server side,
// during prerendering (`$lib/server/content.ts`).
import index from "../content/briefs.json" with { type: "json" };

export const REPO_URL = "https://github.com/contact-relationship-management/contact-relationship-management";

/** The published address, for the sitemaps: they need absolute URLs. No trailing slash. */
export const SITE_URL = "https://contact-relationship-management.github.io";

/** A page made from one repository document. `slug` is its route; `header` puts it in the header's navigation. */
export type DocPage = { slug: string; path: string; nav: NavKey; header?: boolean };

/** The navigation labels, translated in `$lib/i18n.ts`. */
export type NavKey = "overview" | "tutorial" | "comparisons" | "install" | "apiTutorial" | "bridges" | "faq" | "spec" | "locales" | "privacy";

// `/` is not one of these: it is the landing page, from `locales/en-001/index.md`.
export const DOC_PAGES: readonly DocPage[] = [
  { slug: "tutorial", path: "docs/tutorial-first-tour.md", nav: "tutorial", header: true },
  { slug: "compare", path: "COMPARISONS.md", nav: "comparisons", header: true },
  { slug: "install", path: "INSTALL.md", nav: "install", header: true },
  { slug: "overview", path: "README.md", nav: "overview" },
  { slug: "api-tutorial", path: "docs/tutorial-first-api-calls.md", nav: "apiTutorial" },
  { slug: "family-bridges", path: "docs/tutorial-family-bridges.md", nav: "bridges" },
  { slug: "faq", path: "docs/faq/index.md", nav: "faq" },
  { slug: "spec", path: "spec/index.md", nav: "spec" },
  { slug: "locales", path: "spec/locale/index.md", nav: "locales" },
  { slug: "privacy", path: "docs/privacy-notice.md", nav: "privacy" },
];

/** The products with a page at `/compare/<product>/` (`docs/compare/<product>.md`). */
export const COMPARE_PAGES: readonly string[] = index.compare;

/** One role brief: `locales/<locale>/for/<slug>/index.md`; `peer` is the same for one role in every locale. */
export type Brief = { locale: string; slug: string; peer: string };

export const BRIEFS: readonly Brief[] = index.briefs;

/** The locales that have role briefs (`locales/<locale>/for/`), in the repository's spelling, sorted. */
export const BRIEF_LOCALES: readonly string[] = [...new Set(BRIEFS.map((b) => b.locale))].sort();

/** The locale the navigation's "Role briefs" link opens on a page that has none (spec/locale/index.md's source). */
export const DEFAULT_BRIEF_LOCALE = "en-gb-oxendict";

/** The locales with a home page at `/<locale>/` (`locales/<locale>/index.md`). */
export const LOCALE_HOMES: readonly string[] = index.homes;

export function hasHome(locale: string): boolean {
  return LOCALE_HOMES.includes(locale);
}

/** The locales with a path-to-production page at `/<locale>/path-to-production/`. */
export const PRODUCTION_LOCALES: readonly string[] = index.production;

export function hasProductionPage(locale: string): boolean {
  return PRODUCTION_LOCALES.includes(locale);
}

/** The locales with the privacy notice at `/<locale>/privacy/` (`locales/<locale>/privacy/index.md`). */
export const PRIVACY_LOCALES: readonly string[] = index.privacy;

export function hasPrivacyPage(locale: string): boolean {
  return PRIVACY_LOCALES.includes(locale);
}

/** The privacy notice in the page's locale, or the English one. */
export function privacyRoute(locale: string | null): string {
  return locale && hasPrivacyPage(locale) ? `/${locale}/privacy/` : "/privacy/";
}

/** The locales with the evaluation checklist at `/<locale>/evaluate/` (`locales/<locale>/evaluate/index.md`). */
export const EVALUATE_LOCALES: readonly string[] = index.evaluate;

export function hasEvaluatePage(locale: string): boolean {
  return EVALUATE_LOCALES.includes(locale);
}

/** The `*-001` home pages, for the "Translations:" sentence on a hero. */
export const TRANSLATIONS: readonly string[] = LOCALE_HOMES.filter((l) => l.endsWith("-001"));

/** A language's own name, from spec/locales-for-global-sharing-with-svelte/locales.tsv. */
export const ENDONYMS: Readonly<Record<string, string>> = {
  ar: "العربية",
  bn: "বাংলা",
  id: "Bahasa Indonesia",
  it: "italiano",
  ja: "日本語",
  ko: "한국어",
  pt: "Português",
  ur: "اردو",
  da: "dansk",
  de: "Deutsch",
  vi: "Tiếng Việt",
  nl: "Nederlands",
  sv: "Svenska",
  sw: "Kiswahili",
  cy: "Cymraeg",
  en: "English",
  es: "Español",
  fr: "Français",
  hi: "हिन्दी",
  ru: "Русский",
  zh: "普通话",
};

/** The locale picker's labels: each in its own language, so the variants of one language can be told apart. */
export const LOCALE_LABELS: Readonly<Record<string, string>> = {
  "ar-001": "العربية (العالم)",
  "cy-001": "Cymraeg (Byd)",
  "cy-gb": "Cymraeg (Prydain Fawr)",
  "en-001": "English (World)",
  "en-gb": "English (Great Britain)",
  "en-gb-oxendict": "English (Oxford)",
  "en-us": "English (United States)",
  "es-001": "Español (Mundo)",
  "es-es": "Español (España)",
  "es-mx": "Español (México)",
  "fr-001": "Français (Monde)",
  "fr-ca": "Français (Canada)",
  "fr-fr": "Français (France)",
  "hi-001": "हिन्दी (विश्व)",
  "hi-in": "हिन्दी (भारत)",
  "bn-001": "বাংলা (বিশ্ব)",
  "bn-bd": "বাংলা (বাংলাদেশ)",
  "bn-in": "বাংলা (ভারত)",
  "id-001": "Bahasa Indonesia (Dunia)",
  "id-id": "Bahasa Indonesia (Indonesia)",
  "id-my": "Bahasa Indonesia (Malaysia)",
  "it-001": "italiano (mondo)",
  "it-it": "italiano (Italia)",
  "ja-001": "日本語 (世界)",
  "ja-jp": "日本語 (日本)",
  "ko-001": "한국어 (세계)",
  "ko-kr": "한국어 (대한민국)",
  "sw-001": "Kiswahili (Dunia)",
  "sw-tz": "Kiswahili (Tanzania)",
  "sv-001": "Svenska (Världen)",
  "sv-se": "Svenska (Sverige)",
  "nl-001": "Nederlands (Wereld)",
  "nl-nl": "Nederlands (Nederland)",
  "vi-001": "Tiếng Việt (Thế giới)",
  "vi-vn": "Tiếng Việt (Việt Nam)",
  "da-001": "dansk (verden)",
  "de-001": "Deutsch (Welt)",
  "de-at": "Deutsch (Österreich)",
  "de-de": "Deutsch (Deutschland)",
  "ur-001": "اردو (دنیا)",
  "pt-001": "Português (Mundo)",
  "pt-br": "Português (Brasil)",
  "pt-pt": "Português (Portugal)",
  "ru-001": "Русский (Мир)",
  "ru-by": "Русский (Беларусь)",
  "ru-ru": "Русский (Россия)",
  "zh-001": "普通话 (世界)",
  "zh-cn": "普通话 (中国)",
  "zh-th": "普通话 (泰国)",
  "zh-tw": "國語 (臺灣)",
  "hi-np": "हिन्दी (नेपाल)",
  "cy-ar": "Cymraeg (Ariannin)",
  "ar-eg": "العربية (مصر)",
  "ar-dz": "العربية (الجزائر)",
};

export function isBriefLocale(s: string): boolean {
  return BRIEF_LOCALES.includes(s);
}

/** Whether `s` is a brief's slug in any locale (a route matcher sees one parameter at a time). */
export function isRole(s: string): boolean {
  return BRIEFS.some((b) => b.slug === s);
}

/** The brief at `locale` and `slug`, if there is one. */
export function briefAt(locale: string, slug: string): Brief | undefined {
  return BRIEFS.find((b) => b.locale === locale && b.slug === slug);
}

/** The briefs of one locale, in the repository's order. */
export function briefsOf(locale: string): Brief[] {
  return BRIEFS.filter((b) => b.locale === locale);
}

/** The same role's brief in another locale (matched by peer id, since slugs are in each locale's own script). */
export function peerIn(locale: string, peer: string): Brief | undefined {
  return BRIEFS.find((b) => b.locale === locale && b.peer === peer);
}

/** BCP 47 form for `lang` ("en-gb-oxendict" → "en-GB-oxendict", "zh-001" → "zh-001"). */
export function langTag(locale: string): string {
  const [lang, region, ...rest] = locale.split("-");
  if (!region) return lang ?? locale;
  const r = /^[a-z]{2}$/.test(region) ? region.toUpperCase() : region;
  return [lang, r, ...rest].join("-");
}

// Right-to-left base languages (the same list Lily's LocalePicker uses). `ar-001` has briefs, so its pages are
// right-to-left.
const RTL = new Set(["ar", "arc", "ckb", "dv", "fa", "he", "iw", "ji", "ks", "ku", "mzn", "ps", "sd", "ug", "ur", "yi"]);
export function isRtl(locale: string): boolean {
  return RTL.has(locale.split("-")[0] ?? "");
}

/** The locale named by a site pathname's first segment, if it is one. */
export function localeOfPath(pathname: string, base = ""): string | null {
  const rest = pathname.startsWith(base) ? pathname.slice(base.length) : pathname;
  const first = rest.split("/").filter(Boolean)[0] ?? "";
  return isBriefLocale(first) ? first : null;
}

/** A path with a locale's own section name (`locales/bn-001/উৎপাদনের-পথ/…`) put back to the English one. */
function canonicalSections(path: string): string {
  const m = /^locales\/([^/]+)\/([^/]+)(\/.*)?$/.exec(path);
  const own = m?.[1] ? (index.sections as Record<string, Record<string, string>>)[m[1]]?.[m[2] ?? ""] : undefined;
  return m && own ? `locales/${m[1]}/${own}${m[3] ?? ""}` : path;
}

/** The site route ("/install/", "/cy-gb/for/prif-swyddog-risg/") of a repository path, or null if it has none. */
export function routeOfRepoPath(path: string): string | null {
  const clean = canonicalSections(path.replace(/\/+$/, ""));
  for (const d of DOC_PAGES) {
    const dir = d.path.replace(/\/?[^/]+$/, "");
    if (clean === d.path || (dir && clean === dir && /\/(index|README)\.md$/.test("/" + d.path)))
      return `/${d.slug}/`;
  }
  const compared = /^docs\/compare\/([^/]+)\.md$/.exec(clean);
  if (compared?.[1] && COMPARE_PAGES.includes(compared[1])) return `/compare/${compared[1]}/`;
  const home = /^locales\/([^/]+)(?:\/(?:index|README)\.md)?$/.exec(clean);
  if (home?.[1] && hasHome(home[1])) return `/${home[1]}/`;
  const prod = /^locales\/([^/]+)\/path-to-production(?:\/(?:index|README)\.md)?$/.exec(clean);
  if (prod?.[1] && hasProductionPage(prod[1])) return `/${prod[1]}/path-to-production/`;
  const privacy = /^locales\/([^/]+)\/privacy(?:\/(?:index|README)\.md)?$/.exec(clean);
  if (privacy?.[1] && hasPrivacyPage(privacy[1])) return `/${privacy[1]}/privacy/`;
  const m = /^locales\/([^/]+)\/for(?:\/([^/]+))?(?:\/(?:index|README)\.md)?$/.exec(clean);
  if (m && m[1] && isBriefLocale(m[1])) {
    if (!m[2]) return `/${m[1]}/for/`;
    if (briefAt(m[1], m[2])) return `/${m[1]}/for/${m[2]}/`;
  }
  return null;
}

/** Every route of one locale: its home, path-to-production, privacy and evaluation pages if it has them, its list of briefs, and its briefs. */
export function routesOf(locale: string): string[] {
  return [
    ...(hasHome(locale) ? [`/${locale}/`] : []),
    ...(hasProductionPage(locale) ? [`/${locale}/path-to-production/`] : []),
    ...(hasPrivacyPage(locale) ? [`/${locale}/privacy/`] : []),
    ...(hasEvaluatePage(locale) ? [`/${locale}/evaluate/`] : []),
    `/${locale}/for/`,
    ...briefsOf(locale).map((b) => `/${locale}/for/${b.slug}/`),
  ];
}
