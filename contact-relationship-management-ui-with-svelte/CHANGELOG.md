# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.8.2] — 2027-01-02

### Changed

- Updated the Lily Design System: calendar 0.9.3, data grid 0.13.2, gantt chart 0.11.2, headless 0.27.2, kanban board
  0.10.3, locale translations 0.13.1, picker bar 0.13.2 and themes 0.18.1.

## [0.8.1] — 2027-01-01

### Fixed

- The release's start-up check of the web UI image asks over IPv4, so it passes on Ubuntu 26.04 runners (CRM-T575).
  0.8.0 reached crates.io, but its container images and GitHub release were not published; 0.8.1 is the first release
  of both with the changes listed under 0.8.0.

## [0.8.0] — 2027-01-01

### Added

- Consent profiles and purposes for the data protection officer, consent jurisdictions, and sender details on Reports
  (CRM-T166).
- Ticket themes and recurrence, ticket team handover, account teams, working groups with member roles and dates, contact
  load, engagement exercises, leadership pack outcomes and duplicate deferral (CRM-T319, CRM-T320, CRM-T324, CRM-T326,
  CRM-T328).
- Review controls for supplier support grants (CRM-T280).
- A setting that hides magic links when sign-in is federated only (CRM-T277).

New strings in other languages are machine-written and not reviewed.

### Changed

- The server routes use `axa-sveltekit-bff`; TypeScript is 7.1.2 (CRM-T458).
- The sign-in switches accept true/1/yes/on and false/0/no/off; any other value stops the server from starting
  (CRM-T543). Federation-only deployments must also set `AUTH_MAGIC_LINK_ENABLED=false` on the authentication service.
- ESLint and the API type generator run on TypeScript 6, beside TypeScript 7 (CRM-T541).
- The tickets page shows no recurrence total while a theme group is left out.
- A consent jurisdiction conflict refuses a merge; the page shows its general conflict message.

### Fixed

- Older pages are followed where lists are paged, and editing and retry problems from the December audit are fixed
  (CRM-T457).
- The tour command in the Makefile turns the tour on (CRM-T579).
- Signing in now gives access to data, and signing out ends the session at the authentication service (CRM-T540).
  Anyone already signed in needs to sign in again.
- Single sign-on works in federation-only mode (CRM-T542).
- The public help centre lists, searches and shows articles (CRM-T544).
- The ticket theme form shows the stored theme and action, so saving no longer erases them (CRM-T545).
- A part of a page that fails to load now says so, instead of showing an empty list, a zero or "no findings"
  (CRM-T546).
- Merge and undo previews list every kind of record affected, marketing stops included (CRM-T547).
- A forecast you may not see reads as hidden; a server error page is reported as the service being unavailable
  (CRM-T548).

## [0.7.5] — 2026-12-27

### Fixed

- Refreshed native and converted forecasts together. Deal amounts retain exact minor units through display, sorting and export.
- Enabled the demo explicitly in the page benchmark and checked for the loaded contact in both runs.

## [0.7.4] — 2026-12-26

No changes to the web UI; the version follows the service.

## [0.7.3] — 2026-12-26

### Changed

- Updated `@lilydesignsystem/*` (calendar 0.8.2, data-grid 0.12.2, gantt-chart 0.9.2, headless 0.24.0, kanban-board 0.9.2, locale-translations 0.11.0, record-editor 0.4.0), `@sveltejs/adapter-node` 6.0.8, `@sveltejs/kit` 3.7.0, and `vite` 8.4.6 (`CRM-T453`). Adapted the deal board (`src/routes/deals/+page.svelte`) to `svelte-kanban-board` 0.9.2's undo check by retaining committed amount text while stored minor units and locale match.
- Migrated `{@const}`, `class:`, and `use:enhance` usages across seven components and routes to Svelte 5 `{const ... = $derived(...)}`, `class` arrays/objects, and `{@attach fromAction(enhance)}`, eliminating all `svelte-check` deprecation warnings (`CRM-T452`).

## [0.7.2] — 2026-12-25

### Fixed

- Reports and attribution show exact minor units even above the safe integer range of JavaScript.
- Quotas show failed refreshes and hide stale results. After a partial SLA policy save, the list reflects the saved targets and the editor retains the unsaved calendar choice (CRM-T450).

## [0.7.1] — 2026-12-25

### Added

- The contact's page says when marketing to the contact is stopped, why and since when, and lets a user who may delete the contact lift the stop (CRM-T448).

## [0.7.0] — 2026-12-24

### Changed

- The quotas page is not shown to a reader it would show credit for a deal they may not open, and says why (CRM-T445).
- The executive page says why saved forecasts are not shown to a reader who may not open every deal (CRM-T446).

### Fixed

- The quotas page says that the standings could not be read, where it said that no quota covers today.

## [0.6.5] — 2026-12-24

No changes to the web UI; the version follows the service.

## [0.6.4] — 2026-12-24

### Added

- A page for business calendars, `/business-calendars`: working hours, a time zone and holidays. An SLA policy chooses one on `/sla-policies` (CRM-T441). Hours can end at midnight, written `24:00` (CRM-T442).

## [0.6.3] — 2026-12-24

### Added

- **Waiting jobs** names the campaign, and an administrator can run a job again or clear it there (CRM-T384). Campaign sends that failed are listed too (CRM-T437).
- A page for SLA policies, `/sla-policies`: make, change or remove the policy of each priority (CRM-T439).

### Fixed

- The exchange rates and quotas pages no longer scroll sideways on a phone; their tables scroll in their own box (CRM-T440).

## [0.6.2] — 2026-12-23

### Fixed

- Changing a record's tags keeps a change someone else made to them meanwhile (CRM-T434).

### Changed

- Lily Design System: calendar 0.8.0, gantt chart and kanban board 0.9.0, link and search pickers 0.3.0, share picker 0.4.0, locale and text size pickers 0.5.0, theme picker 0.7.0 and picker bar 0.13.0. Svelte 5.63.0 and Vite 8.4.5 (CRM-T435).

## [0.6.1] — 2026-12-23

No change to the UI; the version follows the service.

## [0.6.0] — 2026-12-23

### Security

- **Low:** opening a sign-in link signed the browser in at once, so a mail scanner could use up the link, and someone could sign another person's browser in to an account of their own. The page now has a Sign in button (CRM-T424). Affects 0.5.0 and earlier. [GHSA-5ggm-5qw2-7h2q](https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/GHSA-5ggm-5qw2-7h2q)

### Added

- A draft, scheduled or running campaign can be cancelled, after a confirmation, and a running one can be run on where an earlier run stopped (CRM-T424). The strings are machine-written in 20 languages and unreviewed.

### Changed

- The idle period is counted across all of a browser's tabs, so a tab left open no longer signs out the one in use. A computer that slept through the period is signed out at the next input (CRM-T424).
- The unit tests' coverage counts every source file: 55.94% of lines, with a floor of 55% overall and 99% for the 37 files that meet it. The 99% given before counted only the files a test loaded (CRM-T424).

### Fixed

- Moving a deal to a lost stage on `/<locale>/kanban` gives the reason the service requires; it was always refused (CRM-T424).
- A notification about a ticket links to the ticket list instead of a page that does not exist, and marking one read updates the unread count in the menu (CRM-T424).
- A campaign whose run was refused shows the state it is in, and can be run again (CRM-T424).
- A workflow task due in 0 days keeps its due date (CRM-T424).
- A second change to a record's tags can no longer undo one still being saved from the same panel (CRM-T424).
- Running or saving a saved report with several filters no longer drops all but the first (CRM-T424).
- A campaign funnel or a lead's score breakdown that cannot be read says so (CRM-T424).
- Undoing a merge reloads the contact's links, and `/contacts` opens on an address with a stray `%` (CRM-T424).

## [0.5.0] — 2026-12-20

### Added

- The campaign form asks for the consent purpose and for what happens to a message whose outcome is unknown (send it again, or not; not, unless chosen), each explained on the form. A selected campaign shows its rule and, until it completes or is cancelled, lets it be changed (CRM-T380, CRM-T413). The tour keeps both. The eleven strings are machine-written in 20 languages and not reviewed.
- Attribution, the knowledge-base deflection counts, an account's lifetime value and a campaign funnel converted by closing day, and the quota, team and territory standings say which time zone their days are counted in, as the service names it (CRM-T383). The tour counts in UTC and says so. The sentence is machine-written in 20 languages and not reviewed.
- `/jobs` lists the background jobs waiting for a person, oldest first: the worker, the runs so far, why it waits and since when (CRM-T384). It reads only; nothing on the page releases or clears a job. It is for an administrator, and others see a refusal. The strings are machine-written in 20 languages and not reviewed.

### Changed

- The contact and account edit forms use Lily's record editor. A save sends only the fields that changed, and nothing when none did; a refused field is marked, takes the focus and keeps what was typed (CRM-T415). Not checked with a screen reader.
- The latest Lily Design System releases, with "NHS Wales DHCW Light" and "NHS Wales DHCW Dark" in the theme picker (CRM-T415).
- The container runs on Node 26 (`distroless/nodejs26-debian13`, by digest), the major it is built with and `engines.node` names; it ran on Node 24 (CRM-T402).

### Fixed

- When the service refuses a repeat of a request because the first one is still running, or made its change and lost its answer, the page says the change may already have been made and to check before trying again. It showed the general conflict message, or the page's own "could not save" (CRM-T343). The 20 translations are machine-written and not reviewed; not checked in a browser.

- The quotas page shows quota, revenue, remaining, commission, team and territory amounts from the service's exact text when it sends it, so an amount above 2^53 − 1 minor units is no longer one unit out (CRM-T398). Not checked in a browser with such an amount.

- Contact and account detail pages now format bundled deals using `amount_minor_text` when present instead of coercing large integer amounts through JS numbers (CRM-T392), and `/contacts/[pid]` warns on individual sections (`activities`, `deals`, `tickets`) when capped at 200 rows (`truncated`) (CRM-T393).

- The lead, contact and account import pages warn when the duplicate check was limited (CRM-T331). The 21 messages are machine-written and unreviewed.

- **The container refused any attachment over 512 KiB** with a 413, though the service accepts 10 MiB. The image now sets `BODY_SIZE_LIMIT=10M`. If you run `node build` yourself, or raised the service's attachment limit, set `BODY_SIZE_LIMIT` to match (CRM-T345).

- The workflow rules page tells anyone but an administrator that it is for administrators, and offers them no controls; it also shows why the list could not be loaded instead of an empty list (CRM-T375).

- The quota and clawback forms refuse an amount they would have to round (more decimal places than the currency has, or above 2^53 − 1 minor units) instead of sending a nearby number (CRM-T368).

## [0.4.0] — 2026-11-30

See the repository [CHANGELOG](../CHANGELOG.md#040--2026-11-30).

### Fixed

- Reviewers can retry a failed duplicate search while keeping their contact edit open. After a merge or undo,
  the page clears the old candidates while it fetches fresh results (CRM-T62).

- Opening another contact discards unsaved edits and merge or undo confirmations. A late preview for a cancelled
  candidate can no longer replace the current candidate's preview, and a late erasure response leaves the current page open.

- Switching tickets or cancelling a handover now discards its assignee and reason. A response to a submitted
  handover can arrive while another ticket is selected without closing that ticket's draft (CRM-T317).

- The contact page shows when the duplicate search covered only part of the contact list, including when it returned
  no matches (CRM-T331). The notice is available in all 21 locales. The 20 translations are unreviewed drafts.

- The ticket board no longer sends a rename of a title it shows masked (`•••`): it says the title is hidden instead
  (CRM-T321). The service refused such a rename already. One new string; the 20 other languages are machine drafts.

### Added

- The duplicate review lists fields that agree partially or were unavailable for comparison, including phone and
  email when applicable (CRM-T328). The new labels in the 20 non-English locales are unreviewed drafts.
- The executive page takes a from and to day and shows the period pack and the service level attainment for that
  window; a window that ends before it starts is refused, as the service refuses it (CRM-T315, CRM-T341). No new
  strings.
- The tickets page lists the open and pending tickets nothing has touched for at least a chosen number of days (7 by
  default), longest idle first (CRM-T317); it lists tickets, never ranks people. Five new strings; the 20 other
  languages are machine drafts.
- A selected article lists its earlier published versions, read-only, each with the day it was replaced (CRM-T313).
  The tour invents the earlier wording, as it keeps no edit history. Two new strings; the 20 other languages are
  machine drafts.
- The executive page shows service level attainment over the window (CRM-T315): the share of first responses and of
  resolutions on time, of those decided, with how many are not yet decided, and the deadlines behind the figures. The
  13 new strings in the 20 other languages are drafts written by Claude, not reviewed. The tour's back end answers
  `GET /insights/sla-attainment`.
- The ticket queue's panel shows who holds the selected ticket, hands it to another person (or to no one) with a reason,
  and lists its handovers (CRM-T317). The five new strings in the 20 other languages are drafts written by Claude, not
  reviewed. The tour's back end answers `GET /tickets/{pid}` and `POST /tickets/{pid}/assign`.

## [0.3.0] — 2026-11-24

### Added — the interface in 13 more languages (CRM-T297)

- Bengali, Danish, Indonesian, Italian, Japanese, Korean, Dutch, Portuguese, Russian, Swedish, Swahili, Urdu (right to
  left) and Vietnamese (`bn-001` to `vi-001`), so every language the role guides are in has interface strings. All are
  machine-written drafts that no native speaker has reviewed; the register and each locale's review record say so.

### Changed — the guided tour is opt-in (CRM-T92)

- The in-memory tour is disabled unless `CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR=on`. Each visitor still gets an isolated,
  random session and the least-recently-used copy is removed above the 200-session cap.
- Playwright opts in explicitly. The image smoke checks both the unconfigured, off-by-default image
  and an explicitly enabled tour.

### Fixed — localized numeric input (CRM-T268)

- A German deal edit of `12.50` now shows the existing format error. Correctly grouped inputs
  such as `1.234,50` in German and `12,34,567.50` in Hindi still work. Negative numbers copied
  from the locale's formatter can include its direction mark.
- The FX form sends a one-billionth rate as `0.000000001`, which the service accepts.

## [0.2.0] — 2026-11-18

Released with service 0.2.0.

### Added — page load benchmark (CRM-T262)

- `pnpm perf:pages` (`playwright.perf.config.ts`, `tests/perf/page-load.spec.ts`): eleven tour
  pages loaded cold and warm, plain and throttled to a mid-range phone, with first byte, DOM ready,
  load, largest contentful paint, requests and script bytes. Not part of `test:e2e` and not a gate;
  the results are in `BENCHMARKS.md`.

### Added — the privacy notice is held to the code (CRM-T253)

- `privacy-notice.test.ts`: every cookie or storage write in the UI's and the site's source must be
  listed, and the notice must name exactly what is written.

### Added — a footer link to the privacy notice (CRM-T252)

- "Privacy notice" in the footer, in eight languages (machine-written), links to the notice on the
  project's site in the UI's language, or in English where the site has none. Tests:
  `privacy.test.ts` (2), one in `storage.spec.ts`.

### Fixed — nothing is kept until a choice is made (CRM-T251)

- A first visit no longer writes `mxi.crm.locale` or `lily-text-size`. A language named in the
  address is shown and not kept; a picked language, text size or theme is kept. What is kept is
  listed in `docs/privacy-notice.md`. Tests: `kept-choice.test.ts` (4), `storage.spec.ts` (5).

### Changed — no theme-picker override (CRM-T250)

- `svelte-picker-bar` 0.7.0, which asks for `svelte-theme-picker` `^0.4.0`, so the pnpm override
  is removed. A unit test checks the lockfile holds one theme picker, 0.4.0, and no override.

### Changed — Follow this device, kept in a cookie (CRM-T249)

- The theme picker's first option is "Follow this device", the browser's light/dark setting, which
  is chosen until the person picks a theme and can be chosen again. The choice is kept in the
  `crm-theme` cookie, not `localStorage`, and the server sends the page in it. Lily
  `svelte-theme-picker` 0.4.0, `svelte-picker-bar` 0.6.0 and `svelte-headless` 0.9.0.

### Changed — the browser's light/dark setting (CRM-T246, CRM-R96)

The UI shows the `dark` or `light` theme from the browser's `prefers-color-scheme`, follows a change of it while a page is open, and keeps following it on later visits. Before, the first visit's theme was saved as though picked, so the setting stopped being followed. A theme picked in the theme picker overrides the setting and is remembered under `crm-theme`; the old `lily-theme` key is removed, so a theme picked before this change must be picked again once. Tests: `theme.test.ts` (4), `theme.spec.ts` (5). **Not done:** no way back to following the setting once a theme is picked; Chromium only.

### Added — bundle size (CRM-T242)

`scripts/bundle-size.mjs` (`pnpm size`, after `pnpm build`) reports the built JavaScript and CSS, raw and gzipped, the part every page loads, and the ten largest files. At `28c39a4`: 372.0 KiB of JavaScript gzipped in 83 files, 19.8 KiB on every page. **Not done:** no page's own code is traced, and no load time is measured.

### Fixed — the calls to the authentication service send no `Origin` (CRM-T240)

`src/lib/server/auth.ts` calls the authentication service with the platform's `fetch` by default, and the sign-in, verify, sign-out and API proxy routes no longer pass SvelteKit's, which set `Origin` to the UI. A service on axa 0.13 would refuse the token exchange and sign-out with that header. The `fetch` parameter moved last, for tests. Tests: `auth.test.ts` (no `Origin` on any of the five requests), and `verify.test.ts` now stubs the fetch the route uses. **Not done:** not run against an authentication service.

### Changed — Playwright 1.65.0 (CRM-T239)

`@playwright/test` `^1.65.0`, locked at 1.65.0. 197 Playwright tests pass. **Not done:** 1.65.1 is inside the seven-day cooldown.

### Changed — the API proxy drops the browser's `Origin` (CRM-T237)

The proxy at `/api/proxy/*` no longer passes an `Origin` to the service, and calls it with the platform's `fetch`, as SvelteKit's sets `Origin` to the UI on any request to another origin. That `Origin` names the UI, not the service, so the service's cross-site write guard (axa 0.13) refused every write without a `Sec-Fetch-Site` as a mismatch, including those the UI's own server makes. `Sec-Fetch-Site` is still passed, so a write another site sends through the proxy is still refused. Checked against the service on axa 0.13: through the proxy, a write with no browser headers, with the UI's `Origin` alone, and same-origin is `200`; a cross-site one is `403`. **Not done:** the auth service (`AUTH_API_URL`) is still called with SvelteKit's `fetch`; a move of that service to axa 0.13 would meet the same `Origin`. (Fixed in CRM-T240.)

### Added — start the tour in one click from the tour page (CRM-T233)

With the tour on, `/tour` shows a "Start the tour" button (`tour.begin`), a form POST to `?/start` that gives the visitor a tour session, as signing in as `example@example.com` does, and opens the home page. A visitor already in the tour keeps their copy. Reading the page starts nothing, so a crawler creates no sessions (they are capped at 200, the oldest dropped). With the tour off, the page shows neither the button nor the demo address. One string in the eight locales (machine drafts but English; register counts updated). Tests: 3 Playwright tour tests. **Not done or verified:** translations unreviewed; not run in the UI image smoke test.

### Added — the stalled flag on the deal board and the deal page (CRM-T183, CRM-R4)

`ListedDeal` (`stalled`, `last_touched_at`) from `listDeals`, checked against the generated `ListedDeal` schema; `schema.d.ts` regenerated. The board gives a stalled card Lily's card `flag` (`deal.stalled`); the deal page shows `deal.stalledSince` and keeps it after an edit (not a touch); the reports page's calendar form sets `stalled_after_days` (`org.stalledAfter`). Three strings in the eight locales (machine drafts but English; register counts updated). The tour's stand-in derives the flag as the service does (`listedDeals`), with `deal-4` and `deal-6` untouched for 40 days. Tests: 3 vitest, 2 Playwright tour tests. **Not done or verified:** translations unreviewed; the save button still reads "Save the calendar"; the stand-in does not log activities on deals, so its activity rule is untested in the browser; not run against a live service.

### Changed — the review records cover the web form's refusals; `schema.d.ts` regenerated (CRM-T182)

Each locale's record in `spec/reviews/` names the web form's refusals (the service's `rules::public_text`) among what a review covers; none is reviewed. `src/lib/api/schema.d.ts` regenerated for the `/forms/{slug}` description. No page changed.

### Changed — the review records cover the confirmation mail; `schema.d.ts` regenerated (CRM-T180)

Each locale's record in `spec/reviews/` names the web form's confirmation mail and answer (the service's `rules::public_text`) among what a review covers; none is reviewed. `src/lib/api/schema.d.ts` regenerated for the form's new `language` field. No page changed.

### Added — the organization's calendar on the reports page; the reader's zone sent with every request (CRM-T171)

`client.ts` sends `CRM-Time-Zone` (the browser's zone, `readerZone()`) with every API request, so the service's "today" is the reader's. The reports page groups by fiscal quarter and fiscal year as well as month, says which zone and fiscal start a result used, and has a form for the organization's time zone and fiscal start month (refused for a non-administrator by the service). `organizationSettings` and `setOrganizationSettings` in `crm.ts`; `schema.d.ts` regenerated; 12 strings in all 8 locales (machine drafts). The stand-in serves the settings and the fiscal groups. Tests: `tests/unit/reader-zone.test.ts` (2), 2 in `demo.test.ts`, a tour test. **Not done:** the form is on the reports page, not a settings page of its own; the stand-in's months are UTC months.

### Changed — grid headers and five pages in the catalogue; a review record per locale (CRM-T175)

Every `header: "…"` literal (58) and the English text of the executive, partners, engagement, DPO and follow-ups pages are catalogue strings in all 8 locales (110 new English keys, 7 of them plural groups; machine drafts); column arrays that call `t()` are `$derived`. Visible English changes: a count of one reads "1 contact", "1 touch", "Next 1 day", and two counts are no longer bold. `spec/reviews/<locale>.md` is one review record per locale (none reviewed; `de-de` and `zh-cn` kept as regional codes, with the reason). Tests: `catalogue-literals.test.ts` (3), `review-records.test.ts` (3); `right-to-left.spec.ts` finds the executive range by `data-testid="exec-window"`. 296 vitest, 191 Playwright. **Not done:** literals elsewhere were not scanned; follow-up activity kinds, the export name and format names stay; four tour texts still say "Funnel" in English; `scripts/update-translation-register.mjs` writes English's count to every row.

### Changed — a template's language, and import columns in other languages (CRM-T169)

The templates page has a language field (a new template starts in the page's language); the tokens' placeholders come from `GET /api/email-templates/tokens?language=`, every token can be given its own fallback (a token without a built-in one was hidden), and a note says when the language has none built in. `mergeTokens(language)`; `EmailTemplate.language`; `schema.d.ts` regenerated. Two strings, `tpl.language` and `tpl.noBuiltIn`, in all 8 locales (machine drafts); the register and the locale review regenerated. The tour's stand-in mirrors the service's per-language fallbacks (`TEMPLATE_FALLBACKS`, held to the service's table by a test) and guesses lead columns from a part of the service's per-language header names (`COLUMN_NAMES`). Tests: 4 vitest, 1 tour test. **Not done:** the language field is free text, with no picker; the Svelte autofixer was not run on the page.

### Fixed — per-currency totals wrap on a phone (CRM-T176 follow-up, CRM-R46)

The deal list's forecast and the executive page's won value joined each currency's total to the next with a non-breaking space, so with the tour's three forecast currencies (CRM-T176) the line could not wrap and `/deals` scrolled sideways by 21px at 360px in CI's Chromium on Linux (not on macOS). Each total is now followed by a non-breaking space and a `<wbr>`, so the line can break between currencies and the text still reads with a space between them. (The first attempt, a `{" "}` expression, failed ESLint's `svelte/no-useless-mustaches` in CI and was replaced.) Checked locally: `/deals` overflowed by 14px at 330px and 44px at 300px before, 0 at 360px and 300px after; ESLint clean. **Not verified:** on Linux before the push (CI is the check).

### Fixed — search keeps other scripts' marks and takes one ideograph (CRM-T170)

`src/lib/search.ts`'s `fold` drops marks only from Latin, Greek and Cyrillic letters (it dropped every mark, so a Devanagari vowel sign or a Thai tone mark was lost and `प्र` matched `पर`); `longEnough` is the service's rule (two characters, or one ideograph or kana), used by the search page and the tour's stand-in. Tests: 3 in `tests/unit/search.test.ts`; a tour test finds `王芳` by `芳` and `प्रिया वेंकटरमन` by `वेंकट`. **Not done:** the list filters elsewhere in the UI were not changed.

### Changed — the tour carries a yen and a dinar deal, rates from other bases and names in other scripts (CRM-T176)

The stand-in's `deal()` and `campaign()` take minor units (the `pounds` parameters and their `* unitOf("GBP")` are gone); "Depot routing platform" is ¥14,500,000 and "Developer tooling licences" KWD 9,600.500; EUR→JPY, KWD→EUR and INR→KWD rates join the three GBP ones; five contacts are 王芳, प्रिया वेंकटरमन, Nguyễn Thị Lan, نور حداد and 田中 博 (four with given and family names stored) and two leads 김민준 and Oluwaseun Adeyemi. The stand-in's forecast and forecast trend total each currency apart (they put every deal under GBP). Tests: 4 in `tests/unit/demo.test.ts` (exponents 0, 2 and 3; three rate bases; four scripts and a family-name-first order; no `pounds`); in the tour, the board's yen and dinar amounts and a deal report converted to euros through three bases; the forecast, report and rate-list expectations follow the data. 284 vitest, 189 Playwright. **Not done:** the won deals stay GBP; no native speaker checked the names.

### Fixed — the Arabic page mirrors: tables, state cards and arrows (CRM-T174)

`app.css` uses logical properties (`text-align: start`, `border-inline-start`), so tables and state cards mirror on the Arabic page. Every literal arrow is gone: `arrow()` and `formatDateRange`, ported from the workforce planning UI (WPM-T377) into `locale-format.ts` and shared with it in behaviour, point along the page's direction and write a date range with `Intl`'s `formatRange`, and the CRM's own `backArrow()` points the four back links against it. The tour step about the move buttons fills `{arrow}` in all 8 locales. Tests: `tests/unit/right-to-left.test.ts` (7, with a scan for physical left/right styles and literal arrows) and `tests/e2e/right-to-left.spec.ts` (4: the Arabic table, back link and date range, and English beside them; the Arabic pages axe-clean). 280 vitest, 188 Playwright. **Not done:** the Lily components' own styles were not audited; there is no `<bdi>` around mixed-direction text; the matrix and executive labels are still English (CRM-T175); Chromium and the light theme only; no native review. The Svelte autofixer reported no issues on the changed components.

### Fixed — plural forms follow each language's rules (CRM-T173)

`tn`, `translatePlural`, `pluralCategory` and `pluralCategories` in `i18n.svelte.ts`, ported from the workforce planning UI's and shared with them in behaviour, choose a string's form with `Intl.PluralRules` in the page's locale, and `tf`/`tn` fill numbers in the page's format. Ten strings that fill a count are now plural groups holding exactly each language's CLDR categories (Arabic and Welsh six, Spanish and French three, Chinese one; machine drafts); the board's `count === 1` is gone, so a report reads "1 group … was left out", not "1 groups". Tests: `tests/unit/plurals.test.ts` (17, with a per-locale category parity check); the register and parity tests treat plural forms per language. 273 vitest, 184 Playwright (one run had a timeout on the phone-width tour test, which passed alone and on the next full run). **Not done:** no native review of the forms; no ordinal rules; Lily packs' own counts are the packs'. The Svelte autofixer reported no issues on the changed components.

### Fixed — dates, numbers, percentages and the week in the reader's locale (CRM-T172)

`src/lib/locale-format.ts` and `src/lib/reader-calendar.ts`, ported from the workforce planning UI's modules (WPM-T375, WPM-T378) and shared with them in behaviour, format every number, percentage, basis point and date in the page's locale (a date-only value in UTC, a timestamp in the reader's time zone) and read typed numbers through `money.ts`'s parser. Every `toLocaleString()` without the page's locale, every hand-built `%` and the ISO dates put straight into tables are gone; the CLV, split-share, commission-tier and exchange-rate fields take a decimal comma in a decimal-comma locale and refuse what is not a number in the page's language (`number.invalid`, 8 locales, machine drafts). "Today" is the reader's date, not UTC's, and the follow-up calendar's first day and weekend come from CLDR week data for the reader's region (a reader in Egypt gets Saturday first and a Friday–Saturday weekend), not a fixed Saturday–Sunday. Tests: `tests/unit/locale-format.test.ts` (17, with a scan for hand-rolled formatting), `tests/unit/reader-calendar.test.ts` (11), `tests/e2e/locale-format.spec.ts` (3, each axe-clean). 256 vitest, 184 Playwright. **Not done:** the service's "today" and an organization time zone (CRM-T171); the tour's stand-in still uses the UTC date; a rate with more than 15 significant digits is rounded before it is sent; numbers inside catalogue strings (CRM-T173); English grid headers (CRM-T175). Not run against a live service; Chromium only. The Svelte autofixer reported no issues on the changed components; its suggestions about existing `$effect` loaders were left as they are.

### Fixed — one money formatter and parser; no built-in currency (CRM-T167, CRM-T168)

`src/lib/money.ts`, ported from the project portfolio and workforce planning UIs (the three share the behaviour and change together), replaces `money()` in `crm.ts`, the hand-made formatters on the attribution and reports pages, and every `* 100` and `/ 100` on money: the deal board edits the amount as text in the page's number format, the deal page and the quota and clawback forms read a decimal comma, and the deal list sorts major units of each deal's own currency. The exponent comes from the service's ISO 4217 table (a unit test compares the two), falling back to `Intl`. The quota, rate and campaign forms start empty; the campaign form has a currency field, since the service now requires one. The tour's stand-in converts by exponent and refuses what the service refuses. Three strings in all 8 locales (machine drafts); `schema.d.ts` regenerated. Tests: `tests/unit/money.test.ts` (21, with scans for a fixed 100, a hand-made currency formatter and a built-in currency) and `tests/e2e/money.spec.ts` (a yen deal, a German decimal comma, a KWD deal, each axe-clean); the board tests find the editor as a text box. 228 vitest, 181 Playwright. **Not done:** the rate field takes a decimal point only; percentages are CRM-T172's; the tour is GBP only (CRM-T176); the live suite (`tests/live`) was changed but not run.

### Fixed — the default `CONTACT_RELATIONSHIP_MANAGEMENT_API_URL` reaches the service (maintenance, 2026-10-30)

The default and `.env.example` were `http://localhost:1241`, but the BFF proxy sends `/api/proxy/<path>` to `<CONTACT_RELATIONSHIP_MANAGEMENT_API_URL>/<path>`, so a default local setup missed the service's `/api` routes. Both are now `http://localhost:1241/api`. `src/lib/server/api-url.ts` holds the default and the URL building (a blank value takes the default, trailing slashes are dropped), pinned by `tests/unit/api-url.test.ts`. No `/api` is appended to a value without it: a service behind another prefix sets the whole base, and guessing would hide a wrong setting. A deployment that set the old form keeps missing the routes until it adds `/api`. **Not verified:** the proxy was not run against a running service; the live Playwright suite already passes `<API>/api` and was not run.

### Fixed — `/followups` passes the WCAG AA contrast check again (CRM-R77)

A calendar day outside the shown month was drawn at 60% opacity, which faded a follow-up on a weekend in it to 4.35:1 (#747476 on #f7f7f7), under AA's 4.5:1, and the axe gate on `/followups` failed. Such a day now has a dashed border and a light, italic day number instead, at full contrast. The a11y suite (40 pages) and the whole Playwright run pass. Checked in the default light theme only; the other Lily themes and dark mode were not scanned.

### Changed — dependency update (maintenance, 2026-10-30)

`pnpm update` (svelte 5.57.3, typescript-eslint 8.72.1, @types/node 26.6.6); `@lilydesignsystem/svelte-locale-translations` 0.4.0 and `@lilydesignsystem/svelte-picker-bar` 0.5.1, still pinned exactly. Check, vitest, build, lint and Playwright pass. **Held back:** TypeScript 7.0.2, which `svelte-kit sync` (SvelteKit 3.1.0) cannot load the tsconfig with, and which openapi-typescript 7.13 does not support (it asks for ^5). Not run: the image build.

### Changed — user references are `person:` (CRM-T162, CRM-D18)

The tour's stand-in reads a `worker:` reference as `person:` on teams, quotas, splits, clawbacks and territories, as the service does (`userRef`, unit-tested), and its stand-in user is `person:demo`. The split hint's example reads `person:ada:60` in all eight locales (machine drafts; only the example changed, and the prose still says "worker" where it did). The API types are regenerated. The pages' wording still calls sellers workers.

### Changed — the teams import's answer (CRM-T161, CRM-R73, CRM-D17)

`TeamImport` gains `without_person_ref` and the tour's stand-in answers it; the API types regenerated. Imported teams' members are now `person:` references. The `/quotas` page does not show the new count.

### Added — the employment check on `/quotas` (CRM-T160, CRM-R94)

A button beside the teams import asks the worker service which contacts are employees and says how many were marked (in the tour, how many would be asked about); three strings in the eight locales (machine drafts, 703 per locale); a tour test; the API types regenerated.

### Added — "Employee — marketing paused" on a contact (CRM-T158, CRM-R92)

The contact's page shows each employment the service reports, with the organization reference and the date; one string in the eight locales (machine drafts, 700 per locale); two stubbed Playwright tests; the API types regenerated.

### Added — the click delay on the page (CRM-T157, CRM-R91)

One input on `/attribution`, disabled unless clicks are counted; one string in the eight locales.

### Added — the position share on the page (CRM-T156, CRM-R90)

An end-share input on Attribution; one string in the eight locales.

### Added — attribution settings on the page (CRM-T155, CRM-R89)

A half-life for time decay and a delay for opens; two strings in the eight locales.

### Added — a ticket's reference on the tickets page (CRM-T154, CRM-R88)

`ticketReference` and one string in the eight locales.

### Added — close-day rates on the campaign funnel (CRM-T152, CRM-R86)

A checkbox beside the conversion; the rates list is keyed by currency and day.

### Added — close-day rates on the attribution page (CRM-T151, CRM-R85)

A checkbox converts each deal's share at the rate of the day it closed; the tour's per-day conversion is shared with the report builder.

### Added — close-day rates on the report page (CRM-T149, CRM-R83)

A checkbox converts each deal at the rate of the day it closed, for won or lost deals; the rates list is keyed by currency and day.

### Added — suggested articles on the tickets page (CRM-T133)

`ticketSuggestions`, a list under the selected ticket, the tour's suggestions and a sixth knowledge-base article, 1 key in 8 locales (machine drafts), regenerated `schema.d.ts`; one Playwright test (and the help centre test now counts five).

### Added — lint and format as tests (CRM-T147)

`tests/unit/lint.test.ts`; `lint` and `format` cover `src`, `tests`, `scripts` and the top-level configuration; `vite.config.ts` formatted.

### Added — a note on left-out groups (CRM-T145)

The Reports page says how many groups were left out; `scripts/update-translation-register.mjs` refreshes the register's counts.

### Changed — axe over every page (CRM-T144)

`tests/e2e/a11y-routes.ts` lists the pages; error text contrast, link underlines and target size, the pipeline drop-down's name and the calendar's day names were fixed.

### Changed — no page shows the service's error text (CRM-T143)

A failed call is now a fixed, translated message chosen by its status; the service's `description`, `detail` and an error's `message` never reach the screen. An ESLint rule and a unit test hold the pages to it. The help page decides "not found" by status, not by reading the error's words.

### Added — a translation-review register (CRM-T142)

`spec/translation-register.md` and five Vitest tests; `spec/locale-review.md` regenerated.

### Added — bridge buttons (CRM-T139)

A button on a won deal to open its delivery idea in the project portfolio, and one on `/quotas` to set teams from the worker service.

### Added — clawbacks on `/quotas` (CRM-T138)

A form to claw credit back from a worker on a won deal and to give it back.

### Added — close-day rates on the CLV panel (CRM-T137)

A checkbox to convert each deal at the rate of the day it closed.

### Added — territories on `/quotas` (CRM-T135)

A form to set a territory and its accounts, the revenue won in each per currency, and what was won on accounts in no territory.

### Added — teams on `/quotas` (CRM-T134)

A form to set a team and its workers, and each team's quotas, revenue, attainment and what remains per currency; a worker with no quota is marked.

### Added — split a won deal on `/quotas` (CRM-T132)

A form to share a won deal between workers or credit its owner alone, `setDealSplit` and `deleteDealSplit`, the tour's splits and attainment, 6 keys in 8 locales (machine drafts), regenerated `schema.d.ts`; one Playwright test.

### Added — "Waiting too long" on the tickets page (CRM-T131)

`wait_limit_exceeded_at` on `Ticket`, the mark beside the SLA state, the tour's flagged ticket, 1 key in 8 locales (machine drafts), regenerated `schema.d.ts`; one Playwright test.

### Added — "Customer replied" on the tickets page (CRM-T130)

`ticketCustomerReply`, a button on a waiting ticket, the tour's route, 1 key in 8 locales (machine drafts), regenerated `schema.d.ts`; the Playwright test extended.

### Added — convert the CLV in the panel (CRM-T129)

A "Show in" field on `ClvPanel` with the converted line and what was left out, the tour's conversion, 1 key in 8 locales (machine drafts), regenerated `schema.d.ts`; the Playwright test extended.

### Added — retention from history in the CLV panel (CRM-T128)

A checkbox on `ClvPanel`, `retentionFromHistory` in `accountClv`, the tour's stub, 2 keys in 8 locales (machine drafts), regenerated `schema.d.ts`; the Playwright test extended.

### Added — a CLV panel on the account page (CRM-T127)

`ClvPanel` (margin, retention, years and discount in percent; 12 keys in 8 locales, machine drafts), `accountClv` and `Clv` in `crm.ts`, the tour's `/accounts/{pid}/clv`; one Playwright test.

### Added — quotas and commission plans (CRM-T125)

`/quotas` (where everyone stands, quotas, plans; 26 keys in 8 locales, machine drafts), typed calls in `crm.ts`, the tour's quotas and plans, regenerated `schema.d.ts`; one Playwright test. Also fixed the demo-data unit test for `/kb/articles/x`.

### Added — opens and clicks as attribution touches (CRM-T124)

Sent, opened and clicked checkboxes on `/attribution` (5 keys in 8 locales, machine drafts); the tour's provider-reported open and click; one Playwright test.

### Added — a public help centre (CRM-T123)

`/help` and `/help/{pid}`, open to a signed-out visitor; a Public help centre panel on `/articles`; 19 keys in 8 locales (machine drafts); the tour's help centre; two tests.

### Added — time-decay and position-based attribution (CRM-T122)

Two more models on `/attribution` (2 keys in 8 locales, machine drafts), the tour's integer sharing, and one Playwright test.

### Added — SLA clock stopped marker (CRM-T121)

The tickets page marks a ticket waiting for the customer "SLA clock stopped" (`ticket.paused`, 8 locales, machine drafts); one Playwright test.

### Added — converted forecast (CRM-T117)

A "Show in" box on the deal board's forecast strip, with the converted total, the rates used and the totals left out; one Playwright test.

### Added — converted campaign ROI (CRM-T116)

A "Count other currencies at the rate in force" checkbox on the funnel (one key in 8 locales, machine drafts), with the rates and left-out amounts shown; one smoke test.

### Added — converted attribution (CRM-T115)

"Show in" and "Rates as of" on `/attribution`, with the rates used and the credit left out; tour arithmetic shared with the Reports page and one Playwright test.

### Added — exchange rates (CRM-T114)

`/fx-rates` to list, set and delete rates; "Show in" and "Rates as of" on the Reports page, with the rates used and the sums left out shown. 18 keys in 8 locales (machine drafts), tour rates and two Playwright tests.

### Added — attribution page (CRM-T113)

`/attribution`: choose the model, the window and the dates; each campaign's credit per currency with a bar, and the deals no campaign touched apart. 20 keys in 8 locales (machine drafts), tour data and a Playwright test.

### Changed — Lily Design System and tooling

`@lilydesignsystem/svelte-headless` 0.6.1, `svelte-locale-picker` 0.3.1, `svelte-locale-translations` 0.3.0, `themes` 0.6.0 and `vite` 8.3.5. The new themes draw the sort glyph (⇅ ▲ ▼) after a sortable header as generated content, which put it into the header's accessible name ("Due ⇅"); `app.css` now gives it empty alternative text, so it still shows and is no longer read out. TypeScript stays on 6 (7.0.2 breaks `svelte-check`).

### Added — ESLint (CRM-T94)

`eslint.config.js` (recommended rules for JavaScript, TypeScript and Svelte); `pnpm lint` runs it after prettier. Fixed what it found: unused imports, a `let` that never changes, and `{#each}` blocks without a key on the splash and tour pages.

### Added — reports (CRM-R48)

`/reports`: build, run, save and reopen reports; a bar for each row.

### Added — tags (CRM-R47)

A tags panel on the contact, account, lead and deal pages, and a tag selector on the contact, account and lead lists.

### Fixed — the screens fit a phone (CRM-T110, CRM-R46)

At 360 px every screen scrolled sideways: the header's seven buttons ran past the edge (14 px on every page), and forms were wider than their panel (up to 49 px). The header now wraps below 40 rem, and a field takes at most its container's width. A Playwright test checks 32 screens at 360 by 740.

### Added — lead assignment (CRM-R44)

The workflows page offers the `lead_created` trigger, the lead source condition and the assign action; the lead page shows its owner.

### Added — contact and account import (CRM-R43)

`/contacts/import` and `/accounts/import`, linked from the lists.

### Added — attachments (CRM-R42)

A files panel on the contact, account, lead and deal pages (upload, download, delete). The BFF proxy now forwards `Content-Disposition` and `X-Content-Type-Options`.

### Added — custom fields (CRM-R41)

`/custom-fields` to declare them; a form of the fields on the contact, account, lead and deal pages.

### Added — workflow rules page, contact and account editing (CRM-R38 to CRM-R40)

`/workflows`: list, editor, dry run and run log. The contact and account pages have an edit form (names, job title, tier, industry).

### Added — component tests, and the API types are checked against the service (CRM-T93)

Tests for `DataTable`, `Board` and `LinksPanel`. The vitest `deps.inline` pattern never matched the Lily package it
was meant for; it now does. `src/lib/api/schema.d.ts` is generated from the service's OpenAPI document
(`pnpm api:types`), and `svelte-check` fails when a hand-written type in `crm.ts` expects something the document does
not promise. It found one: a stale deal's amount can be `null` when masked, which the type did not say.

### Changed — page data goes through one helper, and a slow answer cannot replace a newer one (CRM-T90)

Pages fetched in `$effect` blocks that each kept their own error handling, and a slow answer for a previous
record could overwrite the current one. `resource()` (`src/lib/resource.svelte.ts`) now loads each page's data,
drops any answer but the latest, and clears the previous record when the parameters change. `errorMessage()`
replaces 39 copies of the same error-to-text line. Visible changes: a failed load clears on the next try; the
articles search runs when the box is committed, not on each keystroke; the dashboard, DPO, engagement and partners
pages fetch their parts in parallel.

### Changed — one language is downloaded, not eight (CRM-T89)

The interface strings were one 3,300-line table (175 KB, 50 KB compressed) that every visitor downloaded for all
eight languages. Each language is now its own file under `src/lib/locales/`, and only English (19 KB, 7 KB
compressed) is bundled; the language a visitor chooses, or chose last time, is fetched when it is needed (17 to 34 KB,
7 to 8 KB compressed). While it loads the page shows English, then switches without a reload. Each locale file
is typed against the English keys, so a missing or extra key is a type error as well as a test failure.
`scripts/identical-to-english.mjs` lists the strings that match English, for native reviewers.

### Changed — each tour visitor has their own copy of the data (CRM-T92)

Signing in as `example@example.com` now starts a new demo session with a random id and its own copy of the
fictitious data, so one visitor no longer sees what another typed or moved. Before, every visitor shared one copy
under one fixed session id, and each new sign-in reset it for everyone. At most 200 copies are kept in memory; the
least recently used goes first, and that visitor starts again from the original data. Sign-out forgets the copy.
The tour remained on unless `CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR=off`; CRM-T92's later opt-in change closes that gap.

### Fixed — sign-in when the authentication service is down

A magic-link request to an unreachable authentication service threw, so the sign-in page rendered blank instead
of saying the request failed; it now says it failed. Sign-out is best-effort as documented: an unreachable service
no longer stops it. Found because the e2e test `another address is not the tour` failed locally (Playwright does
not run in CI; see CRM-T94).

### Changed — the tour's account pages list deals

In the demo data an account's deals are its contacts' deals, so `/accounts/{pid}` shows them as links to
the deal page (before, the list was always empty). Demo data only; the real service already returned them.

## [0.1.5] — 2026-10-21

### Changed — the UI image is built for amd64 and arm64 and published as one image (CRM-T74)

### Added — a deal can be edited and reopened on its own page (2026-10-21)

`/deals/{pid}` has an Edit button: name, amount and expected close, saved with `PUT /deals/{pid}`.
Only what changed is sent. A masked amount stays disabled, and a closed deal says it cannot be
edited instead of showing the form. Five new strings (`deal.edit`, `deal.save`, `deal.cancel`,
`deal.saved`, `deal.closedLocked`) in all eight locales.
A closed deal offers Reopen: a reason is required, it calls `POST /deals/{pid}/reopen` (back to the
pipeline's last open stage), then re-reads the deal and shows the edit form. Four more strings
(`deal.reopen`, `deal.reopenReason`, `deal.reopenConfirm`, `deal.reopened`). The live follow-up test now picks a random
day, because the calendar shows three events a day and earlier runs left tasks on the same one.

## [0.1.4] — 2026-10-21

### Added — links to external systems on account, deal and lead pages (CRM-R27, 2026-10-20)

The links panel is now a shared component (`LinksPanel`) used by the contact page and by new
record pages at `/accounts/{pid}`, `/deals/{pid}` and `/leads/{pid}`. The account and lead
tables link names to those pages; the deals page lists its deals under the board for the
same purpose. No new strings.

### Fixed — live tests no longer assume data

The follow-up test makes its own contact, and the deal-amount test selects its own pipeline.
Both failed on a database that was empty or held other pipelines.

## [0.1.3] — 2026-10-20

### Added — undo a merge from the survivor's page (CRM-R26, 2026-10-20)

A "Recently merged" list on a contact page shows the contacts merged into it, each with
Undo. Undo previews first (what goes back, what stays because it changed since, what is
restored, which fields are cleared, and the returning contact's consent), then needs a
reason. Thirteen strings in all eight languages (unreviewed by native speakers).

### Changed — Playwright's preview server moves to port 4373

Port 4173 is Vite's default, and another project's preview server on it made the first run
fail with every test timing out (Playwright reuses a server it finds there). The port is
now `4373`.

### Added — links to other systems on the contact page (CRM-R27, 2026-10-20)

A "Linked records" panel lists a contact's links to HubSpot, Salesforce, Attio, Pipedrive,
Microsoft Dynamics or elsewhere, each opening in a new tab (`noopener noreferrer`), with a
form to add one (system, address, optional label) and a Remove button. The service refuses
an address that is not `https` or is on the wrong domain, and the page shows its reason.
Merge previews now count moved links. Eleven strings in all eight languages (unreviewed by
native speakers); the tour has a sample HubSpot link. Contacts only: accounts, deals and
leads have no detail page.

### Changed — Lily Design System packages (2026-10-20)

`svelte-calendar` 0.6.0 to 0.7.0, `svelte-data-grid` 0.10.0 to 0.11.0,
`svelte-gantt-chart` 0.7.0 to 0.8.0, `svelte-headless` 0.5.0 to 0.5.1. Type check,
104 unit tests and 93 end-to-end tests pass unchanged. TypeScript 7 is available
and not adopted (a major version; svelte-check support not checked).

### Added — merge a duplicate into this contact (CRM-R24, 2026-10-19)

Each likely duplicate on a contact page has a Merge action. It asks the service
for a dry run, shows what will move and what marketing consent becomes (the
stricter of the two), requires a reason, and merges only on confirmation. The
duplicates hint now says nothing changes until you choose Merge. Labels in all 8
locales (not reviewed by native speakers). Needs a service with `POST
/api/contacts/{pid}/merge`.

### Changed — kanban board 0.8.1 (2026-10-18)

A card's title now edits in place on the lead, ticket and deal boards (double-click
it, or F2; Enter saves, Escape cancels), replacing the "Edit" pseudo-field. A
drop into another swimlane is refused outright with the board's own "can't drop
here" cue (`allowLaneChange={false}`), and the search field has a visible
label. Not adopted: the compact field layout (needs CSS).

### Changed — Lily label packs (2026-10-18)

Adds `@lilydesignsystem/svelte-locale-translations` 0.1.0 (it was first added as `locale-translations`). Tables, boards, the
follow-up calendar and the campaign timeline now take their generic wording
(export, copy, search, undo and the announcements) from the pack for the
current language, through `src/lib/lily-labels.ts`; the app's own labels still
win where it sets one. The 11 strings I had written by hand for copy, undo and
search were removed from `i18n.svelte.ts`. `de-de` uses the `de-001` pack and
`zh-cn` uses `zh-001`. The packs other than English are machine drafts that no
native speaker has read. Vitest bundles the package (`vite.config.ts`),
because its `dist` imports without file extensions, which Node cannot load.

### Added — site-wide search, a language in any address (2026-10-18)

The header search now goes to `/search`, which looks in contacts, accounts,
leads, deals, tickets, campaigns and the knowledge base (every word must
appear, any order, ignoring case and accents) and lists hits by group. It
filters in the browser from the same reads the screens use, so masking and
access rules apply; a list that fails to load is reported and the rest still
show. Any page now opens under a language in the address: `/de-de/contacts`
shows the contacts in German, the page links keep the prefix, and choosing
another language rewrites the address (`src/hooks.ts` removes the prefix before
routing; `/<locale>/kanban` stays its own route). The prefix does not change
which pages need sign-in. The search box text and placeholder changed in all
eight locales (unreviewed by native speakers).

### Added — campaign timeline export, live tests (2026-10-18)

The campaign timeline exports CSV, TSV and Excel and has a Copy button. `pnpm
test:live` (`playwright.live.config.ts`, `tests/live/`) drives the boards and
the follow-up calendar through the UI against a running service on port 5160
and reads each change back from the service: a ticket rename, a deal amount, a
card moved within its column with Alt+arrow, and a follow-up rescheduled with
Alt+arrow. It creates records and leaves them, so use a development database.
A mouse drag of a ticket card above another in its column is covered too (the card's title is the drag handle, so the drag must start there; a drag from elsewhere on the card does nothing). Five live tests.

### Changed — Lily upgrade, TSV and copy (2026-10-18)

Calendar 0.6.0, data grid 0.10.0, gantt chart 0.7.0 and kanban board 0.7.0.
Tables, the boards and the follow-up calendar now export TSV as well as CSV and
Excel (CRM-R21, CRM-T56), and have a Copy button that puts the same rows on the
clipboard for pasting into a spreadsheet. New labels in all eight locales
(unreviewed by native speakers). On the boards, Ctrl/Cmd+Z takes back
a move or an in-place edit (Ctrl+Shift+Z redoes it) and an Undo button shows;
the follow-up calendar has a search field and tints weekends; the boards and
tables get Lily's type-ahead and result announcements. Not switched on: the
campaign timeline's weekends (its columns are weeks), holiday ranges (the app
holds no holiday data) and undo in the tables (they are not editable).

### Added — edit in place, stored order, swimlanes, reschedule, critical path (2026-10-17)

Needs the service's new endpoints (CRM-T55). On the deal board an amount and an
expected-close date edit in place (click, or F2); on the lead and ticket boards a
card can be renamed the same way. Cards keep the place they are dropped in, also
after a reload (Alt+Up/Down moves one from the keyboard). Each board has swimlanes
(deals by owner, leads by source, tickets by priority; lanes only group, so
dropping a card into another lane is refused), and Ctrl/Cmd+click or `x` selects
several cards to move together. On `/followups`, dragging an event to another day
(or Alt+arrow on it) reschedules the follow-up. Data tables have typed number and
date cells, optional "shown" totals, a pinned first column, and columns you can
drag or move from the keyboard (remembered per table). The campaign timeline now
works out the critical path (`src/lib/critical-path.ts`, 8 unit tests): the
campaign that ends last, with every other campaign's slack in days; the code also
handles dependencies of all four kinds with lags, though campaigns have none.
The tour's end-to-end tests now run one after another, because they share one
in-memory copy of the data. Also fixed: two demo leads had a status ("working")
that no board column showed.

### Changed — every board on the Lily kanban; a campaign timeline (2026-10-17)

The deal board, the lead board, the ticket board and `/<locale>/kanban` now share
one `Board` component on `@lilydesignsystem/svelte-kanban-board` 0.6.0, and the
SVAR Kanban and Gantt packages are removed. Cards move by drag or by the
keyboard-reachable menu; the move is saved, shown at once, and put back with the
reason if the service refuses it. The lead and ticket boards offer only the moves
the service's lifecycle allows, and a finished lead or ticket is locked. New:
search, collapsible columns, an empty-column message, and CSV and Excel export.
`/campaigns` gains a read-only timeline on `@lilydesignsystem/svelte-gantt-chart`:
a bar runs from creation to the last status change (to today while the campaign is
open). The service stores no planned send dates, so it shows what happened, not a
plan. The follow-ups calendar gains day and agenda views, week numbers, "+n more"
on crowded days, day numbers in the cells, a today outline that keeps events
readable, and CSV and Excel export; every data table gets CSV and Excel export.
The unused SVAR file-manager package is removed. New keys `kanban.*`, `timeline.*`, `cal.*` and `grid.export*` in all eight languages (unreviewed by
native speakers).

### Changed — Lily upgrade (2026-10-14)

`svelte-calendar` 0.3.0, `svelte-data-grid` 0.5.0, `svelte-headless` 0.5.0 and
`svelte-kanban-board` 0.3.0; all unit and end-to-end tests pass unchanged. The
kanban board now has subtitles, badges, flags, links, locked cards, async moves,
`canMove`, WIP limits, search and add-card, which covers what the SVAR boards
are used for; moving the three SVAR boards over is not done yet.

### Changed — follow-ups calendar on `@lilydesignsystem/svelte-calendar` 0.2.0 (2026-10-14)

`/followups` now uses the Lily `CalendarView` (week, four-week and month views,
keyboard navigation, a live announcement of each new period) in place of the
SVAR Calendar, which is removed from the dependencies. Weekday and day names
come from `Intl` in the UI language; the toolbar labels are new `cal.*` keys in
all eight languages (unreviewed by native speakers). The package ships no CSS,
so the layout is in `app.css`. The SVAR kanban boards and the deal board's
pipeline selector remain the open accessibility findings.

### Changed — better data tables, on data-grid 0.4.0 (2026-10-13)

`@lilydesignsystem/svelte-data-grid` is now 0.4.0. The shared `DataTable`
wrapper uses what it added:

- **Rows open their record.** Click a row, or press Enter on it, instead of
  ticking a radio button; the selection column is gone and the selected row is
  highlighted. Contact names are real links too.
- **Rich cells.** Status, priority and consent show as chips, a breach is a
  flagged label, numbers and amounts are right-aligned with tabular figures.
- **Better sorting.** Text sorts with the UI language's collation, and digit
  runs compare as numbers ("10" after "9"). Sort and column widths are
  remembered per table.
- **Row headers.** The first column is the row header for assistive technology.
- **Empty tables keep their headers** and say why, inside the grid.
- **Long lists page** at 25 rows, with the page announced to screen readers.
- The grid scrolls sideways on its own region on narrow screens.

Also fixed: the "Board" links on Tickets and Leads had invisible text (the Lily
theme's `.button` colours matched the background), and the breach marker no
longer relies on a pink that failed contrast. Every page that has a data table
now scans clean for WCAG A/AA; what remains in the tour scan is the SVAR
kanban boards, the follow-ups calendar and the deal board's pipeline selector.

### Added — `/<locale>/kanban` (2026-10-13)

`/en-001/kanban` (or any of the eight UI languages) shows the signed-in user's
deal board as a Lily kanban board (`@lilydesignsystem/svelte-kanban-board`): a
column per pipeline stage, a card per deal. A card moves by pointer drag or the
keyboard-reachable "Move to column" menu; the new stage is saved with the same
call the deal board uses, and a refused move is undone and explained. The
language in the address wins (`/de-de/kanban` is German and is remembered);
`/xx/kanban` is a 404; no session redirects to sign-in. It is in the main
navigation and the pages menu. Needed SvelteKit 3's route-matcher module
(`src/params.ts`, `files.params` in `vite.config.ts`). Only the kanban route is
locale-prefixed; the other routes are unchanged. The older SVAR boards (deals,
leads, tickets) are untouched.

### Changed — every data table is the Lily data grid (2026-10-13)

All 28 data tables now use `@lilydesignsystem/svelte-data-grid` through one
wrapper, `src/lib/components/DataTable.svelte` (sortable columns, a filter box
on lists of 8 or more rows, paging when asked, APG grid keyboard support, and
translated labels in all eight languages). The four SVAR grids (contacts,
accounts, leads, tickets) and their filter bars are gone, and so are the
`@svar-ui/svelte-grid` and `@svar-ui/svelte-filter` dependencies. The Lily grid
shows text only, so tables that had buttons or inputs in their rows (articles,
campaigns, break-glass review) now select a row and act in a panel below it,
as tickets and leads already did. The power–interest matrix on Partners stays a
plain table: it is a two-dimensional heat map, not a data table. The SVAR
Kanban boards and Calendar are unchanged. The contact page's timeline, deals and
tickets tables gained column headers.

### Changed — signed-in headline (2026-10-13)

The signed-in dashboard's headline is now "My Home Page" (translated in all
eight languages). Tests check that a signed-in header offers Sign out and no
Sign in.

### Changed — six dashboard tiles (2026-10-13)

The dashboard now shows six tiles: win rate, open deals, open tickets, breached
tickets (links to Tickets), overdue follow-ups (links to Follow-ups) and the
forecast. The two new ones come from data the dashboard's calls already carry,
plus one read of `/insights/followups`. Also fixed: `main` shrank to its content
width on every page (auto margins in the layout's flex column); it now fills the
page up to 1280 px, which is what lets the tiles sit in one row.

### Added — guided tour with fictitious data (2026-10-13)

Sign in as `example@example.com` (no email is sent) to explore every screen on
invented data: 12 contacts in 6 organisations, 12 deals, 7 leads, 4 campaigns,
8 tickets, 5 articles, the insight views, and break-glass. The BFF proxy
answers a demo session from `src/lib/server/demo.ts` and never forwards it to
the service. Writes (moving a deal, resolving a ticket, recording consent,
erasing a contact with the same refusals as the service) change an in-memory
copy that every demo visitor shares and that signing in to the tour again
resets. A banner marks the session. `CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR=off` disables it. Tests: a
unit test that every read in `crm.ts` has sample data, and end-to-end tests that
walk all 18 screens.

### Fixed — Sign out returned 403 (2026-10-13)

`Referrer-Policy: no-referrer` made Chrome send `Origin: null` on the plain
Sign out form, which SvelteKit's CSRF check refuses. The policy is now
`same-origin` (nothing is sent to other sites either way).

### Known — accessibility findings on data-filled screens

The tour screens, scanned with data for the first time, report WCAG A/AA
findings (colour contrast on boards and the follow-up list, an unnamed select
and buttons, ARIA attribute values in the grids). The scan in
`tests/e2e/tour.spec.ts` lists them as annotations without failing the build;
they belong to the manual audit (CRM-T48).

### Changed — Lily design system upgrade; pages and search pickers (2026-10-13)

`@lilydesignsystem` packages moved to their latest (picker-bar 0.3.0, themes
0.4.0, the theme, locale, text-size and share pickers 0.2.0, headless 0.4.0).
The header picker bar gains a **link picker** (home icon: the primary
navigation, or Dashboard and Accessibility when signed out) and a **search
picker** (a search for `ada` goes to `/contacts?ada`, which filters the contact
list by name, job title or status; `?q=ada` works too). New strings in all
eight languages (`nav.pages`, `search.*`). The upgraded theme CSS places popups
itself with anchor positioning, so the layout's own popup placement rules were
removed. New end-to-end test for both pickers.

### Added — accessibility statement (CRM-T45, 2026-10-10)

Public `/accessibility` page linked from the footer; it does not claim WCAG
compliance. Break-glass request and review pages, idle sign-out, security
headers and CSP landed earlier in the same release.

### Changed — PickerBar now uses Lily's default themes and text sizes, not app-specific lists

`spec/lily-design-system-svelte-with-picker-bar/index.md` calls for
"all Lily default themes (not any application-specific custom
themes)" and "all Lily default text sizes." Removed the hand-maintained
`THEMES` array (the same 45 slugs as Lily's own `DEFAULT_THEMES`, but
in a different order — `valentine`/`winter`/`wireframe` sat after the
UK/US government group instead of before it) and the `SIZES`/
`SIZE_LABELS` (a custom 4-step `small`/`medium`/`large`/`x-large`
scale — a real narrowing of Lily's 7-step scale) from
`src/routes/+layout.svelte`. `PickerBar` now gets no `themes`/`sizes`
prop at all, so it uses its own `DEFAULT_THEMES` (45, alphabetical,
UK/US government themes grouped at the end) and `DEFAULT_SIZES` (the
7-step `largest`…`smallest` scale) directly. Existing `storageKey`s
(`mxi.crm.theme`, `mxi.crm.text-size`) are unchanged.

`src/app.css`'s `[data-text-size]` rules rewritten for the new 7-step
scale (was 3 rules for `small`/`large`/`x-large`; `medium` unscaled —
now 6 rules for `smallest`/`smaller`/`small`/`large`/`larger`/`largest`;
`normal` unscaled).

### Changed — chrome consolidated onto Lily `PickerBar`; locale picker restored

The top-of-page chrome (theme, text-size, share pickers) previously
wired `ThemePicker`/`TextSizePicker`/`SharePicker` individually in
`+layout.svelte`. Replaced with the single Lily
`lily-design-system-svelte-picker-bar` component, which composes all
four pickers — theme, locale, text-size, share — as one row.

This restores a locale picker to the chrome (there was none before):
`PickerBar` bundles all four unconditionally with no way to omit one.
Wired with `applyDir={false}` and `onChange={(code) => i18n.set(code)}`,
since this app's own `i18n.svelte.ts` store already reflects `lang`/`dir`
onto `<html>`. Existing `storageKey`s (`mxi.crm.theme`,
`mxi.crm.text-size`) are preserved via `themeProps`/`textSizeProps` so
an operator's saved preference survives the change.

`SHARE_TARGETS` gained an `email` (`mailto:`) target and now orders
Email / LinkedIn / Reddit / Bluesky / Mastodon; the Mastodon target
now points at `mastodonshare.com` instead of `mastodon.social/share`
(a generic sharer rather than one specific instance).

New dependencies: `lily-design-system-svelte-locale-picker`,
`lily-design-system-svelte-picker-bar` (both `file:` deps on the
sibling Lily checkout, same pattern as the existing four).

Also added `en_US` ("English (United States)") to `src/lib/i18n.svelte.ts`'s
`LOCALES`/`LOCALE_LABELS`/`STRINGS` (a duplicate of `en`'s copy) and
taught `normaliseLocale` to match a region variant like `en_US`/`en-US`
exactly before falling back to primary-subtag stripping, so it no
longer silently collapses to `en`. `document.documentElement.lang` is
now set from `i18n.locale.replace("_", "-")` so `en_US` renders a valid
BCP 47 `lang="en-US"`, matching what `LocalePicker` itself writes.
`tests/unit/crm.test.ts` gained a test pinning `en_US`/`en-US`
normalisation; the existing locale-parity test already covers the new
`en_US` catalog entry since it loops over `LOCALES`.

### Fixed — `/verify` crashed with a raw 500 when the authentication service was unreachable (CRM-T24)

`src/routes/verify/+page.server.ts` called `await verifyMagicLink(fetch,
token)` with no `try`/`catch`. A network-level failure (the
authentication service unreachable, timed out, connection reset) makes
`fetch` throw rather than resolve — uncaught, that propagated out of
`load` and SvelteKit rendered its generic 500 error page instead of
this route's own friendly UI. The same bug class was found and fixed
first in `place-front-end-with-svelte` (T-26) and
`thing-front-end-with-svelte` (T-23); ported here: a `try`/`catch`
around the call, a new `"serviceUnavailable"` error variant, and its
message in `+page.svelte`. New `tests/unit/verify.test.ts` unit-tests
the `load` function directly (missing token / service unavailable /
invalid token), verified to fail with the `try`/`catch` reverted and
pass with it restored. See spec §13 CRM-T24.

### Fixed — the follow-ups calendar never showed an upcoming event (CRM-T28)

`@svar-ui/calendar-store` requires an all-day event's `end` to be
strictly after `start`, but `/followups`'s `+page.svelte` passed
`end: day` — the same `Date` object as `start` — so the SVAR Calendar
widget silently dropped every upcoming follow-up it was ever asked to
show. The existing test only asserted the calendar's wrapper was
visible, not that an event actually rendered inside it. The identical
bug was already found and fixed in worker-front-end's/person-front-end's
`/expiry` calendars and ppm-front-end's `/calendar`. Fixed by computing
the following calendar day as `end`; strengthened the test to assert
the calendar renders the event text, with the stubbed due date
computed relative to the actual test-run date. See `spec/tasks.md`
CRM-T28.

### Added — root sign-in gate (CRM-T26)

No `+layout.server.ts` existed anywhere under `src/routes`, so a
visitor with no session reached every page — the deal board, ticket
queue, executive dashboard, all of them — and only discovered they
were signed out once an API call silently failed through the BFF
proxy. Ported workforce-planning-management-front-end's identical
WPM-T38 fix (same underlying architecture): new root
`src/routes/+layout.server.ts` redirects to `/signin` (303) when
`locals.sessionId` is `null`, excluding `/signin`/`/verify`. `tests/e2e/smoke.spec.ts`
gained a `signIn()` helper (injects a fake `__Host-mxi_session` cookie
via Playwright) and a `"sign-in gate (CRM-T26)"` describe; all 12
pre-existing tests moved under a `"signed-in smoke coverage"` describe
whose `beforeEach` now signs in first, verified green (15 Playwright +
5 vitest tests pass). See `../spec/tasks.md` CRM-T26.

### Added — engagement + partners areas (CRM-T20, 2026-07-20)

- `/engagement` (cadence aging, workload with recorded sentiment,
  member health with the silent list) and `/partners` (stakeholder
  register + power–interest grid, partnership register, membership
  renewals). The deal board gains a pipeline selector + the honest
  funnel strip; follow-ups gains a kind filter; DPO gains
  consent-by-account. Nine client functions with path pins; three new
  Playwright specs + extended stubs.

### Added — boards + insight areas (CRM-T19, 2026-07-20)

- `/leads/board` and `/tickets/board` (SVAR Kanban; drag = the
  existing status transitions, SLA/score badges), `/followups`
  (overdue aging + SVAR Calendar), `/executive` (period pack +
  stale deals + hygiene findings + forecast trend), `/dpo` (consent
  coverage + sources + duplicate hygiene). `leadStatus` + seven
  insight client functions with path pins; nav + keys in 13 locales;
  five stubbed Playwright specs.

### Added

- 2026-07-19 — SVAR strong fit: the **/deals** board upgrades from custom CSS columns to the SVAR
  Kanban: columns are the pipeline's stage rows (probability
  labelled), drag = the stage-move API (a lost target carries a
  reason), and the forecast strip still re-reads the derived number
  after every move.

- 2026-07-19 — SVAR component seams: **@svar-ui/svelte-calendar**,
  **@svar-ui/svelte-kanban**, **@svar-ui/svelte-gantt**, and
  **@svar-ui/svelte-filemanager** are installed (no routes yet —
  candidate features are catalogued per project; see the roadmap).

- 2026-07-19 — SVAR DataGrid + Filter: SVAR index routes: **/contacts** and **/leads** and **/tickets**
  upgrade from plain tables to the SVAR DataGrid with FilterBars
  (the lead score breakdown and ticket status actions move to a
  selection panel under each grid; the breach banner keeps its
  testid), and a new **/accounts** index route (name / tier /
  industry) joins the nav.

- 2026-07-19 — Lily Design System: the Lily Design System lands in the chrome: the hand-rolled
  locale `<select>` is replaced by **LocaleSelect** (wired to the
  i18n store; `applyDir` off), a **ThemeSelect** offers the full
  45-theme catalogue (stylesheets via the `static/assets/themes`
  symlink; choice persisted to `mxi.crm.theme`), and the **Lily
  headless** component library is a dependency.

- 2026-07-18 — CRM-T17/T18 implementation round: SvelteKit 2 +
  Svelte 5 runes SPA with same-origin BFF proxy, 13-locale i18n
  (45 keys, parity-tested, RTL ar/ur), typed API client + honest
  `money()`, and the module views (KPI dashboard, contacts +
  consent + timeline, lead queue + score breakdown, deal board +
  forecast, campaigns + funnel/ROI, tickets + breach flags, KB).
  svelte-check clean; 5 vitest + 4 Playwright tests green.

- 2026-07-18 — CRM-T0 specification round: cross-cutting spec
  (`../spec/`) and this edition's doc scaffold. No code yet; this
  edition is CRM-T17/T18 in the queue.
