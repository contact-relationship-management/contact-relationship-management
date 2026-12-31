// The built site: every page is there, axe finds no WCAG 2.2 A or AA violation under the light and the dark system
// preference, the locale switcher opens the same brief in another locale (slugs differ by script, so by peer id), the
// Arabic pages are right to left and mirror without overflowing, the site's own words follow the page's language,
// and the content security policy blocks nothing the site itself does.
import { test, expect, type Page } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import { readdirSync, readFileSync } from "node:fs";
import { BRIEFS, BRIEF_LOCALES, COMPARE_PAGES, DOC_PAGES, ENDONYMS, LOCALE_HOMES, PRIVACY_LOCALES, PRODUCTION_LOCALES, TRANSLATIONS, langTag, peerIn, routesOf } from "../../src/lib/site.ts";
import { TABLES } from "../../src/lib/i18n.ts";

// The themes the site serves. Lily can ship a theme before its picker bar offers it.
const THEMES = readdirSync("static/assets/themes")
  .filter((f) => f.endsWith(".css"))
  .map((f) => f.replace(/\.css$/, ""));

// The themes the picker offers. The list is in a .svelte module, which Playwright cannot import, so it is read as text.
const OFFERED = [
  .../DEFAULT_THEMES[^=]*= \[([^\]]*)\]/
    .exec(readFileSync("node_modules/@lilydesignsystem/svelte-picker-bar/dist/PickerBar.svelte", "utf8"))![1]!
    .matchAll(/"([^"]+)"/g),
].map((m) => m[1]!);

const docRoutes = ["/", ...DOC_PAGES.map((d) => `/${d.slug}/`), ...COMPARE_PAGES.map((c) => `/compare/${c}/`)];
const indexRoutes = BRIEF_LOCALES.map((l) => `/${l}/for/`);
const briefRoute = (b: { locale: string; slug: string }) => `/${b.locale}/for/${b.slug}/`;
const briefRoutes = BRIEFS.map(briefRoute);
// One brief per locale, a different role each time.
const sampleBriefs = BRIEF_LOCALES.map((l, i) => BRIEFS.filter((b) => b.locale === l)[i % 11]!);
const homeRoutes = LOCALE_HOMES.map((l) => `/${l}/`);
const productionRoutes = PRODUCTION_LOCALES.map((l) => `/${l}/path-to-production/`);
const privacyRoutes = PRIVACY_LOCALES.map((l) => `/${l}/privacy/`);
const audited = [...docRoutes, ...homeRoutes, ...productionRoutes, ...privacyRoutes, "/search/", ...indexRoutes, ...sampleBriefs.map(briefRoute)];

const ceo = (locale: string) => peerIn(locale, BRIEFS.find((b) => b.slug === "chief-executive-officer")!.peer)!;

/** Load a page under a colour scheme and wait until ThemePicker has applied the matching Lily theme. */
async function open(page: Page, route: string, scheme: "light" | "dark") {
  await page.emulateMedia({ colorScheme: scheme });
  await page.goto(route, { waitUntil: "load" });
  await page.waitForFunction(
    (t) =>
      document.documentElement.dataset.theme === t &&
      [...document.styleSheets].some((s) => (s.href ?? "").endsWith(`/assets/themes/${t}.css`)),
    scheme,
  );
}

async function axe(page: Page): Promise<string[]> {
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  return results.violations.map(
    (v) => `${v.id} (${v.impact}): ${v.nodes.slice(0, 3).map((n) => n.target.join(" ")).join("; ")}`,
  );
}

test("every page is built and answers 200", async ({ request }) => {
  // One request after another for every page: more than the usual limit allows on a busy machine.
  test.setTimeout(180_000);
  const all = [...docRoutes, ...indexRoutes, ...briefRoutes, ...productionRoutes, ...privacyRoutes];
  expect(BRIEF_LOCALES.length).toBe(54);
  expect(BRIEFS.length).toBe(54 * 11);
  for (const route of all) {
    const res = await request.get(encodeURI(route));
    expect(res.status(), route).toBe(200);
  }
});

for (const route of audited)
  for (const scheme of ["light", "dark"] as const)
    test(`${route} passes axe (${scheme})`, async ({ page }) => {
      const csp: string[] = [];
      page.on("console", (m) => {
        if (/Content Security Policy/i.test(m.text())) csp.push(m.text());
      });
      await open(page, route, scheme);
      await expect(page.locator("h1").first()).toBeVisible();
      expect(await axe(page)).toEqual([]);
      expect(csp).toEqual([]);
    });

// CRM-R98: the security contact, RFC 9116. It must have a Contact and an Expires, which must be in
// the future and, as the RFC advises, less than a year away; this fails 30 days before it lapses, so
// renew it then (and the date in SECURITY.md's summary is the file's). The policy it names must exist.
test("security.txt names the contact, the policy, and an expiry that has not lapsed", async ({ request }) => {
  const res = await request.get("/.well-known/security.txt");
  expect(res.status()).toBe(200);
  expect(res.headers()["content-type"]).toMatch(/^text\/plain/);
  const fields = new Map<string, string[]>();
  for (const line of (await res.text()).split("\n")) {
    const m = /^([A-Za-z-]+): (.+)$/.exec(line.trim());
    if (m) fields.set(m[1]!.toLowerCase(), [...(fields.get(m[1]!.toLowerCase()) ?? []), m[2]!]);
  }
  expect(fields.get("contact")?.[0]).toMatch(/^(mailto:|https:\/\/)/);
  const expires = fields.get("expires") ?? [];
  expect(expires, "exactly one Expires").toHaveLength(1);
  const days = (Date.parse(expires[0]!) - Date.now()) / 86_400_000;
  expect(days, `Expires ${expires[0]} is ${Math.round(days)} days away: renew it`).toBeGreaterThan(30);
  expect(days, "Expires should be less than a year away").toBeLessThanOrEqual(366);
  expect(fields.get("canonical")?.[0]).toBe("https://contact-relationship-management.github.io/.well-known/security.txt");
  const policy = fields.get("policy")?.[0] ?? "";
  expect(policy).toMatch(/\/blob\/main\/SECURITY\.md$/);
  const text = readFileSync("../SECURITY.md", "utf8");
  for (const heading of ["Scope", "Reporting a vulnerability", "What happens after a report", "Severity", "Coordinated disclosure", "Supported versions", "Safe harbour"])
    expect(text, `SECURITY.md has "## ${heading}"`).toContain(`\n## ${heading}\n`);
  expect(text, "SECURITY.md reports to the same contact").toContain(fields.get("contact")![0]!.replace(/^mailto:/, ""));
});

// The preview server this suite runs against serves build/ whole, but the Pages artifact leaves out every path that
// starts with a dot unless asked: security.txt passed above and answered 404 live (CRM-T267). So a site with a dot
// path in static/ must deploy with include-hidden-files.
test("the deploy keeps the dot paths static/ has, such as .well-known", () => {
  const dotted = readdirSync("static").filter((f) => f.startsWith("."));
  expect(dotted).toContain(".well-known");
  // The upload step's own lines: from its `uses:` to the next step.
  const lines = readFileSync(".github/workflows/deploy.yml", "utf8").split("\n");
  const start = lines.findIndex((l) => l.includes("actions/upload-pages-artifact@"));
  expect(start, "the deploy uploads a Pages artifact").toBeGreaterThan(-1);
  const end = lines.findIndex((l, i) => i > start && /^\s*- /.test(l));
  const step = lines.slice(start, end === -1 ? undefined : end).map((l) => l.trim());
  expect(step, "the upload step sets include-hidden-files: true").toContain("include-hidden-files: true");
});

test("a brief's html carries its locale; a document is English", async ({ page }) => {
  await page.goto(briefRoute(ceo("cy-gb")));
  await expect(page.locator("html")).toHaveAttribute("lang", "cy-GB");
  await expect(page.locator("html")).toHaveAttribute("dir", "ltr");
  await page.goto("/install/");
  await expect(page.locator("html")).toHaveAttribute("lang", "en");
  await expect(page.locator("html")).toHaveAttribute("dir", "ltr");
});

// One test per page and scheme, each in its own browser context.
for (const route of ["/ar-001/", "/ar-001/for/", briefRoute(ceo("ar-001"))])
  for (const scheme of ["light", "dark"] as const)
    test(`${route} is right to left, mirrored, its own words Arabic, and passes axe (${scheme})`, async ({ page }) => {
      await open(page, route, scheme);
      await expect(page.locator("html")).toHaveAttribute("dir", "rtl");
      await expect(page.locator("html")).toHaveAttribute("lang", "ar-001");
      await expect(page.locator("header")).toHaveAttribute("dir", "rtl");
      await expect(page.getByRole("navigation")).toContainText(TABLES.ar!["nav.briefs"]);
      // The brand sits at the inline start: on the right.
      const brand = await page.locator(".brand").boundingBox();
      const width = page.viewportSize()?.width ?? 0;
      expect(brand && brand.x + brand.width, route).toBeGreaterThan(width / 2);
      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      );
      expect(overflow, route).toBeLessThanOrEqual(0);
      expect(await axe(page), `${route} ${scheme}`).toEqual([]);
    });

test("the site's own words follow the brief's language, by language", async ({ page }) => {
  for (const [locale, lang] of [
    ["cy-gb", "cy"],
    ["cy-001", "cy"],
    ["hi-in", "hi"],
    ["zh-001", "zh"],
    ["en-us", "en"],
  ] as const) {
    await page.goto(`/${locale}/for/`);
    await expect(page.locator("h1")).toHaveText(TABLES[lang]!["nav.briefs"]);
    await expect(page.locator(".skip")).toHaveText(TABLES[lang]!.skip);
  }
  await page.goto("/spec/");
  await expect(page.getByRole("navigation", { name: "Site" })).toContainText("Tutorial");
});

test("the locale switcher opens the same brief in the chosen locale, across scripts", async ({ page }) => {
  await open(page, briefRoute(ceo("en-gb")), "light");
  await page.getByRole("button", { name: TABLES.en!.briefLanguage }).click();
  await page.locator(".locale-picker-option").filter({ hasText: /العربية|Arabic/ }).first().click();
  await expect(page).toHaveURL(new RegExp(`/ar-001/for/${encodeURI(ceo("ar-001").slug)}/$`));
  await expect(page.locator("html")).toHaveAttribute("dir", "rtl");
  await page.getByRole("button", { name: TABLES.ar!.briefLanguage }).click();
  await page.locator(".locale-picker-option").filter({ hasText: /Cymraeg|Welsh/ }).first().click();
  await expect(page).toHaveURL(/\/cy-(gb|001)\/for\/[^/]+\/$/);
  await expect(page.locator("html")).toHaveAttribute("dir", "ltr");
  await expect(page.locator("h1").first()).toContainText(/Prif Weithredwr|Prif Swyddog Gweithredol/);
});

test("a document keeps its address until the reader picks a locale, which opens that locale's briefs", async ({ page }) => {
  await open(page, "/install/", "light");
  await expect(page).toHaveURL(/\/install\/$/);
  await expect(page.locator("html")).toHaveAttribute("lang", "en");
  await page.getByRole("button", { name: TABLES.en!.language }).click();
  await page.locator(".locale-picker-option").filter({ hasText: /Cymraeg|Welsh/ }).first().click();
  await expect(page).toHaveURL(/\/cy-[^/]+\/$/);
  await expect(page.locator("h1")).toHaveText(TABLES.cy!.brand);
});

test("the home page in every language has its hero, its wordmark and the translations", async ({ page }) => {
  // Every `-001` home page, in the order the locale list gives: the sentence names each by its own name.
  const translations = [...TRANSLATIONS];
  expect(translations.length).toBe(21);
  for (const [route, lang] of [
    ["/", "en"],
    ["/en-us/", "en"],
    ["/cy-gb/", "cy"],
    ["/cy-001/", "cy"],
    ["/zh-cn/", "zh"],
    ["/zh-001/", "zh"],
    ["/ar-001/", "ar"],
    ["/hi-in/", "hi"],
    ["/hi-001/", "hi"],
  ] as const) {
    const words = TABLES[lang]!;
    await page.goto(route);
    await expect(page.locator(".landing-hero h1"), route).toHaveText(words.brand);
    await expect(page.locator(".landing-hero .doc p"), route).toHaveCount(2);
    await expect(page.locator(".brand"), route).toHaveText(words.brand);
    await expect(page.getByRole("link", { name: words["cta.tutorial"] }), route).toHaveAttribute("href", /\/tutorial\/$/);
    await expect(page.locator(".landing h2"), route).toHaveCount(6);
    await expect(page.locator(".landing ul li"), route).toHaveCount(12);
    await expect(page.locator(".landing ol li"), route).toHaveCount(4);
    await expect(page.locator(".landing table tbody tr"), route).toHaveCount(4);
    // Every link in the page's own language stays where it should: the briefs of this locale.
    await expect(page.locator('.landing a[href$="/for/"]'), route).toHaveCount(1);
    const line = page.locator(".translations");
    await expect(line, route).toContainText(words.translations);
    await expect(line, route).toContainText(translations.map((code) => ENDONYMS[code.split("-")[0]!]!).join(", "));
    for (const code of translations) {
      const link = line.getByRole("link", { name: ENDONYMS[code.split("-")[0]!]!, exact: true });
      await expect(link, `${route} ${code}`).toHaveAttribute("href", new RegExp(`/${code}/$`));
    }
  }
});

test("the locale picker names each locale in its own language", async ({ page }) => {
  await open(page, "/", "light");
  await page.locator(".locale-picker-button").click();
  const options = page.locator(".locale-picker-option");
  await expect(options).toHaveCount(BRIEF_LOCALES.length);
  for (const label of ["English (Great Britain)", "Cymraeg (Prydain Fawr)", "普通话 (中国)"])
    await expect(options.filter({ hasText: label })).toHaveCount(1);
});

/** The route of every page the build wrote, read from the files and not from `routesOf`, which makes the sitemaps. */
function builtRoutes(): string[] {
  return readdirSync("build", { recursive: true, encoding: "utf8" })
    .map((f) => `/${f.replaceAll("\\", "/")}`)
    .filter((f) => f.endsWith("/index.html"))
    .map((f) => f.slice(0, -"index.html".length));
}

test("the sitemaps list every page of the site and of a locale", async ({ request }) => {
  const locs = (xml: string) => [...xml.matchAll(/<loc>(.+?)<\/loc>/g)].map((m) => decodeURI(new URL(m[1]!).pathname));
  const all = await request.get("/sitemap.xml");
  expect(all.status()).toBe(200);
  // Every built page except the search pages, which are a tool and have no text of their own.
  const pages = builtRoutes().filter((r) => !r.endsWith("/search/"));
  expect(locs(await all.text()).sort()).toEqual(pages.sort());
  for (const locale of BRIEF_LOCALES) {
    const one = await request.get(`/${locale}/sitemap.xml`);
    expect(one.status(), locale).toBe(200);
    expect(locs(await one.text()).sort(), locale).toEqual(pages.filter((r) => r.startsWith(`/${locale}/`)));
  }
});

// The rules' checks: hovering a picker button changes its colour, and its dropdown opens under it without moving the
// page. Fresh state for each, so one picker's popup cannot sit over the next.
for (const picker of ["link", "search", "theme", "locale", "time-zone", "text-size", "share"])
  for (const route of ["/", "/ar-001/for/"])
    test(`the ${picker} picker on ${route} answers a hover and opens under its button`, async ({ page }) => {
      await open(page, route, "light");
      const button = page.locator(`.${picker}-picker-button`);
      await page.mouse.move(0, 0);
      const look = () =>
        button.evaluate((e) => {
          const c = getComputedStyle(e);
          return [c.backgroundColor, c.color, c.borderTopColor].join(" ");
        });
      const before = await look();
      await button.hover();
      await expect.poll(look, { timeout: 2000 }).not.toBe(before);

      const main = await page.locator("main").boundingBox();
      const width = await page.evaluate(() => document.documentElement.scrollWidth);
      await button.click();
      const popup = page.locator(`.${picker}-picker-${picker === "search" ? "panel" : "list"}`);
      await expect(popup).toBeVisible();
      const b = (await button.boundingBox())!;
      const p = (await popup.boundingBox())!;
      expect(p.y, "under the button").toBeGreaterThanOrEqual(b.y + b.height - 1);
      expect(p.x, "inside the viewport").toBeGreaterThanOrEqual(0);
      expect(p.x + p.width, "inside the viewport").toBeLessThanOrEqual(page.viewportSize()!.width);
      expect(await page.locator("main").boundingBox(), "the page did not move").toEqual(main);
      expect(await page.evaluate(() => document.documentElement.scrollWidth), "no sideways growth").toBe(width);
    });

test("the path to production shows each readiness estimate as a disabled Lily slider with its percentage", async ({ page }) => {
  expect(PRODUCTION_LOCALES).toContain("en-us");
  await page.goto("/en-us/path-to-production/");
  await expect(page.locator("h1")).toHaveText("Path to production");
  const items = page.locator('[data-testid="readiness"] > li');
  const count = await items.count();
  expect(count).toBeGreaterThan(5);
  for (let i = 0; i < count; i++) {
    const item = items.nth(i);
    const slider = item.getByRole("slider");
    await expect(slider).toBeDisabled();
    const name = (await item.locator("strong").first().textContent())?.trim() ?? "";
    await expect(slider).toHaveAccessibleName(`${name}: estimated readiness`);
    const value = Number(await slider.inputValue());
    expect(value, name).toBeGreaterThanOrEqual(0);
    expect(value, name).toBeLessThanOrEqual(100);
    await expect(slider).toHaveAttribute("aria-valuetext", `${value}%`);
    await expect(item.locator("output")).toHaveText(`${value}%`);
  }
  // Every locale's page has the same estimates, in the same order, labelled in its own language.
  const percents = async () =>
    page.locator('[data-testid="readiness"] input[type="range"]').evaluateAll((els) => els.map((e) => (e as HTMLInputElement).value));
  const english = await percents();
  expect(PRODUCTION_LOCALES.length).toBe(54);
  for (const locale of PRODUCTION_LOCALES) {
    await page.goto(`/${locale}/path-to-production/`);
    expect(await percents(), locale).toEqual(english);
    await expect(page.locator('[data-testid="readiness"] input[type="range"]:disabled'), locale).toHaveCount(english.length);
  }
  for (const locale of LOCALE_HOMES) {
    await page.goto(`/${locale}/`);
    await expect(page.locator('main a[href*="/path-to-production/"]'), `${locale} home links the page`).not.toHaveCount(0);
  }
  // The README's banner links here.
  await page.goto("/overview/");
  await expect(page.locator('main a[href$="/en-us/path-to-production/"]').first()).toBeVisible();
});

test("the comparison index links every product page, and each is fair and sourced", async ({ page }) => {
  await page.goto("/compare/");
  for (const product of COMPARE_PAGES)
    await expect(page.locator(`main a[href$="/compare/${product}/"]`), product).toHaveCount(1);
  for (const product of COMPARE_PAGES) {
    await page.goto(`/compare/${product}/`);
    await expect(page.locator("main h2").filter({ hasText: /is stronger$/ }), product).toHaveCount(1);
    await expect(page.locator("main h2").filter({ hasText: "Sources" }), product).toHaveCount(1);
    await expect(page.locator("main").getByText("not ready for production"), product).toBeVisible();
  }
});

test("the header carries the full picker bar, on a document and on a brief", async ({ page }) => {
  for (const [route, words] of [
    ["/spec/", TABLES.en!],
    [briefRoute(ceo("cy-gb")), TABLES.cy!],
  ] as const) {
    await open(page, encodeURI(route), "light");
    const bar = page.locator(".picker-bar");
    for (const name of [words.pages, words.search, words.theme, words.timeZone, words.textSize, words.share])
      await expect(bar.getByRole("button", { name, exact: true }), `${route} ${name}`).toBeVisible();
    await expect(bar.locator(".locale-picker-button")).toBeVisible();
  }
});

test("the theme picker offers every theme of Lily's picker bar, each with a stylesheet, and applies one", async ({ page }) => {
  expect(OFFERED.filter((t) => !THEMES.includes(t))).toEqual([]);
  await open(page, "/", "light");
  await page.getByRole("button", { name: "Theme", exact: true }).click();
  await expect(page.locator(".theme-picker-option")).toHaveCount(OFFERED.length + 1);
  const first = page.locator(".theme-picker-option").first();
  await expect(first).toHaveText(/Follow this device/);
  await expect(first).toHaveAttribute("aria-selected", "true");
  await page.locator(".theme-picker-option").filter({ hasText: /^Nord$/ }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "nord");
});

for (const [name, slug] of [
  ["NHS Wales DHCW Light", "united-kingdom-national-health-service-wales-dhcw-design-system"],
  ["NHS Wales DHCW Dark", "united-kingdom-national-health-service-wales-dhcw-design-system-dark"],
] as const)
  test(`the home page's theme picker offers ${name} and applies it`, async ({ page }) => {
    await open(page, "/", "light");
    await page.getByRole("button", { name: "Theme", exact: true }).click();
    await page.getByRole("option", { name, exact: true }).click();
    await page.waitForFunction(
      (t) =>
        document.documentElement.dataset.theme === t &&
        [...document.styleSheets].some((s) => (s.href ?? "").endsWith(`/assets/themes/${t}.css`)),
      slug,
    );
  });

// docs/privacy-notice.md: nothing is kept until the reader makes a choice, and a choice keeps only what the notice
// names for it.
async function kept(page: Page) {
  await page.waitForLoadState("networkidle");
  const storage = await page.evaluate(() => Object.fromEntries(Object.entries(localStorage)));
  const cookies = Object.fromEntries((await page.context().cookies()).map((c) => [c.name, c.value]));
  return { storage, cookies };
}

async function pick(page: Page, picker: string, option: RegExp) {
  await page.locator(`.picker-bar .${picker}-picker-button`).click();
  await page.locator(`.${picker}-picker-option`).filter({ hasText: option }).first().click();
}

test("a first visit keeps nothing in the browser", async ({ page }) => {
  await open(page, "/", "dark");
  await page.goto("/install/", { waitUntil: "networkidle" });
  expect(await kept(page)).toEqual({ storage: {}, cookies: {} });
});

test("a picked theme is kept in a cookie and in localStorage, and comes back", async ({ page }) => {
  await open(page, "/", "light");
  await pick(page, "theme", /^Nord$/);
  expect(await kept(page)).toEqual({ storage: { "lily-theme": "nord" }, cookies: { "lily-theme": "nord" } });
  const cookie = (await page.context().cookies()).find((c) => c.name === "lily-theme")!;
  expect(cookie.sameSite).toBe("Lax");
  expect(cookie.path).toBe("/");
  await page.reload({ waitUntil: "networkidle" });
  await expect(page.locator("html")).toHaveAttribute("data-theme", "nord");
  // Either one alone brings it back.
  await page.evaluate(() => localStorage.clear());
  await page.reload({ waitUntil: "networkidle" });
  await expect(page.locator("html")).toHaveAttribute("data-theme", "nord");
  await page.context().clearCookies();
  await page.evaluate(() => localStorage.setItem("lily-theme", "nord"));
  await page.reload({ waitUntil: "networkidle" });
  await expect(page.locator("html")).toHaveAttribute("data-theme", "nord");
});

test("choosing 'Follow this device' again keeps it, and the device's setting is followed", async ({ page }) => {
  await open(page, "/", "light");
  await pick(page, "theme", /^Nord$/);
  await pick(page, "theme", /Follow this device/);
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  expect(await kept(page)).toEqual({ storage: { "lily-theme": "system" }, cookies: { "lily-theme": "system" } });
  await page.emulateMedia({ colorScheme: "dark" });
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
});

test("a picked text size and time zone are kept, and nothing else", async ({ page }) => {
  await open(page, "/", "light");
  // Wait for the picker to apply its starting size, then for the pick: no one-shot read.
  await expect(page.locator("html")).toHaveAttribute("data-text-size", /.+/);
  const before = await page.locator("html").getAttribute("data-text-size");
  await pick(page, "text-size", /large/i);
  await expect(page.locator("html")).not.toHaveAttribute("data-text-size", before!);
  const size = await page.locator("html").getAttribute("data-text-size");
  // Any zone but the one the picker started on.
  await expect(page.locator("html")).toHaveAttribute("data-time-zone", /.+/);
  const startZone = await page.locator("html").getAttribute("data-time-zone");
  await page.locator(".picker-bar .time-zone-picker-button").click();
  await page.locator('.time-zone-picker-option[aria-selected="false"]').nth(3).click();
  await expect(page.locator("html")).not.toHaveAttribute("data-time-zone", startZone!);
  const zone = await page.locator("html").getAttribute("data-time-zone");
  expect(await kept(page)).toEqual({ storage: { "lily-text-size": size, "lily-time-zone": zone }, cookies: {} });
  await page.reload({ waitUntil: "networkidle" });
  await expect(page.locator("html")).toHaveAttribute("data-text-size", size!);
  await expect(page.locator("html")).toHaveAttribute("data-time-zone", zone!);
});

test("the footer links to the privacy notice, which names every item the site keeps", async ({ page }) => {
  await page.goto("/install/");
  await page.locator(".site-footer").getByRole("link", { name: "Privacy notice" }).click();
  await expect(page).toHaveURL(/\/privacy\/$/);
  await expect(page.locator("h1")).toHaveText(/Privacy notice/);
  for (const name of ["lily-theme", "lily-text-size", "lily-time-zone", "crm-theme", "mxi.crm.locale"])
    await expect(page.locator("main"), name).toContainText(name);
});

test("the link picker opens the site's pages and the repository in a new tab", async ({ page }) => {
  await open(page, "/", "light");
  await page.getByRole("button", { name: "Pages", exact: true }).click();
  await expect(page.locator(".link-picker-link").filter({ hasText: "Source repository" })).toHaveAttribute(
    "target",
    "_blank",
  );
  await page.locator(".link-picker-link").filter({ hasText: "Install" }).click();
  await expect(page).toHaveURL(/\/install\/$/);
});

test("the search button finds pages in the browser, in any script", async ({ page }) => {
  const csp: string[] = [];
  page.on("console", (m) => {
    if (/Content Security Policy/i.test(m.text())) csp.push(m.text());
  });
  await open(page, "/", "light");
  const find = async (words: string) => {
    await page.getByRole("button", { name: "Search", exact: true }).first().click();
    await page.getByRole("searchbox", { name: "Search terms" }).fill(words);
    await page.keyboard.press("Enter");
  };
  await find("family bridges");
  await expect(page).toHaveURL(/\/search\/\?family%20bridges$/);
  await expect(page.locator("h1")).toContainText("family bridges");
  await expect(page.locator(".results a").first()).toHaveAttribute("href", /family-bridges/);

  await find("zzzz-no-such-word");
  await expect(page.getByRole("status")).toHaveText(TABLES.en!["search.none"]);

  // A native-script word, and the same page reached by its address.
  const title = "الرئيس التنفيذي";
  await page.goto(`/search/?${encodeURIComponent(title)}`);
  const first = page.locator(".results li").first();
  await expect(first).toHaveAttribute("dir", "rtl");
  await expect(first.locator("a")).toHaveAttribute("href", /ar-001/);
  expect(csp).toEqual([]);
});

test("the share picker offers its destinations and copies the link", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await open(page, "/install/", "light");
  await page.getByRole("button", { name: "Share", exact: true }).click();
  await expect(page.locator(".share-picker-target")).toHaveCount(5);
  await page.locator(".share-picker-copy").click();
  await expect(page.locator(".share-picker-status")).toHaveText(TABLES.en!["share.copied"]);
  expect(await page.evaluate(() => navigator.clipboard.readText())).toMatch(/\/install\/$/);
});

test("the time-zone picker lists zones and records the choice on <html>", async ({ page }) => {
  await open(page, "/", "light");
  await page.getByRole("button", { name: "Time zone", exact: true }).click();
  await page.locator(".time-zone-picker-option").filter({ hasText: /Japan/ }).first().click();
  await expect(page.locator("html")).toHaveAttribute("data-time-zone", "Asia/Tokyo");
});

// Every theme the picker offers, over the header and the running text of one document.
for (const theme of OFFERED)
  test(`the ${theme} theme passes axe`, async ({ page }) => {
    await page.addInitScript((t) => localStorage.setItem("lily-theme", t), theme);
    await page.goto("/install/", { waitUntil: "load" });
    await page.waitForFunction(
      (t) =>
        document.documentElement.dataset.theme === t &&
        [...document.styleSheets].some((s) => (s.href ?? "").endsWith(`/assets/themes/${t}.css`)),
      theme,
    );
    expect(await axe(page), theme).toEqual([]);
  });

test("links between the site's own documents stay on the site; others go to the repository", async ({ page }) => {
  await page.goto("/overview/");
  const install = page.locator("main a[href$='install/']").first();
  await expect(install).toHaveCount(1);
  const regulatory = page.locator("main a", { hasText: "spec/regulatory.md" }).first();
  await expect(regulatory).toHaveAttribute(
    "href",
    "https://github.com/contact-relationship-management/contact-relationship-management/blob/main/spec/regulatory.md",
  );
});

test("at phone width no page scrolls sideways", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  for (const route of [...docRoutes, "/en-gb/for/", "/ar-001/", "/hi-in/", briefRoute(ceo("hi-in")), briefRoute(ceo("ar-001"))]) {
    await page.goto(encodeURI(route));
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(overflow, route).toBeLessThanOrEqual(0);
  }
});

test("no element carries a style attribute (the CSP allows only SvelteKit's announcer)", async ({ page }) => {
  for (const route of ["/", "/spec/", briefRoute(ceo("cy-001")), briefRoute(ceo("ar-001"))]) {
    await open(page, encodeURI(route), "dark");
    const styled = await page.evaluate(() =>
      [...document.querySelectorAll("[style]")]
        .filter((e) => e.id !== "svelte-announcer")
        .map((e) => e.outerHTML.slice(0, 120)),
    );
    expect(styled, route).toEqual([]);
  }
});

// The privacy notice in every locale names the same items, with the same identifiers, as the English source. A page
// address (`/cy-gb/`) and a locale code (`cy-001`) are each page's own example, so they are left out.
const isExample = (c: string) => c.startsWith("/") || /^[a-z]{2}(-[0-9a-z]+)+$/.test(c);
const codeIn = (text: string) =>
  [...new Set([...text.matchAll(/`([^`]+)`/g)].map((m) => m[1]!))].filter((c) => !isExample(c)).sort();

test("the privacy notice is in every locale, naming what the English one names", async ({ page }) => {
  expect([...PRIVACY_LOCALES]).toEqual([...BRIEF_LOCALES]);
  const english = codeIn(readFileSync("../docs/privacy-notice.md", "utf8"));
  expect(english).toContain("lily-theme");
  // A locale may name its `privacy` directory in its own language (`bn-001/গোপনীয়তা`), so read each notice from the
  // generated content, which the sync keys by the English name.
  const content = JSON.parse(readFileSync("src/content/docs.json", "utf8")).files as Record<string, string>;
  for (const locale of PRIVACY_LOCALES) {
    expect(codeIn(content[`locales/${locale}/privacy/index.md`] ?? ""), locale).toEqual(english);
    await page.goto(`/${locale}/privacy/`);
    await expect(page.locator("html"), locale).toHaveAttribute("lang", langTag(locale));
    await expect(page.locator("html"), locale).toHaveAttribute("dir", /^(ar|ur)\b/.test(locale) ? "rtl" : "ltr");
    await expect(page.locator("h1"), locale).toBeVisible();
  }
});

test("a locale's footer links to the notice in that locale, and the language button keeps to the notice", async ({ page }) => {
  await page.goto("/cy-gb/");
  await page.locator(".site-footer").getByRole("link", { name: TABLES.cy!["nav.privacy"] }).click();
  await expect(page).toHaveURL(/\/cy-gb\/privacy\/$/);
  await expect(page.locator("h1")).toHaveText(/Hysbysiad preifatrwydd/);
  await page.locator(".picker-bar .locale-picker-button").click();
  await page.locator(".locale-picker-option").filter({ hasText: ENDONYMS["ar"] ?? "العربية" }).first().click();
  await expect(page).toHaveURL(/\/ar-001\/privacy\/$/);
  await expect(page.locator("html")).toHaveAttribute("dir", "rtl");
});

test("home pages and /faq/ emit valid Schema.org JSON-LD with zero CSP violations", async ({ page }) => {
  const csp: string[] = [];
  page.on("console", (m) => {
    if (/Content Security Policy/i.test(m.text())) csp.push(m.text());
  });

  for (const route of ["/", "/ar-001/"]) {
    await open(page, route, "light");
    const raw = await page.locator('head script[type="application/ld+json"]').textContent();
    expect(raw, route).toBeTruthy();
    const ld = JSON.parse(raw!) as { "@context": string; "@graph": Array<Record<string, unknown>> };
    expect(ld["@context"]).toBe("https://schema.org");
    const types = ld["@graph"].flatMap((node) =>
      Array.isArray(node["@type"]) ? node["@type"] : [node["@type"]],
    );
    expect(types).toContain("SoftwareApplication");
    expect(types).toContain("WebSite");
  }

  await open(page, "/faq/", "light");
  const faqRaw = await page.locator('head script[type="application/ld+json"]').textContent();
  expect(faqRaw).toBeTruthy();
  const faq = JSON.parse(faqRaw!) as {
    "@context": string;
    "@type": string;
    mainEntity: Array<{ "@type": string; name: string; acceptedAnswer: { "@type": string; text: string } }>;
  };
  expect(faq["@context"]).toBe("https://schema.org");
  expect(faq["@type"]).toBe("FAQPage");
  const headings = (await page.locator("article h3").allTextContents()).map((s) => s.trim());
  expect(faq.mainEntity.length).toBeGreaterThan(5);
  expect(faq.mainEntity.map((q) => q.name)).toEqual(headings);
  for (const q of faq.mainEntity) {
    expect(q["@type"]).toBe("Question");
    expect(q.acceptedAnswer["@type"]).toBe("Answer");
    expect(q.acceptedAnswer.text.length).toBeGreaterThan(10);
  }
  expect(csp).toEqual([]);
});

test("search indexes are split per locale and locale search uses the locale's own UI chrome", async ({
  request,
  page,
}) => {
  const rootRes = await request.get("/search-index.json");
  expect(rootRes.status()).toBe(200);
  const rootBuf = await rootRes.body();
  expect(rootBuf.byteLength, "root search index stays small").toBeLessThan(400 * 1024);
  const rootEntries = JSON.parse(rootBuf.toString("utf8")) as Array<{ locale: string | null; route: string }>;
  expect(rootEntries.length).toBeGreaterThan(5);
  expect(rootEntries.every((e) => e.locale === null)).toBe(true);
  expect(rootEntries.some((e) => e.route === "/faq/")).toBe(true);

  for (const locale of ["ar-001", "cy-gb"]) {
    const res = await request.get(`/${locale}/search-index.json`);
    expect(res.status(), locale).toBe(200);
    const buf = await res.body();
    expect(buf.byteLength, `${locale} search index stays small`).toBeLessThan(150 * 1024);
    const entries = JSON.parse(buf.toString("utf8")) as Array<{ locale: string | null }>;
    expect(entries.length).toBeGreaterThan(10);
    expect(entries.every((e) => e.locale === locale)).toBe(true);
  }

  await open(page, "/cy-gb/for/", "light");
  await page.getByRole("button", { name: TABLES.cy!.search, exact: true }).first().click();
  await page.getByRole("searchbox", { name: TABLES.cy!["search.input"] }).fill("risg");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/cy-gb\/search\/\?risg$/);
  await expect(page.locator("h1")).toContainText(TABLES.cy!.search);
  await expect(page.locator(".results a").first()).toHaveAttribute("href", /\/cy-gb\/for\//);
});
