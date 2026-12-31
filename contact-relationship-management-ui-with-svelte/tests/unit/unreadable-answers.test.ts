// An answer is read for what it is (CRM-T548): a failure whose body is not JSON (a proxy's HTML
// page) keeps its status, and a figure the reader may not see reads as hidden, not as "no data".
import { cleanup, render, screen } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  api,
  apiAll,
  apiConditional,
  apiUpload,
  ApiError,
} from "#lib/api/client.js";
import { errorMessage } from "#lib/errors.js";
import Dashboard from "#lib/components/Dashboard.svelte";
import { demoHandle, resetDemo } from "../../src/lib/server/demo";

const html = (status: number) =>
  new Response("<html><body>Bad gateway</body></html>", {
    status,
    headers: { "content-type": "text/html" },
  });

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe.each([
  ["a call", () => api("/contacts")],
  ["a conditional read", () => apiConditional("/deals", null)],
  ["a list", () => apiAll("/contacts")],
  ["an upload", () => apiUpload("/contacts/c/attachments", new Blob(["x"]))],
] as const)("%s answered with a page that is not JSON", (_what, call) => {
  it.each([502, 503, 413, 401])("keeps the status %i", async (status) => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => html(status)),
    );
    const cause = await call().then(
      () => null,
      (thrown: unknown) => thrown,
    );
    expect(cause).toBeInstanceOf(ApiError);
    expect((cause as ApiError).status).toBe(status);
  });

  it("is said to be the service's failure, not anything else", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => html(502)),
    );
    const cause = await call().catch((thrown: unknown) => thrown);
    expect(errorMessage(cause)).toBe(errorMessage(new ApiError(503, null)));
  });

  it("is still an error when the status says it succeeded", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => html(200)),
    );
    await expect(call()).rejects.toThrow(SyntaxError);
  });
});

describe("the forecast on the dashboard", () => {
  beforeEach(() => resetDemo());

  function dashboard(totals: Record<string, number> | null) {
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL) => {
        const url = new URL(String(input), "http://localhost");
        const path = url.pathname.replace(/^\/api\/proxy\//, "");
        const reply = demoHandle("GET", path, url.searchParams, null);
        if (path === "forecast")
          (reply.body as { totals_minor: unknown }).totals_minor = totals;
        return new Response(JSON.stringify(reply.body), {
          status: reply.status,
        });
      }),
    );
    render(Dashboard);
    return screen.findByTestId("tile-forecast");
  }

  it("reads as hidden when the reader may not see it", async () => {
    const tile = await dashboard(null);
    expect(tile.textContent).toContain("Hidden");
    expect(tile.textContent).not.toContain("No data");
  });

  it("reads as no data when there is none", async () => {
    const tile = await dashboard({});
    expect(tile.textContent).toContain("No data");
  });
});
