// Money in the currency's own minor unit and the reader's own number format (CRM-T167, CRM-T168),
// over a page.route-stubbed API as in the smoke suite: a yen deal shows and edits as yen (no
// hundredths), and a German reader types a decimal comma. Each page is also scanned with axe-core
// for WCAG A/AA, as `a11y.spec.ts` does.

import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page, type Route } from "@playwright/test";

const WCAG_TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];

async function signIn(page: Page) {
  await page.context().addCookies([
    {
      name: "__Host-mxi_session",
      value: "money-test-session",
      domain: "localhost",
      path: "/",
      httpOnly: true,
      secure: true,
      sameSite: "Lax",
    },
  ]);
}

const deal = (pid: string, amount: number | string, currency: string) => ({
  pid,
  name: `Deal in ${currency}`,
  pipeline_pid: "p1",
  stage_pid: "s1",
  amount_minor: Number(amount),
  amount_minor_text: String(amount),
  currency,
  won: false,
  closed_at: null,
  owner_ref: null,
  expected_close_on: null as string | null,
});

/** Stub the API: every list empty, the deals given, and record each PUT body to a deal. */
async function stub(page: Page, deals: ReturnType<typeof deal>[]) {
  const puts: Record<string, unknown>[] = [];
  await page.route("**/api/proxy/**", (route: Route) =>
    route.fulfill({ json: [] }),
  );
  await page.route("**/api/proxy/deals/*/external-links", (route: Route) =>
    route.fulfill({ json: { links: [] } }),
  );
  await page.route("**/api/proxy/deals", (route: Route) =>
    route.fulfill({ json: deals }),
  );
  await page.route("**/api/proxy/deals/*", async (route: Route) => {
    const request = route.request();
    if (request.method() !== "PUT") return route.fulfill({ json: [] });
    const body = request.postDataJSON() as Record<string, unknown>;
    puts.push(body);
    const pid = new URL(request.url()).pathname.split("/").pop()!;
    const current = deals.find((d) => d.pid === pid)!;
    return route.fulfill({ json: { ...current, ...body } });
  });
  return puts;
}

async function axeClean(page: Page) {
  await page.waitForLoadState("networkidle");
  const result = await new AxeBuilder({ page }).withTags(WCAG_TAGS).analyze();
  expect(
    result.violations.map((v) => `${v.id}: ${v.nodes.length} — ${v.help}`),
  ).toEqual([]);
}

test.describe("money in its own minor unit and the reader's format", () => {
  test.beforeEach(async ({ page }) => {
    await signIn(page);
  });

  test("a yen deal shows and is edited in whole yen, not hundredths", async ({
    page,
  }) => {
    const puts = await stub(page, [deal("dy", 1500, "JPY")]);
    await page.goto("/deals/dy");
    // 1500 minor units of yen is ¥1,500 (before CRM-T167 it showed ¥15).
    await expect(page.getByRole("main")).toContainText("¥1,500");
    await expect(page.getByRole("main")).not.toContainText("¥15.00");
    await axeClean(page);
    await page.getByTestId("deal-edit").click();
    await expect(page.getByTestId("deal-amount")).toHaveValue("1500");
    await page.getByTestId("deal-amount").fill("2500");
    await page.getByTestId("deal-save").click();
    await expect(page.getByTestId("deal-saved")).toBeVisible();
    // Sent as 2500 minor units, not 250000.
    expect(puts).toEqual([{ amount_minor_text: "2500" }]);
    await expect(page.getByRole("main")).toContainText("¥2,500");
    await axeClean(page);
  });

  test("clearing an existing close date keeps the amount draft open", async ({
    page,
  }) => {
    const puts = await stub(page, [
      { ...deal("dated", 1500, "JPY"), expected_close_on: "2027-01-01" },
    ]);
    await page.goto("/deals/dated");
    await page.getByTestId("deal-edit").click();
    await page.getByTestId("deal-amount").fill("2500");
    const date = page.getByTestId("deal-close-on");
    await date.fill("");
    await page.getByTestId("deal-save").click();
    await expect(date).toBeFocused();
    await expect(date).not.toHaveJSProperty("validationMessage", "");
    expect(puts).toEqual([]);
    await date.fill("2027-02-01");
    await page.getByTestId("deal-save").click();
    await expect(page.getByTestId("deal-saved")).toBeVisible();
    expect(puts).toEqual([
      { amount_minor_text: "2500", expected_close_on: "2027-02-01" },
    ]);
  });

  test("a German reader types a decimal comma, and a bad amount is refused in German", async ({
    page,
  }) => {
    const puts = await stub(page, [deal("de", 150_050, "EUR")]);
    await page.goto("/de-de/deals/de");
    await expect(page.getByRole("main")).toContainText("1.500,50 €");
    await page.getByTestId("deal-edit").click();
    await expect(page.getByTestId("deal-amount")).toHaveValue("1500,50");
    await page.getByTestId("deal-amount").fill("12.50");
    await page.getByTestId("deal-save").click();
    await expect(page.getByTestId("deal-error")).toContainText("Zahlenformat");
    expect(puts).toEqual([]);
    await page.getByTestId("deal-amount").fill("1.234,56");
    await page.getByTestId("deal-save").click();
    await expect(page.getByTestId("deal-saved")).toBeVisible();
    expect(puts).toEqual([{ amount_minor_text: "123456" }]);
    await expect(page.getByRole("main")).toContainText("1.234,56 €");
    // Text that is not a number in German is refused before anything is sent.
    await page.getByTestId("deal-edit").click();
    await page.getByTestId("deal-amount").fill("zwölf");
    await page.getByTestId("deal-save").click();
    await expect(page.getByTestId("deal-error")).toContainText("Zahlenformat");
    expect(puts).toHaveLength(1);
    await axeClean(page);
  });

  test("a Kuwaiti dinar deal shows three decimal places", async ({ page }) => {
    await stub(page, [deal("dk", 1_234_567, "KWD")]);
    await page.goto("/deals/dk");
    await expect(page.getByRole("main")).toContainText("1,234.567");
    await axeClean(page);
  });

  test("large JPY, EUR and KWD amounts survive display and a name-only edit", async ({
    page,
  }) => {
    const maximum = "9223372036854775807";
    const puts = await stub(page, [
      deal("large-jpy", maximum, "JPY"),
      deal("large-eur", maximum, "EUR"),
      deal("large-kwd", maximum, "KWD"),
    ]);

    await page.goto("/deals/large-jpy");
    await page.getByTestId("deal-edit").click();
    await expect(page.getByTestId("deal-amount")).toHaveValue(maximum);

    await page.goto("/deals/large-eur");
    await page.getByTestId("deal-edit").click();
    await expect(page.getByTestId("deal-amount")).toHaveValue(
      "92233720368547758.07",
    );
    await page.getByTestId("deal-name").fill("Renamed exact deal");
    await page.getByTestId("deal-save").click();
    expect(puts).toEqual([{ name: "Renamed exact deal" }]);

    await page.goto("/deals/large-kwd");
    await page.getByTestId("deal-edit").click();
    await expect(page.getByTestId("deal-amount")).toHaveValue(
      "9223372036854775.807",
    );
    await axeClean(page);
  });

  test("bundled deals on contact and account pages keep exact amounts and mask as em dash (CRM-T392)", async ({
    page,
  }) => {
    const exact = {
      pid: "d-exact",
      name: "Exact Bundled Deal",
      pipeline_pid: "p1",
      stage_pid: "s1",
      amount_minor: 9007199254740992,
      amount_minor_text: "9007199254740993",
      currency: "USD",
      won: false,
      closed_at: null,
      owner_ref: null,
      expected_close_on: null,
    };
    const masked = {
      ...exact,
      pid: "d-masked",
      name: "Masked Bundled Deal",
      amount_minor: null,
      amount_minor_text: null,
    };
    await page.route("**/api/proxy/**", (route: Route) =>
      route.fulfill({ json: [] }),
    );
    await page.route("**/api/proxy/*/*/external-links", (route: Route) =>
      route.fulfill({ json: { links: [] } }),
    );
    await page.route("**/api/proxy/deals", (route: Route) =>
      route.fulfill({ json: [exact, masked] }),
    );
    await page.goto("/deals/d-exact");
    await expect(page.getByRole("main")).toContainText(
      "$90,071,992,547,409.93",
    );
    await expect(page.getByRole("main")).not.toContainText(
      "$90,071,992,547,409.92",
    );

    // The contact and account pages: anything not stubbed is a 404, which they tolerate (an
    // empty list in place of an object would not be).
    await page.unrouteAll();
    await page.route("**/api/proxy/**", (route: Route) =>
      route.fulfill({ status: 404, body: "unstubbed" }),
    );
    await page.route("**/api/proxy/contacts/c1", (route: Route) =>
      route.fulfill({
        json: {
          contact: {
            pid: "c1",
            display_name: "Ada Buyer",
            job_title: null,
            status: "active",
            marketing_consent: "granted",
          },
          activities: [],
          deals: [exact, masked],
          tickets: [],
          truncated: { activities: false, deals: false, tickets: false },
        },
      }),
    );
    await page.route("**/api/proxy/accounts/a1", (route: Route) =>
      route.fulfill({
        json: {
          account: {
            pid: "a1",
            organization_ref: "organization:1",
            display_name: "Ada Org",
            tier: null,
            industry: null,
          },
          contacts: [],
          deals: [exact, masked],
        },
      }),
    );

    await page.goto("/contacts/c1");
    await expect(page.getByTestId("contact-deals")).toContainText(
      "$90,071,992,547,409.93",
    );
    await expect(page.getByTestId("contact-deals")).not.toContainText(
      "$90,071,992,547,409.92",
    );
    await expect(page.getByTestId("contact-deals")).toContainText("—");

    await page.goto("/accounts/a1");
    await expect(page.getByRole("main")).toContainText(
      "$90,071,992,547,409.93",
    );
    await expect(page.getByRole("main")).not.toContainText(
      "$90,071,992,547,409.92",
    );
    await expect(page.getByRole("main")).toContainText("—");
  });
});
