// What a merge would do is said in full, before it is confirmed (CRM-T547): every table the
// service counts is shown, and one the page has no name for is shown by the service's key.
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const address = vi.hoisted(() => ({
  url: new URL("http://localhost/"),
  params: {} as Record<string, string>,
}));
vi.mock("$app/state", () => ({ page: address }));
vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

import { demoHandle, resetDemo } from "../../src/lib/server/demo";
import Contact from "../../src/routes/contacts/[pid]/+page.svelte";

beforeEach(() => {
  resetDemo();
  address.params = { pid: "con-1" };
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input), "http://localhost");
      const path = url.pathname.replace(/^\/api\/proxy\//, "");
      const reply = /\/merge$/.test(path)
        ? {
            status: 200,
            body: {
              survivor_pid: "con-1",
              merged_pid: "con-13",
              dry_run: true,
              moved: {
                deals: 2,
                email_suppressions: 1,
                something_new: 3,
                leads: 0,
              },
              dropped: {},
              filled: [],
              consent: {
                survivor: "granted",
                merged: "granted",
                result: "granted",
              },
            },
          }
        : demoHandle(
            init?.method ?? "GET",
            path,
            url.searchParams,
            init?.body ? JSON.parse(String(init.body)) : null,
          );
      return new Response(JSON.stringify(reply.body), {
        status: reply.status,
        headers: { "content-type": "application/json" },
      });
    }),
  );
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("names the marketing stops that follow a merge, and leaves out nothing it cannot name", async () => {
  render(Contact);
  await fireEvent.click((await screen.findAllByTestId("merge"))[0]!);
  const moves = await screen.findByTestId("merge-moves");
  expect(moves.textContent).toContain("Deals: 2");
  expect(moves.textContent).toContain("Marketing stops: 1");
  expect(moves.textContent).toContain("something_new: 3");
  expect(moves.textContent).not.toContain("Leads");
});
