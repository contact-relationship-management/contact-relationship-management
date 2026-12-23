// The line-coverage floors (CRM-T424), read by `vite.config.ts` and checked by
// `tests/unit/coverage-floor.test.ts`. They are a ratchet: raise a floor, or add a file, when tests
// are added; never lower one to get a run to pass.

/**
 * The whole of `src`, the files no unit test loads included. Measured on 2026-12-22: 55.94%
 * (3,942 of 7,046 lines); 53 files had no line run. Most of those are pages, which the browser
 * suites open and this figure does not count.
 */
export const OVERALL = 55;

/** Files that met 99% on that day, each held to it on its own. */
export const COVERED = [
  "src/env.ts",
  "src/hooks.server.ts",
  "src/lib/api/client.ts",
  "src/lib/api/crm.ts",
  "src/lib/components/DataTable.svelte",
  "src/lib/components/LinksPanel.svelte",
  "src/lib/config.ts",
  "src/lib/critical-path.ts",
  "src/lib/errors.ts",
  "src/lib/format.ts",
  "src/lib/idle.ts",
  "src/lib/import-columns.ts",
  "src/lib/inbox.svelte.ts",
  "src/lib/intent.ts",
  "src/lib/kept-choice.ts",
  "src/lib/lily-labels.ts",
  "src/lib/locale-format.ts",
  "src/lib/money.ts",
  "src/lib/privacy.ts",
  "src/lib/reader-calendar.ts",
  "src/lib/resource.svelte.ts",
  "src/lib/search.ts",
  "src/lib/server/api-url.ts",
  "src/lib/server/auth.ts",
  "src/lib/server/config.ts",
  "src/lib/server/demo-config.ts",
  "src/lib/server/demo.ts",
  "src/lib/server/headers.ts",
  "src/lib/server/session.ts",
  "src/lib/theme.ts",
  "src/lib/views.ts",
  "src/params.ts",
  "src/routes/+layout.server.ts",
  "src/routes/api/proxy/[...path]/+server.ts",
  "src/routes/signin/sso/+server.ts",
  "src/routes/verify/+page.server.ts",
  "src/routes/verify/+page.svelte",
];

/** Files just short of 99% that day, each held to what it had. */
export const NEARLY: Record<string, number> = {
  "src/lib/i18n.svelte.ts": 98,
  "src/lib/components/Board.svelte": 97,
};

/** A path as a glob that matches only itself: `[pid]` in a route is not a set of characters. */
export const exactly = (path: string) => path.replace(/[\\[\]()]/g, "\\$&");

export const thresholds = {
  lines: OVERALL,
  ...Object.fromEntries(
    COVERED.map((path) => [exactly(path), { lines: 99 }] as const),
  ),
  ...Object.fromEntries(
    Object.entries(NEARLY).map(
      ([path, lines]) => [exactly(path), { lines }] as const,
    ),
  ),
};
