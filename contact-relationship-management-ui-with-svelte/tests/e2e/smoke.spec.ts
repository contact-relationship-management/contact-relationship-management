// Playwright smoke over a page.route-stubbed API (family pattern):
// the stubs mirror the service contract; any unstubbed /api/proxy
// call 404s loudly, so contract drift fails the suite.

import { readFile } from "node:fs/promises";
import { expect, test, type Page, type Route } from "@playwright/test";

/**
 * Every page but / (the splash), /signin and /verify is gated on a session (CRM-T26),
 * so the smoke suite injects a fake `__Host-mxi_session` cookie
 * directly into the browser context before each test — the server
 * only checks the cookie's *presence*, never its validity
 * (`locals.sessionId` is set straight from `cookies.get`), so a
 * fabricated value is enough to pass the gate without a real
 * authentication-service round trip.
 */
async function signIn(page: Page) {
  await page.context().addCookies([
    {
      name: "__Host-mxi_session",
      value: "smoke-test-session",
      domain: "localhost",
      path: "/",
      httpOnly: true,
      secure: true,
      sameSite: "Lax",
    },
  ]);
}

const STAGES = [
  {
    pid: "s1",
    name: "Qualification",
    position: 0,
    probability_percent: 10,
    is_won: false,
    is_lost: false,
  },
  {
    pid: "s2",
    name: "Proposal",
    position: 1,
    probability_percent: 50,
    is_won: false,
    is_lost: false,
  },
  {
    pid: "s3",
    name: "Won",
    position: 2,
    probability_percent: 100,
    is_won: true,
    is_lost: false,
  },
];

const DEAL = {
  pid: "d1",
  name: "Big Deal",
  pipeline_pid: "p1",
  stage_pid: "s2",
  amount_minor: 5000000,
  currency: "GBP",
  won: false,
  closed_at: null,
};

/**
 * Choose a locale from the Lily locale picker.
 *
 * Three things make this more than a `selectOption`:
 *
 * 1. The picker renders a button plus a `ul` listbox, not a `<select>`.
 * 2. The theme picker on the same page also renders
 *    `li[role="option"]`, so the list has to be scoped — unscoped, the
 *    selector matches 58 elements here.
 * 3. The listbox is **still expanded after a pointer selection**
 *    (verified in a browser against Lily as of 2026-07-31), so
 *    clicking the button unconditionally would close it rather than
 *    open it. Open only when collapsed, which is correct either way.
 */
async function chooseLocale(page: Page, label: string) {
  const button = page.locator("header.topbar .locale-picker-button");
  const list = page.locator("ul.locale-picker-list");
  if ((await button.getAttribute("aria-expanded")) !== "true") {
    await button.click();
  }
  await expect(list).toBeVisible();
  await list
    .locator('li[role="option"]')
    .filter({ hasText: label })
    .first()
    .click();
}

test.describe("sign-in gate (CRM-T26)", () => {
  // These tests run with NO session cookie — the opposite of every
  // other test in this file — so they get their own describe block
  // rather than relying on the shared beforeEach below.
  test("a signed-out visitor is redirected from a protected page to /signin", async ({
    page,
  }) => {
    await page.goto("/deals");
    await expect(page).toHaveURL(/\/signin$/);
  });

  test("a signed-out visitor sees the splash page at /, with a sign-in link and no dashboard", async ({
    page,
  }) => {
    await page.goto("/");
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    await expect(page.getByTestId("tile-winrate")).toHaveCount(0);
    await expect(
      page.locator("header.topbar").getByRole("link", { name: "Sign in" }),
    ).toHaveAttribute("href", "/signin");
  });

  test("/signin itself stays reachable with no session", async ({ page }) => {
    const response = await page.goto("/signin");
    expect(response?.status()).toBe(200);
    await expect(page).toHaveURL(/\/signin$/);
  });

  test("a sign-in link waits for a press, and says so when it does not work", async ({
    page,
  }) => {
    await page.goto("/verify?token=not-a-token");
    await expect(page.getByRole("alert")).toHaveCount(0);
    const form = page.getByTestId("verify-form");
    await form.getByRole("button", { name: "Sign in" }).click();
    // No authentication service knows this token, or none is running.
    await expect(page.getByRole("alert")).toBeVisible();
    await expect(page).toHaveURL(/\/verify/);
  });

  test("the help centre is open to a signed-out visitor, who reads an article and says it helped", async ({
    page,
  }) => {
    const article = {
      pid: "00000000-0000-0000-0000-0000000000a1",
      title: "Reset your password",
      snippet: "Open Settings, then Security.",
      keywords: null,
      version: 1,
      updated_at: "2026-10-26T09:00:00Z",
    };
    let vote: unknown = null;
    await page.route("**/api/proxy/kb/articles**", (route) => {
      const url = route.request().url();
      if (route.request().method() === "POST") {
        vote = route.request().postDataJSON();
        return route.fulfill({ status: 202, json: { status: "received" } });
      }
      return route.fulfill({
        json: url.includes(article.pid)
          ? { ...article, body: "<b>Open</b> Settings, then Security." }
          : [article],
      });
    });
    await page.goto("/help");
    await expect(page).toHaveURL(/\/help$/);
    await page.getByTestId("help-result").getByRole("link").click();
    // The text is shown as text, never as markup.
    await expect(page.getByTestId("help-article")).toContainText(
      "<b>Open</b> Settings",
    );
    await expect(page.getByTestId("help-article").locator("b")).toHaveCount(0);
    await page.getByTestId("help-yes").click();
    await expect(page.getByTestId("help-thanks")).toBeVisible();
    expect(vote).toEqual({ helpful: true });
  });
});

// Every test below exercises a gated page, so it needs a session
// already present.
test.describe("signed-in smoke coverage", () => {
  test.beforeEach(async ({ page }) => {
    await signIn(page);
    await page.route("**/api/proxy/**", (route) =>
      route.fulfill({
        status: 404,
        body: "unstubbed: " + route.request().url(),
      }),
    );
    await page.route("**/api/proxy/dashboards/sales", (route) =>
      route.fulfill({
        json: {
          win_rate: { numerator: 2, denominator: 4, value: 0.5 },
          open_deals: 8,
          pipeline_by_stage: {},
        },
      }),
    );
    await page.route("**/api/proxy/dashboards/sla", (route) =>
      route.fulfill({
        json: {
          open_tickets: 3,
          by_priority: [{ priority: "normal", open: 3, breached: 1 }],
        },
      }),
    );
    await page.route("**/api/proxy/forecast", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-18T12:00:00Z",
          open_deals: 8,
          totals_minor: { GBP: 4887500 },
        },
      }),
    );
    await page.route("**/api/proxy/insights/followups", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-18T12:00:00Z",
          note: "",
          overdue: [
            {
              pid: "f1",
              kind: "task",
              summary: "a",
              subject_kind: "contact",
              subject_pid: "c1",
              actor_ref: null,
              due_on: "2026-07-10",
              overdue_days: 8,
            },
            {
              pid: "f2",
              kind: "task",
              summary: "b",
              subject_kind: "contact",
              subject_pid: "c1",
              actor_ref: null,
              due_on: "2026-07-12",
              overdue_days: 6,
            },
          ],
          upcoming_30d: [],
          open_by_recorder: {},
        },
      }),
    );
  });

  test("dashboard renders honest KPIs from the stubbed API", async ({
    page,
  }) => {
    await page.goto("/");
    await expect(
      page.getByRole("heading", { level: 1, name: "My Home Page" }),
    ).toBeVisible();
    // Signed in: the header offers Sign out and no Sign in.
    const header = page.getByRole("banner");
    await expect(
      header.getByRole("button", { name: "Sign out" }),
    ).toBeVisible();
    await expect(header.getByText("Sign in", { exact: true })).toHaveCount(0);
    await expect(page.getByTestId("tile-winrate")).toContainText("50% (2/4)");
    await expect(page.getByTestId("tile-deals")).toContainText("8");
    await expect(page.getByTestId("tile-tickets")).toContainText("3");
    await expect(page.getByTestId("tile-forecast")).toContainText("£48,875.00");
    await expect(page.getByTestId("tile-breached")).toContainText("1");
    await expect(page.getByTestId("tile-overdue")).toContainText("2");
    await expect(page.locator(".tiles .tile")).toHaveCount(6);
  });

  test("a drop onto a won deal closes without repositioning", async ({
    page,
  }) => {
    let closed = false;
    const positions: string[] = [];
    await page.route("**/api/proxy/pipelines", (route) =>
      route.fulfill({
        json: [{ pipeline: { pid: "p1", name: "Sales" }, stages: STAGES }],
      }),
    );
    await page.route("**/api/proxy/deals?pipeline=p1", (route) =>
      route.fulfill({
        json: [
          {
            ...DEAL,
            ...(closed
              ? {
                  stage_pid: "s3",
                  won: true,
                  closed_at: "2026-01-01T00:00:00Z",
                  name: "Newly won",
                }
              : {}),
          },
          {
            ...DEAL,
            pid: "d2",
            stage_pid: "s3",
            name: "Already won",
            won: true,
            closed_at: "2026-01-01T00:00:00Z",
          },
        ],
      }),
    );
    await page.route("**/api/proxy/deals/d1/stage", (route) => {
      closed = route.request().postDataJSON().stage_pid === "s3";
      return route.fulfill({ json: {} });
    });
    await page.route("**/api/proxy/deals/d1/position", (route) => {
      positions.push(route.request().url());
      return route.fulfill({ status: 422, json: {} });
    });
    await page.goto("/en-001/kanban");
    const cell = (name: RegExp) => page.getByRole("gridcell", { name });
    await cell(/Big Deal/)
      .locator(".kanban-board-card-title")
      .dragTo(cell(/Already won/));
    await expect(cell(/Newly won/)).toBeVisible();
    await expect(page.getByTestId("action-error")).toHaveCount(0);
    expect(positions).toEqual([]);
  });

  test("deal board renders stage columns and the forecast strip", async ({
    page,
  }) => {
    await page.route("**/api/proxy/pipelines", (route) =>
      route.fulfill({
        json: [
          { pipeline: { pid: "p1", name: "New Business" }, stages: STAGES },
        ],
      }),
    );
    await page.route("**/api/proxy/insights/funnel**", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          pipeline: { pid: "p1", name: "New Business" },
          derivation: "entered from recorded to_stage audits",
          stages: [
            {
              stage: "Qualification",
              position: 0,
              is_won: false,
              is_lost: false,
              entered: 4,
              conversion_from_previous: null,
            },
            {
              stage: "Proposal",
              position: 1,
              is_won: false,
              is_lost: false,
              entered: 2,
              conversion_from_previous: {
                numerator: 2,
                denominator: 4,
                value: 0.5,
              },
            },
          ],
        },
      }),
    );
    await page.route("**/api/proxy/deals?pipeline=p1", (route) =>
      route.fulfill({
        json: [
          DEAL,
          ...["9007199254740993", "9007199254740992"].map((value) => ({
            ...DEAL,
            pid: value,
            name: value,
            amount_minor_text: value,
            amount_minor: Number(value),
          })),
        ],
      }),
    );
    await page.route("**/api/proxy/views?kind=deal", (route) =>
      route.fulfill({
        json: [
          {
            pid: "largest",
            kind: "deal",
            name: "Largest",
            mine: true,
            shared: false,
            filter: {},
            columns: ["name", "amount_minor"],
            sort: { field: "amount_minor", direction: "desc" },
          },
        ],
      }),
    );
    await page.goto("/deals");
    const board = page.getByTestId("deal-board");
    await expect(board).toContainText("Qualification");
    await expect(board).toContainText("Proposal");
    await expect(board).toContainText("Big Deal");
    await expect(board).toContainText("£50,000.00");
    const list = page.getByTestId("deal-list");
    await expect(list).toContainText("90,071,992,547,409.92");
    await expect(list).toContainText("90,071,992,547,409.93");
    const header = list.getByRole("columnheader", { name: "Amount" });
    await header.getByRole("button").click();
    await expect(header).toHaveAttribute("aria-sort", "ascending");
    const rows = list.locator("tbody tr");
    await expect(rows.nth(1)).toContainText("90,071,992,547,409.92");
    await expect(rows.nth(2)).toContainText("90,071,992,547,409.93");
    const download = page.waitForEvent("download");
    await list.getByRole("button", { name: "CSV", exact: true }).click();
    const file = await download;
    expect(file.suggestedFilename()).toBe("deal-list.csv");
    const csv = await readFile(await file.path(), "utf8");
    expect(csv).toContain("90071992547409.92");
    expect(csv).toContain("90071992547409.93");
    // A selected view supplies its own order. Back on the full list the old sort is intact.
    await page.getByTestId("view-select").selectOption("largest");
    await expect(rows.first()).toContainText("90,071,992,547,409.93");
    await expect(rows.nth(1)).toContainText("90,071,992,547,409.92");
    await page.getByTestId("view-select").selectOption("");
    await expect(header).toHaveAttribute("aria-sort", "ascending");
    await expect(rows.first()).toContainText("Big Deal");
    const forecast = page.getByTestId("forecast");
    await expect(forecast).toContainText("£48,875.00");
    await page.route("**/api/proxy/forecast?convert_to=EUR", (route) =>
      route.fulfill({ json: { totals_minor: null, converted_minor: null } }),
    );
    await page.getByTestId("forecast-convert").fill("EUR");
    await expect(forecast).toContainText("Hidden");
    await expect(forecast).not.toContainText("£48,875.00");
    await page.route("**/api/proxy/forecast?convert_to=USD", (route) =>
      route.fulfill({ status: 500, json: {} }),
    );
    await page.getByTestId("forecast-convert").fill("USD");
    await expect(forecast.getByRole("alert")).toBeVisible();
  });

  test("lead queue expands the score breakdown", async ({ page }) => {
    const lead = {
      pid: "l1",
      source: "referral",
      display_name: "Hot Prospect",
      email: null,
      score: 45,
      status: "contacted",
    };
    await page.route("**/api/proxy/leads", (route) =>
      route.fulfill({ json: [lead] }),
    );
    await page.route("**/api/proxy/leads/l1", (route) =>
      route.fulfill({
        json: {
          lead,
          score: {
            score: 45,
            label: "warm",
            rules: [
              { rule: "source_referral", points: 20 },
              { rule: "known_contact", points: 15 },
              { rule: "corporate_domain", points: 10 },
            ],
          },
        },
      }),
    );
    await page.goto("/leads");
    await expect(page.getByTestId("lead-queue")).toContainText("Hot Prospect");
    await page.getByRole("button", { name: "Score breakdown" }).click();
    const breakdown = page.getByTestId("breakdown");
    await expect(breakdown).toContainText("45 · warm");
    await expect(breakdown).toContainText("source_referral: 20");
  });

  test("ticket queue flags breaches; locale switch retranslates + flips RTL", async ({
    page,
  }) => {
    await page.route("**/api/proxy/tickets", (route) =>
      route.fulfill({
        json: [
          {
            pid: "t1",
            title: "Login broken",
            priority: "urgent",
            status: "open",
            first_response_due_at: "2026-07-18T10:00:00Z",
            live_first_response_breached: true,
            live_resolution_breached: false,
          },
        ],
      }),
    );
    await page.goto("/tickets");
    await expect(page.getByTestId("breached")).toBeVisible();
    await page.getByRole("button", { name: "Toggle navigation" }).click();
    await expect(page.locator("nav.primary-nav")).toContainText("Tickets");
    await chooseLocale(page, "Español");
    await expect(page.locator("nav.primary-nav")).toContainText("Contactos");
    await chooseLocale(page, "العربية");
    await expect(page.locator("html")).toHaveAttribute("dir", "rtl");
  });

  test("a submitted handover can finish while another ticket has a draft", async ({
    page,
  }) => {
    const tickets = [
      { pid: "t1", title: "Licence seats", priority: "normal", status: "open" },
      { pid: "t2", title: "Route export", priority: "normal", status: "open" },
    ];
    await page.route("**/api/proxy/tickets", (route) =>
      route.fulfill({ json: tickets }),
    );
    const submitted = Promise.withResolvers<Route>();
    await page.route("**/api/proxy/tickets/t1/assign", (route) =>
      submitted.resolve(route),
    );
    await page.goto("/tickets");
    const queue = page.getByTestId("ticket-queue");
    const start = page.getByTestId("ticket-handover");
    const confirm = page.getByTestId("ticket-handover-confirm");
    const reason = page.getByTestId("ticket-handover-reason");
    await queue.getByRole("row", { name: /Licence seats/ }).click();
    await start.click();
    await reason.fill("First ticket handover");
    await confirm.click();
    const pending = await submitted.promise;
    expect(pending.request().postDataJSON()).toEqual({
      assignee_ref: null,
      reason: "First ticket handover",
    });
    await queue.getByRole("row", { name: /Route export/ }).click();
    await start.click();
    await reason.fill("Second ticket draft");
    await expect(confirm).toBeEnabled();
    const refresh = page.waitForResponse("**/api/proxy/tickets");
    await pending.fulfill({ json: { pid: "t1" } });
    await refresh;
    await expect(reason).toHaveValue("Second ticket draft");
    await expect(confirm).toBeEnabled();
  });

  test("lead board renders columns with scored cards", async ({ page }) => {
    await page.route("**/api/proxy/leads", (route) =>
      route.fulfill({
        json: [
          {
            pid: "l1",
            source: "web form",
            display_name: "Alix Chen",
            email: null,
            score: 42,
            status: "new",
          },
          {
            pid: "l2",
            source: "referral",
            display_name: "Sam Ortiz",
            email: null,
            score: 65,
            status: "qualified",
          },
        ],
      }),
    );
    await page.goto("/leads/board");
    await expect(
      page.getByTestId("lead-board").getByText("Alix Chen"),
    ).toBeVisible();
    await expect(
      page.getByTestId("lead-board").getByText("referral · score 65"),
    ).toBeVisible();
  });

  test("ticket board renders columns with SLA badges", async ({ page }) => {
    await page.route("**/api/proxy/tickets", (route) =>
      route.fulfill({
        json: [
          {
            pid: "t1",
            title: "Login broken",
            priority: "high",
            status: "open",
            first_response_due_at: null,
            live_first_response_breached: true,
          },
        ],
      }),
    );
    await page.goto("/tickets/board");
    await expect(
      page.getByTestId("ticket-board").getByText("Login broken"),
    ).toBeVisible();
    await expect(
      page.getByTestId("ticket-board").getByText("high · SLA breached"),
    ).toBeVisible();
  });

  test("a ticket title read masked is not renamed on the board (CRM-T321)", async ({
    page,
  }) => {
    await page.route("**/api/proxy/tickets", (route) =>
      route.fulfill({
        json: [
          {
            pid: "t1",
            title: "•••",
            priority: "high",
            status: "open",
            first_response_due_at: null,
          },
        ],
      }),
    );
    let edits = 0;
    await page.route("**/api/proxy/tickets/t1", (route) => {
      edits += 1;
      return route.fulfill({ json: {} });
    });
    await page.goto("/tickets/board");
    const board = page.getByTestId("ticket-board");
    await board.locator(".kanban-board-card-title").first().dblclick();
    const box = board.getByRole("textbox").first();
    await box.fill("Overwritten");
    await box.press("Enter");
    await expect(page.getByTestId("action-error")).toContainText(
      "This title is hidden from you",
    );
    expect(edits, "nothing was sent").toBe(0);
  });

  test("follow-ups page renders overdue aging and the calendar", async ({
    page,
  }) => {
    // The calendar always opens on today's month, so the stubbed
    // upcoming follow-up's due date is computed relative to the
    // actual test-run date — a fixed date would eventually scroll
    // outside the widget's default view.
    const today = new Date();
    const dueInThisMonth = new Date(today.getFullYear(), today.getMonth(), 18)
      .toISOString()
      .slice(0, 10);
    await page.route("**/api/proxy/insights/followups", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          note: "actor_ref is the recording actor",
          overdue: [
            {
              pid: "a1",
              kind: "call",
              summary: "Chase the proposal",
              subject_kind: "deal",
              subject_pid: "d1",
              actor_ref: "person:x",
              due_on: "2026-07-01",
              overdue_days: 19,
            },
          ],
          upcoming_30d: [
            {
              pid: "a2",
              kind: "meeting",
              summary: "QBR",
              subject_kind: "account",
              subject_pid: "ac1",
              actor_ref: null,
              due_on: dueInThisMonth,
              overdue_days: null,
            },
          ],
          open_by_recorder: { "person:x": 1, unattributed: 1 },
        },
      }),
    );
    await page.goto("/followups");
    await expect(
      page.getByTestId("followups-overdue").getByText("Chase the proposal"),
    ).toBeVisible();
    await expect(
      page.getByTestId("followups-overdue").getByText("19"),
    ).toBeVisible();
    const calendar = page.getByTestId("followups-calendar");
    await expect(calendar).toBeVisible();
    // Pins the widget actually rendering the event, not just its wrapper.
    await expect(
      calendar.getByText("meeting: QBR", { exact: false }),
    ).toBeVisible();
  });

  test("executive area renders the pack, hygiene findings, and trends", async ({
    page,
  }) => {
    await page.route("**/api/proxy/insights/executive", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          window: { from: "2026-06-20T00:00:00Z", to: "2026-07-20T00:00:00Z" },
          deals_won: 3,
          deals_lost: 1,
          won_value_by_currency_minor: { GBP: 750000 },
          lost_reasons: { price: 1 },
          new_leads: 12,
          tickets_opened: 5,
          tickets_resolved: 4,
          campaigns_started: 1,
          activities_logged: 40,
          consent_withdrawals: 2,
          note: "per-currency won value is never merged",
        },
      }),
    );
    await page.route("**/api/proxy/insights/stale-deals", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          derivation: "stage entry = newest deal_stage_changed audit",
          threshold_days: 14,
          open_deals: 2,
          stale_deals: 1,
          deals: [
            {
              pid: "d9",
              name: "Sleepy deal",
              stage: "Proposal",
              owner_ref: null,
              amount_minor: 100000,
              currency: "GBP",
              days_in_stage: 30,
              stale: true,
            },
          ],
        },
      }),
    );
    await page.route("**/api/proxy/insights/pipeline-hygiene", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          threshold_days: 14,
          findings: [
            {
              rule: "open_deal_without_amount",
              detail: "an open deal carries no amount (forecast blind spot)",
            },
          ],
        },
      }),
    );
    await page.route("**/api/proxy/insights/forecast-trends", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          note: "stored snapshots only; no interpolated history",
          series: [{ taken_on: "2026-07-19", totals: { GBP: 4887500 } }],
        },
      }),
    );
    await page.route("**/api/proxy/insights/sla-attainment", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          derivation: "a deadline counts when it falls in the window",
          window: { from: "2026-06-20T00:00:00Z", to: "2026-07-20T00:00:00Z" },
          first_response: {
            met: 3,
            missed: 1,
            undecided: 1,
            attained: { numerator: 3, denominator: 4, value: 0.75 },
          },
          resolution: {
            met: 0,
            missed: 0,
            undecided: 0,
            attained: { numerator: 0, denominator: 0, value: null },
          },
          deadlines: [
            {
              pid: "t1",
              title: "Printer offline",
              priority: "high",
              status: "open",
              measure: "first_response",
              due_at: "2026-07-10T12:00:00Z",
              outcome: "missed",
            },
          ],
        },
      }),
    );
    await page.goto("/executive");
    await expect(
      page.getByTestId("exec-won-value").getByText("£7,500.00"),
    ).toBeVisible();
    // Attainment: a share where something was decided, none where nothing was (CRM-T315).
    const attainment = page.getByTestId("exec-attainment");
    await expect(attainment).toContainText("75%");
    await expect(attainment).toContainText("None decided");
    await expect(attainment).toContainText("3 of 4 decided; 1 not yet decided");
    await expect(
      page.getByTestId("exec-deadlines").getByText("Printer offline"),
    ).toBeVisible();
    await expect(page.getByTestId("exec-deadlines")).toContainText("Missed");
    await expect(
      page.getByTestId("exec-stale").getByText("Sleepy deal"),
    ).toBeVisible();
    await expect(
      page.getByTestId("exec-hygiene").getByText("open_deal_without_amount"),
    ).toBeVisible();
    await expect(
      page.getByTestId("exec-trends").getByText("£48,875.00"),
    ).toBeVisible();
  });

  test("dpo area renders coverage, sources, and duplicate hygiene", async ({
    page,
  }) => {
    await page.route("**/api/proxy/insights/consent-by-account", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          window_days: 30,
          note: "coverage counts verbatim",
          accounts: [
            {
              pid: "ac1",
              display_name: "Meridian University",
              consent_coverage: { granted: 3 },
              withdrawals_in_window: 1,
            },
          ],
        },
      }),
    );
    await page.route("**/api/proxy/insights/dpo", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          note: "identity dedup stays upstream in the person service",
          contacts: 3,
          consent_coverage: { granted: 2, withdrawn: 1 },
          window_days: 30,
          withdrawals_in_window: 1,
          consent_events_by_source: { "web form": 2, "email link": 1 },
          duplicate_person_refs: [
            {
              person_ref: "person:abc",
              contacts: [
                { pid: "c1", display_name: "Row One" },
                { pid: "c2", display_name: "Row Two" },
              ],
            },
          ],
        },
      }),
    );
    await page.goto("/dpo");
    await expect(
      page.getByTestId("dpo-tiles").getByText("consent: granted"),
    ).toBeVisible();
    await expect(
      page.getByTestId("dpo-sources").getByText("web form"),
    ).toBeVisible();
    await expect(
      page.getByTestId("dpo-duplicates").getByText("person:abc"),
    ).toBeVisible();
  });

  test("deal board funnel strip shows honest conversion ratios", async ({
    page,
  }) => {
    await page.route("**/api/proxy/pipelines", (route) =>
      route.fulfill({
        json: [
          { pipeline: { pid: "p1", name: "New Business" }, stages: STAGES },
        ],
      }),
    );
    await page.route("**/api/proxy/deals**", (route) =>
      route.fulfill({ json: [DEAL] }),
    );
    await page.route("**/api/proxy/insights/funnel**", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          pipeline: { pid: "p1", name: "New Business" },
          derivation: "entered from recorded to_stage audits",
          stages: [
            {
              stage: "Qualification",
              position: 0,
              is_won: false,
              is_lost: false,
              entered: 4,
              conversion_from_previous: null,
            },
            {
              stage: "Proposal",
              position: 1,
              is_won: false,
              is_lost: false,
              entered: 2,
              conversion_from_previous: {
                numerator: 2,
                denominator: 4,
                value: 0.5,
              },
            },
          ],
        },
      }),
    );
    await page.goto("/deals");
    await expect(page.getByTestId("pipeline-select")).toBeVisible();
    await expect(
      page.getByTestId("deal-funnel").getByText("50% (2/4)"),
    ).toBeVisible();
  });

  test("engagement area renders cadence, workload, and member health", async ({
    page,
  }) => {
    await page.route("**/api/proxy/insights/cadence**", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          derivation: "touch = a recorded activity",
          threshold_days: 30,
          untouched_contacts: [
            {
              pid: "c9",
              display_name: "Silent Sam",
              stakeholder_role: "regulator",
              days_since_touch: 44,
              has_next_touch: false,
            },
          ],
          untouched_accounts: [],
          contacts_without_next_touch: 5,
        },
      }),
    );
    await page.route("**/api/proxy/insights/engagement**", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          window_days: 90,
          touches: 12,
          per_recorder_month: { "person:x 2026-07": 12 },
          per_kind: { meeting: 7, call: 5 },
          sentiment: { positive: 4, unrecorded: 8 },
          note: "recorded declarations only",
        },
      }),
    );
    await page.route("**/api/proxy/insights/members**", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          derivation: "account touch includes its contacts' activities",
          threshold_days: 30,
          silent_accounts: 1,
          accounts: [
            {
              pid: "ac1",
              display_name: "Meridian University",
              tier: "standard",
              stakeholder_role: "partner",
              membership: {
                status: "active",
                joined_on: "2024-01-01",
                renewal_on: "2026-08-01",
              },
              contacts: 3,
              days_since_touch: 2,
              silent: false,
              open_followups: 1,
              open_tickets: 0,
            },
          ],
        },
      }),
    );
    await page.goto("/engagement");
    await expect(
      page.getByTestId("cadence-contacts").getByText("Silent Sam"),
    ).toBeVisible();
    await expect(
      page.getByTestId("workload-sentiment").getByText("unrecorded"),
    ).toBeVisible();
    await expect(
      page.getByTestId("member-health").getByText("Meridian University"),
    ).toBeVisible();
  });

  test("partners area renders the register, grid, partnerships, and renewals", async ({
    page,
  }) => {
    await page.route("**/api/proxy/insights/stakeholders", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          note: "declared, never inferred",
          by_role: {
            partner: [
              {
                pid: "c1",
                display_name: "Prof Reyes",
                marketing_consent: "granted",
                influence: 4,
                interest: 5,
                days_since_touch: 3,
              },
            ],
          },
          grid: { p4i5: 1 },
          stakeholders_without_grid_scores: 0,
          undeclared_contacts: 7,
          account_roles: [
            {
              pid: "ac1",
              display_name: "Meridian University",
              role: "partner",
            },
          ],
        },
      }),
    );
    await page.route("**/api/proxy/insights/partnerships", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          by_kind: { university: 1 },
          by_stage: { pilot: 1 },
          register: [
            {
              pid: "pn1",
              account_pid: "ac1",
              account: "Meridian University",
              kind: "university",
              stage: "pilot",
              summary: "Joint ML lab",
              started_on: null,
            },
          ],
        },
      }),
    );
    await page.route("**/api/proxy/insights/memberships**", (route) =>
      route.fulfill({
        json: {
          as_of: "2026-07-20T00:00:00Z",
          window_days: 90,
          memberships: 1,
          renewals_due: [
            {
              pid: "m1",
              account: "Meridian University",
              status: "active",
              joined_on: "2024-01-01",
              renewal_on: "2026-08-01",
            },
          ],
          lapsed: [],
        },
      }),
    );
    await page.goto("/partners");
    await expect(
      page.getByTestId("stakeholder-register").getByText("Prof Reyes"),
    ).toBeVisible();
    await expect(page.getByTestId("stakeholder-grid")).toBeVisible();
    await expect(
      page.getByTestId("partnership-register").getByText("Joint ML lab"),
    ).toBeVisible();
    await expect(
      page.getByTestId("membership-renewals").getByText("1 Aug 2026"),
    ).toBeVisible();
  });
});

test.describe("contact detail", () => {
  test.beforeEach(async ({ page }) => {
    await signIn(page);
    await page.route("**/api/proxy/**", (route) =>
      route.fulfill({
        status: 404,
        body: "unstubbed: " + route.request().url(),
      }),
    );
  });

  const CONTACT = {
    pid: "c1",
    display_name: "Ada Subject",
    job_title: "CTO",
    status: "active",
    marketing_consent: "granted",
  };
  const MATCH = {
    contact: {
      ...CONTACT,
      pid: "c2",
      display_name: "Ada S.",
      account_pid: null,
    },
    deterministic: true,
    probability: 1,
    verdict: "match",
    email_checked: false,
    fields: [{ field: "phone", outcome: "missing", similarity: 0, weight: 0 }],
  };

  async function stubContact(page: Page) {
    await page.route("**/api/proxy/contacts/c1", (route) =>
      route.fulfill({
        json: { contact: CONTACT, activities: [], deals: [], tickets: [] },
      }),
    );
    await page.route("**/api/proxy/contacts", (route) =>
      route.fulfill({ json: [] }),
    );
  }

  for (const hasMatch of [false, true]) {
    test(`a partial duplicate search shows its limit with ${hasMatch ? "one match" : "no matches"}`, async ({
      page,
    }) => {
      await stubContact(page);
      await page.route("**/api/proxy/contacts/c1/duplicates", (route) =>
        route.fulfill({
          json: {
            contact_pid: "c1",
            compared: hasMatch ? 1 : 0,
            truncated: true,
            duplicates: hasMatch ? [MATCH] : [],
          },
        }),
      );
      await page.goto("/contacts/c1");
      await expect(
        page.getByText("The search was limited.", { exact: false }),
      ).toBeVisible();
      await expect(page.getByTestId("duplicates-none")).toHaveCount(0);
      await expect(page.getByRole("link", { name: "Ada S." })).toHaveCount(
        hasMatch ? 1 : 0,
      );
      if (hasMatch) {
        const matchRow = page.getByTestId("duplicate");
        await expect(matchRow).toContainText("Same person record");
        await expect(matchRow).not.toContainText("Unavailable for comparison");
      }
    });
  }

  test("truncated contact sections show a notice only where the service capped the list (CRM-T393)", async ({
    page,
  }) => {
    const activities = Array.from({ length: 200 }, (_, i) => ({
      pid: `act-${i}`,
      subject_kind: "contact",
      subject_pid: "c1",
      kind: "note",
      summary: `Entry ${i}`,
      occurred_at: "2026-12-01T10:00:00Z",
      done: false,
    }));
    // The suite's beforeEach answers anything else with a 404, which the page tolerates.
    await page.route("**/api/proxy/contacts", (route) =>
      route.fulfill({ json: [] }),
    );
    await page.route("**/api/proxy/contacts/c1", (route) =>
      route.fulfill({
        json: {
          contact: CONTACT,
          activities,
          deals: [
            {
              pid: "d1",
              name: "Short Deal",
              pipeline_pid: "p1",
              stage_pid: "s1",
              amount_minor: 100,
              amount_minor_text: "100",
              currency: "USD",
              won: false,
              closed_at: null,
            },
          ],
          tickets: [],
          truncated: { activities: true, deals: false, tickets: false },
        },
      }),
    );
    await page.goto("/contacts/c1");
    await expect(page.getByTestId("activities-truncated")).toBeVisible();
    await expect(page.getByTestId("deals-truncated")).toHaveCount(0);
    await expect(page.getByTestId("tickets-truncated")).toHaveCount(0);
  });

  test("a failed duplicate search can be retried without losing a contact edit", async ({
    page,
  }) => {
    await stubContact(page);
    const retry = Promise.withResolvers<Route>();
    let searches = 0;
    await page.route("**/api/proxy/contacts/c1/duplicates", (route) => {
      searches++;
      if (searches === 1) {
        return route.fulfill({
          status: 503,
          json: { description: "internal diagnostic" },
        });
      }
      retry.resolve(route);
    });
    await page.goto("/contacts/c1");
    const error = page.getByTestId("duplicates-error");
    await expect(error).toContainText("The service could not be reached");
    await expect(error).not.toContainText("internal diagnostic");
    await expect(page.getByTestId("duplicates-none")).toHaveCount(0);
    await page.getByTestId("contact-edit").click();
    const draft = page.getByTestId("contact-form").getByRole("textbox").first();
    await draft.fill("Unsubmitted correction");
    await page.getByRole("button", { name: "Retry duplicate search" }).click();
    const pending = await retry.promise;
    await expect(page.getByTestId("duplicates-loading")).toBeVisible();
    await expect(error).toHaveCount(0);
    await pending.fulfill({
      json: {
        contact_pid: "c1",
        compared: 1,
        truncated: false,
        duplicates: [MATCH],
      },
    });
    await expect(page.getByTestId("duplicates")).toContainText("Ada S.");
    await expect(page.getByTestId("duplicates-loading")).toHaveCount(0);
    await expect(draft).toHaveValue("Unsubmitted correction");
    expect(searches).toBe(2);
  });

  test("the previous duplicate is cleared while the post-merge search refreshes", async ({
    page,
  }) => {
    await stubContact(page);
    const refresh = Promise.withResolvers<Route>();
    let merged = false;
    await page.route("**/api/proxy/contacts/c1/duplicates", (route) => {
      if (merged) return refresh.resolve(route);
      return route.fulfill({
        json: {
          contact_pid: "c1",
          compared: 1,
          truncated: false,
          duplicates: [MATCH],
        },
      });
    });
    await page.route("**/api/proxy/contacts/c2/merge", (route) => {
      const { dry_run } = route.request().postDataJSON();
      merged = !dry_run;
      return route.fulfill({
        json: {
          survivor_pid: "c1",
          merged_pid: "c2",
          dry_run,
          moved: {},
          dropped: {},
          filled: [],
          consent: {
            survivor: "granted",
            merged: "granted",
            result: "granted",
          },
        },
      });
    });
    await page.goto("/contacts/c1");
    await page.getByTestId("merge").click();
    await page.getByTestId("merge-reason").fill("Shared person record");
    await page.getByTestId("merge-confirm").click();
    const pending = await refresh.promise;
    await expect(page.getByTestId("duplicates-loading")).toBeVisible();
    await expect(page.getByTestId("merge")).toHaveCount(0);
    await expect(page.getByTestId("duplicates-none")).toHaveCount(0);
    await pending.fulfill({
      json: {
        contact_pid: "c1",
        compared: 0,
        truncated: false,
        duplicates: [],
      },
    });
    await expect(page.getByTestId("duplicates-none")).toHaveText(
      "No likely duplicates.",
    );
  });

  test("a cancelled merge preview cannot replace the next candidate's consent preview", async ({
    page,
  }) => {
    await stubContact(page);
    const other = {
      ...MATCH,
      contact: { ...MATCH.contact, pid: "c3", display_name: "Ada Smith" },
    };
    await page.route("**/api/proxy/contacts/c1/duplicates", (route) =>
      route.fulfill({
        json: {
          contact_pid: "c1",
          compared: 2,
          truncated: false,
          duplicates: [MATCH, other],
        },
      }),
    );
    const preview = (pid: string, consent: string) => ({
      survivor_pid: "c1",
      merged_pid: pid,
      dry_run: true,
      moved: {},
      dropped: {},
      filled: [],
      consent: { survivor: "granted", merged: consent, result: consent },
    });
    const delayed = Promise.withResolvers<Route>();
    await page.route("**/api/proxy/contacts/c2/merge", (route) =>
      delayed.resolve(route),
    );
    await page.route("**/api/proxy/contacts/c3/merge", (route) =>
      route.fulfill({ json: preview("c3", "withdrawn") }),
    );
    await page.goto("/contacts/c1");
    const candidates = page.getByTestId("duplicate");
    await candidates.filter({ hasText: "Ada S." }).getByTestId("merge").click();
    const pending = await delayed.promise;
    await page.getByTestId("merge-cancel").click();
    await candidates
      .filter({ hasText: "Ada Smith" })
      .getByTestId("merge")
      .click();
    const consent = page.getByTestId("merge-consent").locator("strong");
    await expect(consent).toHaveText("withdrawn");
    const completed = page.waitForResponse("**/api/proxy/contacts/c2/merge");
    await pending.fulfill({ json: preview("c2", "granted") });
    await (await completed).finished();
    await page.getByTestId("merge-reason").fill("Review of Ada Smith");
    await expect(page.getByTestId("merge-confirm")).toBeEnabled();
    await expect(consent).toHaveText("withdrawn");
  });

  test("offers a subject-access download and a confirm-gated erase", async ({
    page,
  }) => {
    await stubContact(page);
    let erased = false;
    await page.route("**/api/proxy/contacts/c1/erase", (route) => {
      erased = true;
      return route.fulfill({ json: { erased: "c1", note: "anonymised" } });
    });
    page.on("dialog", (dialog) => void dialog.accept());
    await page.goto("/contacts/c1");
    await expect(page.getByTestId("subject-access")).toHaveAttribute(
      "href",
      "/api/proxy/contacts/c1/subject-access",
    );
    await page.getByTestId("erase").click();
    await expect(page).toHaveURL(/\/contacts$/);
    expect(erased).toBe(true);
  });

  test("an erasure response leaves the newly opened contact and its edit intact", async ({
    page,
  }) => {
    await stubContact(page);
    await page.route("**/api/proxy/contacts/c1/duplicates", (route) =>
      route.fulfill({
        json: {
          contact_pid: "c1",
          compared: 1,
          truncated: false,
          duplicates: [MATCH],
        },
      }),
    );
    let second = { ...MATCH.contact };
    await page.route("**/api/proxy/contacts/c2", (route) => {
      if (route.request().method() === "PUT") {
        second = { ...second, ...route.request().postDataJSON() };
        return route.fulfill({ json: second });
      }
      return route.fulfill({
        json: { contact: second, activities: [], deals: [], tickets: [] },
      });
    });
    const erasure = Promise.withResolvers<Route>();
    await page.route("**/api/proxy/contacts/c1/erase", (route) =>
      erasure.resolve(route),
    );
    page.on("dialog", (dialog) => void dialog.accept());
    await page.goto("/contacts/c1");
    await page.getByTestId("erase").click();
    const pending = await erasure.promise;
    await page
      .getByTestId("duplicates")
      .getByRole("link", { name: "Ada S." })
      .click();
    // Until the router has switched, the first contact is still on screen and its form would open.
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Ada S.");
    await page.getByTestId("contact-edit").click();
    await page
      .getByTestId("contact-form")
      .getByRole("textbox")
      .first()
      .fill("Ada Smith");
    const completed = page.waitForResponse("**/api/proxy/contacts/c1/erase");
    await pending.fulfill({ json: { erased: "c1", note: "anonymised" } });
    await (await completed).finished();
    await page.getByTestId("contact-save").click();
    await expect(page.getByRole("heading", { level: 1 })).toHaveText(
      "Ada Smith",
    );
    await expect(page).toHaveURL(/\/contacts\/c2$/);
  });

  test("an edit sends only the fields that changed, and nothing when none did", async ({
    page,
  }) => {
    await stubContact(page);
    const sent: unknown[] = [];
    await page.route("**/api/proxy/contacts/c1", (route) => {
      if (route.request().method() !== "PUT") return route.fallback();
      sent.push(route.request().postDataJSON());
      return route.fulfill({ json: CONTACT });
    });
    await page.goto("/contacts/c1");
    await page.getByTestId("contact-edit").click();
    await page.getByTestId("contact-save").click();
    await expect(page.getByTestId("contact-form")).toHaveCount(0);
    expect(sent).toEqual([]);
    await page.getByTestId("contact-edit").click();
    await page
      .getByTestId("contact-form")
      .getByRole("textbox")
      .nth(1)
      .fill("Ada");
    await page.getByTestId("contact-save").click();
    await expect(page.getByTestId("contact-saved")).toBeVisible();
    expect(sent).toEqual([{ given_name: "Ada" }]);
  });

  test("a refused edit marks the field, moves focus to it and keeps what was typed", async ({
    page,
  }) => {
    await stubContact(page);
    await page.route("**/api/proxy/contacts/c1", (route) =>
      route.request().method() === "PUT"
        ? route.fulfill({
            status: 422,
            json: { errors: [{ pointer: "/given_name", detail: "too long" }] },
          })
        : route.fallback(),
    );
    await page.goto("/contacts/c1");
    await page.getByTestId("contact-edit").click();
    const given = page.getByTestId("contact-form").getByRole("textbox").nth(1);
    await given.fill("Ada");
    await page.getByTestId("contact-save").click();
    await expect(page.getByTestId("action-error")).toBeVisible();
    await expect(given).toHaveAttribute("aria-invalid", "true");
    await expect(given).toBeFocused();
    await expect(given).toHaveValue("Ada");
  });

  test("a contact the worker service says is an employee shows marketing paused", async ({
    page,
  }) => {
    await page.route("**/api/proxy/contacts/c1", (route) =>
      route.fulfill({
        json: {
          contact: CONTACT,
          activities: [],
          deals: [],
          tickets: [],
          employments: [
            {
              organization_ref:
                "organization:0c4f1e2a-0000-4000-8000-0000000000aa",
              since: "2026-11-02",
            },
          ],
        },
      }),
    );
    await page.goto("/contacts/c1");
    const employment = page.getByTestId("employment");
    await expect(employment).toContainText("Employee — marketing paused");
    await expect(employment).toContainText("2 Nov 2026");
  });

  test("a contact with no employment shows no pause", async ({ page }) => {
    await stubContact(page);
    await page.goto("/contacts/c1");
    await expect(page.getByTestId("consent")).toBeVisible();
    await expect(page.getByTestId("employment")).toHaveCount(0);
  });

  test("declining the confirm does not erase", async ({ page }) => {
    await stubContact(page);
    let erased = false;
    await page.route("**/api/proxy/contacts/c1/erase", (route) => {
      erased = true;
      return route.fulfill({ json: {} });
    });
    page.on("dialog", (dialog) => void dialog.dismiss());
    await page.goto("/contacts/c1");
    await page.getByTestId("erase").click();
    await expect(page).toHaveURL(/\/contacts\/c1$/);
    expect(erased).toBe(false);
  });

  test("surfaces the service's 422 reason when erase is blocked", async ({
    page,
  }) => {
    await stubContact(page);
    await page.route("**/api/proxy/contacts/c1/erase", (route) =>
      route.fulfill({
        status: 422,
        json: { description: "contact has an active nurture enrolment" },
      }),
    );
    page.on("dialog", (dialog) => void dialog.accept());
    await page.goto("/contacts/c1");
    await page.getByTestId("erase").click();
    // The page says what kind of failure it was, in its own words; the service's text stays out.
    await expect(page.getByTestId("action-error")).toContainText(
      "That was not accepted",
    );
    await expect(page.getByTestId("action-error")).not.toContainText("nurture");
    await expect(page).toHaveURL(/\/contacts\/c1$/);
  });
});

test.describe("header pickers: pages and search", () => {
  test.beforeEach(async ({ page }) => {
    await signIn(page);
  });

  test("the search picker looks in every list; the link picker navigates", async ({
    page,
  }) => {
    const person = (pid: string, name: string, title: string) => ({
      pid,
      display_name: name,
      job_title: title,
      status: "active",
      marketing_consent: "granted",
    });
    // Every list is empty unless stubbed below (later routes win). The service does the search.
    await page.route("**/api/proxy/*", (route) => route.fulfill({ json: [] }));
    await page.route("**/api/proxy/contacts", (route) =>
      route.fulfill({
        json: [
          person("c1", "Ada Lovelace", "Engineer"),
          person("c2", "Grace Hopper", "Admiral"),
        ],
      }),
    );
    await page.route("**/api/proxy/search?*", (route) =>
      route.fulfill({
        json: [
          {
            kind: "contact",
            pid: "c1",
            title: "Ada Lovelace",
            detail: "Engineer",
          },
          {
            kind: "ticket",
            pid: "t1",
            title: "Ada's laptop will not boot",
            detail: "open",
          },
        ],
      }),
    );
    await page.goto("/contacts");
    await expect(page.getByText("Grace Hopper")).toBeVisible();

    await page.locator("header.topbar .search-picker-button").click();
    await page.getByRole("searchbox", { name: "Search terms" }).fill("ada");
    await page.getByRole("button", { name: "Search", exact: true }).click();
    await expect(page).toHaveURL(/\/search\?ada$/);
    await expect(page.getByTestId("search-status")).toContainText("2 results");
    await expect(
      page.getByTestId("search-nav.contacts").getByText("Ada Lovelace"),
    ).toBeVisible();
    await expect(
      page
        .getByTestId("search-nav.tickets")
        .getByText("Ada's laptop will not boot"),
    ).toBeVisible();
    await expect(page.getByText("Grace Hopper")).toHaveCount(0);

    await page.locator("header.topbar .link-picker-button").click();
    await page.getByRole("link", { name: "Dashboard" }).click();
    await expect(page).toHaveURL(/\/$/);
  });
});

test.describe("a campaign's unknown-outcome rule (CRM-T380, CRM-T413)", () => {
  test.beforeEach(async ({ page }) => {
    await signIn(page);
  });

  test("the form sends the purpose and the rule, and a scheduled campaign's rule can be changed", async ({
    page,
  }) => {
    const campaign = {
      pid: "k1",
      name: "Flu recall",
      status: "scheduled",
      recipients: 0,
      delivered: 0,
      opened: 0,
      clicked: 0,
      currency: "GBP",
      cost_minor: 0,
      purpose: "marketing",
      unknown_outcome: "do_not_resend",
    };
    let created: Record<string, unknown> | null = null;
    let changed: Record<string, unknown> | null = null;
    await page.route("**/api/proxy/campaigns", (route) => {
      if (route.request().method() === "POST") {
        created = route.request().postDataJSON() as Record<string, unknown>;
        return route.fulfill({ json: { pid: "k2" } });
      }
      return route.fulfill({ json: [campaign] });
    });
    await page.route("**/api/proxy/campaigns/k1/unknown-outcome", (route) => {
      changed = route.request().postDataJSON() as Record<string, unknown>;
      return route.fulfill({
        json: { ...campaign, unknown_outcome: changed["unknown_outcome"] },
      });
    });
    await page.goto("/campaigns");

    await page.getByTestId("campaign-new").click();
    await page.getByTestId("campaign-name").fill("Test results");
    await page.getByTestId("campaign-currency").fill("GBP");
    await page.getByTestId("campaign-purpose").selectOption("newsletter");
    const rules = page.getByRole("group", {
      name: "If a message may or may not have gone",
    });
    await expect(
      rules.getByRole("radio", { name: /Do not send it again/ }),
    ).toBeChecked();
    await rules.getByRole("radio", { name: /^Send it again/ }).check();
    await page.getByTestId("campaign-create").click();
    await expect.poll(() => created).not.toBeNull();
    expect(created).not.toHaveProperty("consent_jurisdiction");
    expect(created).toMatchObject({
      name: "Test results",
      currency: "GBP",
      purpose: "newsletter",
      unknown_outcome: "resend",
    });

    await page.getByRole("rowheader", { name: "Flu recall" }).first().click();
    const rule = page.getByRole("combobox", {
      name: "If a message may or may not have gone",
    });
    await expect(rule).toHaveValue("do_not_resend");
    await rule.selectOption("resend");
    await page.getByTestId("campaign-rule-save").click();
    await expect.poll(() => changed).toEqual({ unknown_outcome: "resend" });
    await expect(
      page.getByRole("status").filter({ hasText: "Saved" }),
    ).toBeVisible();
  });

  test("a completed campaign's rule is shown, not offered for change", async ({
    page,
  }) => {
    await page.route("**/api/proxy/campaigns", (route) =>
      route.fulfill({
        json: [
          {
            pid: "k3",
            name: "Spring news",
            status: "completed",
            recipients: 1,
            delivered: 1,
            opened: 0,
            clicked: 0,
            currency: "GBP",
            cost_minor: 0,
            unknown_outcome: "resend",
          },
        ],
      }),
    );
    await page.goto("/campaigns");
    await page.getByRole("rowheader", { name: "Spring news" }).first().click();
    await expect(page.getByTestId("campaign-rule-form")).toHaveCount(0);
    await expect(page.getByTestId("campaign-rule-fixed")).toContainText(
      "Send it again",
    );
  });
});

test.describe("masked amounts (CRM-T32)", () => {
  test.beforeEach(async ({ page }) => {
    await signIn(page);
  });

  test("campaign funnel renders masked revenue and ROI as dashes", async ({
    page,
  }) => {
    const campaign = {
      pid: "k1",
      name: "Spring push",
      status: "completed",
      recipients: 10,
      delivered: 9,
      opened: 5,
      clicked: 2,
      currency: "GBP",
      cost_minor: null,
    };
    await page.route("**/api/proxy/campaigns", (route) =>
      route.fulfill({ json: [campaign] }),
    );
    await page.route("**/api/proxy/campaigns/k1/funnel", (route) =>
      route.fulfill({
        json: {
          campaign,
          leads: 3,
          won_deals: 1,
          won_revenue_minor: null,
          roi: null,
          won_revenue_other_currencies: null,
          rate_date: null,
          rates: [],
          unconverted: [],
        },
      }),
    );
    await page.goto("/campaigns");
    await page.getByRole("rowheader", { name: "Spring push" }).first().click();
    await page.getByRole("button", { name: "Funnel" }).click();
    const funnel = page.getByTestId("funnel");
    await expect(funnel).toContainText("—");
    await expect(funnel).not.toContainText("0%");
  });

  test("campaign funnel can count other currencies, naming the rates and what had none", async ({
    page,
  }) => {
    const campaign = {
      pid: "k1",
      name: "Spring push",
      status: "completed",
      recipients: 10,
      delivered: 9,
      opened: 5,
      clicked: 2,
      currency: "GBP",
      cost_minor: 50_000,
    };
    const asked: string[] = [];
    await page.route("**/api/proxy/campaigns", (route) =>
      route.fulfill({ json: [campaign] }),
    );
    await page.route("**/api/proxy/campaigns/k1/funnel**", (route) => {
      const converted = route.request().url().includes("convert=true");
      asked.push(route.request().url());
      return route.fulfill({
        json: {
          campaign,
          leads: 3,
          won_deals: 3,
          won_revenue_minor: converted ? 116_000 : 100_000,
          roi: {
            numerator: converted ? 66_000 : 50_000,
            denominator: 50_000,
            value: 1,
          },
          won_revenue_other_currencies: converted
            ? { JPY: 700 }
            : { USD: 20_000, JPY: 700 },
          rate_date:
            converted && !route.request().url().includes("rate_basis")
              ? "2026-10-26"
              : null,
          rate_basis: route.request().url().includes("rate_basis")
            ? "close_day"
            : null,
          rate_day_zone: route.request().url().includes("rate_basis")
            ? "Asia/Tokyo"
            : null,
          rates: converted
            ? [
                {
                  from: "USD",
                  to: "GBP",
                  rate: "0.8",
                  effective_on: "2026-01-01",
                  source: "test table",
                  inverted: false,
                },
              ]
            : [],
          unconverted: converted
            ? [{ currency: "JPY", groups: 1, amount_minor: 700 }]
            : [],
        },
      });
    });
    await page.goto("/campaigns");
    await page.getByRole("rowheader", { name: "Spring push" }).first().click();
    await page.getByRole("button", { name: "Funnel" }).click();
    await expect(page.getByTestId("funnel-rates")).toHaveCount(0);
    await page.getByTestId("funnel-convert").check();
    await expect(page.getByTestId("funnel-rates")).toContainText(
      "1 USD = 0.8 GBP",
    );
    await expect(page.getByTestId("funnel-unconverted")).toContainText("JPY");
    await expect(page.getByTestId("funnel")).toContainText("£1,160.00");
    expect(asked.at(-1)).toContain("convert=true");
    await expect(page.getByTestId("funnel-rates")).toContainText(
      "(26 Oct 2026)",
    );
    // Each deal at the rate of the day it closed: the request says so, and no one day is shown.
    await page.getByTestId("funnel-close-day").check();
    await expect.poll(() => asked.at(-1)).toContain("rate_basis=close_day");
    await expect(page.getByTestId("funnel-rates")).toContainText(
      "1 USD = 0.8 GBP",
    );
    await expect(page.getByTestId("funnel-rates")).not.toContainText(
      "(26 Oct 2026)",
    );
    // The closing days are counted in a named zone (CRM-T383).
    await expect(page.getByTestId("funnel-zone")).toContainText("Asia/Tokyo");
    await page.getByTestId("funnel-convert").uncheck();
    await expect(page.getByTestId("funnel-close-day")).toBeDisabled();
  });
});

test("an idle signed-in session is signed out (CRM-T43)", async ({ page }) => {
  await signIn(page);
  let signedOut = false;
  await page.route("**/signout", (route) => {
    signedOut = true;
    return route.fulfill({ status: 303, headers: { location: "/" } });
  });
  await page.clock.install();
  await page.route("**/api/proxy/**", (route) => route.fulfill({ json: [] }));
  await page.goto("/contacts");
  await expect(page.locator("main")).toBeVisible();
  await page.clock.runFor(15 * 60 * 1000 + 1000);
  await expect.poll(() => signedOut).toBe(true);
  await expect(page).toHaveURL(/\/signin$/);
});

test.describe("waiting jobs page (CRM-T384)", () => {
  test.beforeEach(async ({ page }) => {
    await signIn(page);
  });

  test("lists what waits, and runs the selected job again", async ({
    page,
  }) => {
    await page.route("**/api/proxy/operations/jobs/waiting", (route) =>
      route.fulfill({
        json: {
          read: true,
          truncated: true,
          note: "",
          jobs: [
            {
              id: "j1",
              name: "CampaignSendWorker",
              campaign_pid: "c1",
              campaign_name: "Autumn news",
              status: "needs_review",
              attempts: 2,
              reason: "abandoned by its worker",
              queued_at: "2026-12-01T08:00:00Z",
              waiting_since: "2026-12-01T08:05:00Z",
            },
          ],
        },
      }),
    );
    await page.goto("/jobs");
    await expect(
      page.getByRole("heading", { level: 1, name: "Jobs waiting for review" }),
    ).toBeVisible();
    const grid = page.getByTestId("jobs");
    await expect(grid).toContainText("CampaignSendWorker");
    await expect(grid).toContainText("abandoned by its worker");
    await expect(page.getByTestId("jobs-truncated")).toBeVisible();
    await expect(grid).toContainText("Autumn news");
    let sent: { method: string; key?: string } | null = null;
    await page.route("**/api/proxy/operations/jobs/j1/release", (route) => {
      sent = {
        method: route.request().method(),
        key: route.request().headers()["idempotency-key"],
      };
      return route.fulfill({ json: { id: "j1", status: "queued" } });
    });
    await expect(page.getByTestId("job-actions")).toHaveCount(0);
    await grid.getByText("Autumn news").click();
    await page
      .getByTestId("job-actions")
      .getByRole("button", { name: "Run again" })
      .click();
    await expect(page.getByTestId("jobs-done")).toContainText(
      "queued to run again",
    );
    expect(sent).toMatchObject({ method: "POST" });
    expect(sent!.key).toBeTruthy();
  });

  test("says so when nothing waits, and when there is no queue to read", async ({
    page,
  }) => {
    let read = true;
    await page.route("**/api/proxy/operations/jobs/waiting", (route) =>
      route.fulfill({ json: { read, truncated: false, note: "", jobs: [] } }),
    );
    await page.goto("/jobs");
    await expect(page.getByTestId("jobs-none")).toBeVisible();
    read = false;
    await page.reload();
    await expect(page.getByTestId("jobs-not-read")).toBeVisible();
  });

  test("shows a refusal for someone who is not an administrator", async ({
    page,
  }) => {
    await page.route("**/api/proxy/operations/jobs/waiting", (route) =>
      route.fulfill({ status: 403, json: { description: "forbidden" } }),
    );
    await page.goto("/jobs");
    await expect(page.getByTestId("error")).toContainText(
      "You do not have permission",
    );
  });
});

test.describe("break-glass page (CRM-T44)", () => {
  test.beforeEach(async ({ page }) => {
    await signIn(page);
  });

  test("a thin reason cannot be submitted; a good one shows the expiry", async ({
    page,
  }) => {
    let body: { reason?: string; minutes?: number } = {};
    let idempotencyKey: string | undefined;
    await page.route("**/api/proxy/break-glass", (route) => {
      idempotencyKey = route.request().headers()["idempotency-key"];
      body = route.request().postDataJSON();
      return route.fulfill({
        json: {
          pid: "g1",
          expires_at: new Date(Date.now() + 30 * 60_000).toISOString(),
          minutes: 30,
        },
      });
    });
    await page.goto("/break-glass");
    await expect(page.getByTestId("bg-request")).toBeDisabled();
    await page.getByLabel("Reason").fill("too short");
    await expect(page.getByTestId("bg-request")).toBeDisabled();
    await page
      .getByLabel("Reason")
      .fill("Patient collapsed, covering colleague absent");
    await page.getByTestId("bg-request").click();
    await expect(page.getByTestId("bg-granted")).toBeVisible();
    expect(body.reason).toBe("Patient collapsed, covering colleague absent");
    expect(body.minutes).toBe(30);
    // CRM-T52: every POST carries an Idempotency-Key.
    expect(idempotencyKey).toMatch(/^[\x21-\x7e]{1,255}$/);
  });

  test("a retry after a failure reuses the same Idempotency-Key; an edit or a success starts a new one (CRM-T52)", async ({
    page,
  }) => {
    const keys: string[] = [];
    let fail = true;
    await page.route("**/api/proxy/break-glass", (route) => {
      keys.push(route.request().headers()["idempotency-key"] ?? "");
      if (fail) {
        fail = false;
        return route.fulfill({ status: 500, json: { description: "boom" } });
      }
      return route.fulfill({
        json: {
          pid: "g1",
          expires_at: new Date(Date.now() + 30 * 60_000).toISOString(),
          minutes: 30,
        },
      });
    });
    await page.goto("/break-glass");
    const reason = page.getByLabel("Reason");
    await reason.fill("Patient collapsed, covering colleague absent");
    await page.getByTestId("bg-request").click();
    await expect(page.getByTestId("bg-error")).toBeVisible();
    // Same content, second attempt: same key.
    await page.getByTestId("bg-request").click();
    await expect(page.getByTestId("bg-granted")).toBeVisible();
    expect(keys).toHaveLength(2);
    expect(keys[0]).not.toBe("");
    expect(keys[1]).toBe(keys[0]);
    // The next request is a new action: a new key.
    await reason.fill("Second emergency, different patient on ward");
    await page.getByTestId("bg-request").click();
    await expect.poll(() => keys.length).toBe(3);
    expect(keys[2]).not.toBe(keys[0]);
  });

  test("editing the reason after a failure starts a new key", async ({
    page,
  }) => {
    const keys: string[] = [];
    let fail = true;
    await page.route("**/api/proxy/break-glass", (route) => {
      keys.push(route.request().headers()["idempotency-key"] ?? "");
      if (fail) {
        fail = false;
        return route.fulfill({ status: 500, json: { description: "boom" } });
      }
      return route.fulfill({
        json: {
          pid: "g1",
          expires_at: new Date(Date.now() + 30 * 60_000).toISOString(),
          minutes: 30,
        },
      });
    });
    await page.goto("/break-glass");
    await page
      .getByLabel("Reason")
      .fill("Patient collapsed, covering colleague absent");
    await page.getByTestId("bg-request").click();
    await expect(page.getByTestId("bg-error")).toBeVisible();
    await page
      .getByLabel("Reason")
      .fill("Patient collapsed, covering colleague absent today");
    await page.getByTestId("bg-request").click();
    await expect(page.getByTestId("bg-granted")).toBeVisible();
    expect(keys).toHaveLength(2);
    expect(keys[1]).not.toBe(keys[0]);
  });

  test("a review retry reuses its key", async ({ page }) => {
    const grant = {
      pid: "g1",
      subject: "dr-reader",
      reason: "Patient collapsed, covering colleague absent",
      granted_at: "2026-10-10T09:00:00Z",
      expires_at: "2026-10-10T09:30:00Z",
      reviewed_at: null,
      reviewed_by: null,
      review_note: null,
    };
    // Loaded beside the grants; a failure there would be a second alert on the page.
    await page.route("**/api/proxy/support-grants", (route) =>
      route.fulfill({ json: { pending: 0, active: 0, grants: [] } }),
    );
    await page.route("**/api/proxy/break-glass", (route) =>
      route.fulfill({ json: { unreviewed: 1, grants: [grant] } }),
    );
    const keys: string[] = [];
    await page.route("**/api/proxy/break-glass/g1/review", (route) => {
      keys.push(route.request().headers()["idempotency-key"] ?? "");
      return route.fulfill(
        keys.length === 1
          ? { status: 500, json: { description: "boom" } }
          : { json: { pid: "g1", reviewed_by: "dpo" } },
      );
    });
    await page.goto("/break-glass/review");
    await page.getByRole("rowheader", { name: "dr-reader" }).first().click();
    await page
      .getByLabel("Review note")
      .fill("Confirmed against the incident log");
    const record = page.getByRole("button", { name: "Record review" });
    await record.click();
    await expect(
      page.getByTestId("error").or(page.getByRole("alert")),
    ).toBeVisible();
    await record.click();
    await expect.poll(() => keys.length).toBe(2);
    expect(keys[1]).toBe(keys[0]);
    expect(keys[0]).not.toBe("");
  });

  test("the review page lists grants and records a review", async ({
    page,
  }) => {
    const grant = {
      pid: "g1",
      subject: "dr-reader",
      reason: "Patient collapsed, covering colleague absent",
      granted_at: "2026-10-10T09:00:00Z",
      expires_at: "2026-10-10T09:30:00Z",
      reviewed_at: null,
      reviewed_by: null,
      review_note: null,
    };
    let reviewed: { note?: string } = {};
    await page.route("**/api/proxy/break-glass", (route) =>
      route.fulfill({
        json: {
          unreviewed: reviewed.note ? 0 : 1,
          grants: [
            reviewed.note
              ? {
                  ...grant,
                  reviewed_at: "2026-10-10T10:00:00Z",
                  reviewed_by: "dpo",
                  review_note: reviewed.note,
                }
              : grant,
          ],
        },
      }),
    );
    await page.route("**/api/proxy/break-glass/g1/review", (route) => {
      reviewed = route.request().postDataJSON();
      return route.fulfill({ json: { pid: "g1", reviewed_by: "dpo" } });
    });
    await page.goto("/break-glass/review");
    await expect(page.getByTestId("unreviewed")).toContainText("1");
    await page.getByRole("rowheader", { name: "dr-reader" }).first().click();
    const record = page.getByRole("button", { name: "Record review" });
    await expect(record).toBeDisabled();
    await page
      .getByLabel("Review note")
      .fill("Confirmed against the incident log");
    await record.click();
    await expect(page.getByTestId("unreviewed")).toContainText("0");
    await expect(page.getByTestId("grants")).toContainText(
      "Confirmed against the incident log",
    );
    expect(reviewed.note).toBe("Confirmed against the incident log");
  });

  test("the review page shows a refusal for a non-reviewer", async ({
    page,
  }) => {
    await page.route("**/api/proxy/break-glass", (route) =>
      route.fulfill({ status: 403, json: { description: "forbidden" } }),
    );
    await page.goto("/break-glass/review");
    await expect(page.getByTestId("error")).toContainText(
      "You do not have permission",
    );
  });

  test("shows a refusal in the page's own words, not the service's", async ({
    page,
  }) => {
    await page.route("**/api/proxy/break-glass", (route) =>
      route.fulfill({ status: 403, json: { description: "denied by policy" } }),
    );
    await page.goto("/break-glass");
    await page
      .getByLabel("Reason")
      .fill("Patient collapsed, covering colleague absent");
    await page.getByTestId("bg-request").click();
    await expect(page.getByTestId("bg-error")).toContainText(
      "You do not have permission",
    );
    await expect(page.getByTestId("bg-error")).not.toContainText("policy");
  });
});

test("the workflows page says it is for administrators (CRM-T375)", async ({
  page,
}) => {
  await signIn(page);
  await page.route("**/api/proxy/workflows", (route) =>
    route.fulfill({ status: 403, json: { description: "forbidden" } }),
  );
  await page.goto("/workflows");
  await expect(page.getByTestId("workflow-admin-only")).toContainText(
    "Only an administrator",
  );
  await expect(page.getByTestId("workflow-new")).toHaveCount(0);
});

test("responses carry the security headers and a CSP (CRM-T33)", async ({
  page,
}) => {
  const response = await page.goto("/tour");
  const headers = response?.headers() ?? {};
  expect(headers["x-content-type-options"]).toBe("nosniff");
  expect(headers["x-frame-options"]).toBe("DENY");
  expect(headers["referrer-policy"]).toBe("same-origin");
  expect(headers["strict-transport-security"]).toContain("max-age=");
  expect(headers["content-security-policy"]).toContain(
    "frame-ancestors 'none'",
  );
});

test("the accessibility statement is public and linked from the footer (CRM-T45)", async ({
  page,
}) => {
  await page.goto("/tour");
  await page.getByRole("link", { name: "Accessibility" }).click();
  await expect(page).toHaveURL(/\/accessibility$/);
  await expect(
    page.getByRole("heading", { name: "Accessibility statement" }),
  ).toBeVisible();
  await expect(page.getByText("not yet shown to comply")).toBeVisible();
});

test("the tour renders for a signed-out visitor", async ({ page }) => {
  await page.goto("/tour");
  await expect(page).toHaveURL(/\/tour$/);
  await expect(page.locator(".sections section:not(.closing)")).toHaveCount(7);
  await expect(page.locator(".steps li")).toHaveCount(28);
});
