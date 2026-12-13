// The three import pages warn when the duplicate search behind a preview was cut off (CRM-T331):
// a row with no advice may then still match someone. Over a page.route-stubbed API, as the smoke
// suite: the preview answers `duplicates_partial` true or false, and the warning follows it.

import { expect, test, type Page, type Route } from "@playwright/test";

async function signIn(page: Page) {
  await page.context().addCookies([
    {
      name: "__Host-mxi_session",
      value: "import-test-session",
      domain: "localhost",
      path: "/",
      httpOnly: true,
      secure: true,
      sameSite: "Lax",
    },
  ]);
}

const PAGES = [
  { path: "/leads/import", api: "lead-imports" },
  { path: "/contacts/import", api: "contact-imports" },
  { path: "/accounts/import", api: "account-imports" },
] as const;

/** A preview with no mapping answers the columns; with one, the report and whether it was cut off.
 * A contact import needs an address column as well as a name. */
function preview(partial: boolean) {
  return (route: Route) => {
    const body = route.request().postDataJSON() as { mapping?: unknown };
    const mapped = body.mapping !== undefined;
    return route.fulfill({
      json: {
        columns: ["Name", "Email"],
        rows: 1,
        suggested_mapping: { display_name: "Name", email: "Email" },
        report: mapped
          ? [
              {
                row: 1,
                status: "valid",
                name: "Ada",
                reason: null,
                likely_duplicates: [],
              },
            ]
          : null,
        valid: mapped ? 1 : 0,
        invalid: 0,
        likely_duplicates: 0,
        duplicates_partial: mapped && partial,
      },
    });
  };
}

for (const { path, api } of PAGES) {
  for (const partial of [true, false]) {
    test(`${path} ${partial ? "warns" : "does not warn"} when the duplicate search was ${partial ? "" : "not "}cut off`, async ({
      page,
    }) => {
      await signIn(page);
      await page.route("**/api/proxy/**", (route) =>
        route.fulfill({
          status: 404,
          body: "unstubbed: " + route.request().url(),
        }),
      );
      await page.route(`**/api/proxy/${api}/preview`, preview(partial));
      await page.goto(path);
      await page.getByTestId("file").setInputFiles({
        name: "list.csv",
        mimeType: "text/csv",
        buffer: Buffer.from("Name,Email\nAda,ada@example.test\n"),
      });
      await page.getByTestId("check").click();
      await expect(page.getByTestId("summary")).toBeVisible();
      await expect(page.getByTestId("duplicates-partial")).toHaveCount(
        partial ? 1 : 0,
      );
    });
  }
}
