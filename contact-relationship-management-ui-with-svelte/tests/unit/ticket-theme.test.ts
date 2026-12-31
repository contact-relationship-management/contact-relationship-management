// The theme form on /tickets shows what is stored and saves all of it (CRM-T545): the service
// overwrites theme, action and closed-on date together, so a form that did not load them would
// erase them.
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("$app/state", () => ({
  page: { url: new URL("http://localhost/tickets"), params: {} },
}));
vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

import Tickets from "../../src/routes/tickets/+page.svelte";

const stored = {
  theme_key: "billing",
  theme_label: "Billing",
  action: "Refunded the second charge",
  closed_on: "2026-12-01",
};

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });

let saved: unknown[] = [];
let detail: () => Response | Promise<Response>;
let themes: { key: string; label: string; active: boolean }[];

beforeEach(() => {
  saved = [];
  detail = () => json({ movements: [], theme: stored });
  themes = [
    { key: "billing", label: "Billing", active: true },
    { key: "access", label: "Access", active: true },
  ];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = new URL(String(input), "http://localhost").pathname.replace(
        "/api/proxy",
        "",
      );
      if (path === "/tickets")
        return json([
          {
            pid: "t1",
            title: "Charged twice",
            priority: "normal",
            status: "open",
            first_response_due_at: null,
          },
        ]);
      if (path === "/ticket-themes") return json(themes);
      if (path === "/tickets/t1") return detail();
      if (path === "/tickets/t1/theme") {
        saved.push(JSON.parse(String(init?.body)));
        return json({ theme: null });
      }
      if (path.startsWith("/insights/"))
        return json({ themes: [], no_theme: 0, suppressed: 0, tickets: [] });
      return json([]);
    }),
  );
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

async function openTicket() {
  render(Tickets);
  await fireEvent.click(await screen.findByText("Charged twice"));
}
const field = (id: string) => screen.getByTestId(id) as HTMLInputElement;
const save = () => fireEvent.submit(screen.getByTestId("ticket-theme-form"));
const loaded = () =>
  waitFor(() => expect(field("ticket-theme-action").value).toBe(stored.action));

describe("the ticket theme form", () => {
  it("shows the stored theme and action, and saving unchanged keeps all three", async () => {
    await openTicket();
    await loaded();
    expect(field("ticket-theme-select").value).toBe("billing");
    await save();
    await waitFor(() => expect(saved).toHaveLength(1));
    await waitFor(() =>
      expect(field("ticket-theme-save").disabled).toBe(false),
    );
    await save();
    await waitFor(() => expect(saved).toHaveLength(2));
    const body = {
      theme_key: "billing",
      action: stored.action,
      closed_on: stored.closed_on,
    };
    expect(saved).toEqual([body, body]);
  });

  it("keeps a retired theme that is already assigned", async () => {
    themes[0]!.active = false;
    await openTicket();
    await loaded();
    expect(field("ticket-theme-select").value).toBe("billing");
  });

  it("clears the action and date with the theme", async () => {
    await openTicket();
    await loaded();
    await fireEvent.change(field("ticket-theme-select"), {
      target: { value: "" },
    });
    // The stored action goes with the theme, and the reader sees it go.
    expect(field("ticket-theme-action").value).toBe("");
    await save();
    await waitFor(() => expect(saved).toHaveLength(1));
    expect(saved[0]).toEqual({
      theme_key: null,
      action: null,
      closed_on: null,
    });
  });

  it("cannot be saved before the stored theme has arrived", async () => {
    detail = () => new Promise<Response>(() => {});
    await openTicket();
    await screen.findByTestId("ticket-reference");
    // The theme list has arrived; the ticket itself never does.
    await screen.findByTestId("ticket-themes-list");
    expect(screen.queryByTestId("ticket-theme-save")).toBeNull();
    expect(saved).toEqual([]);
  });

  it("says so, and offers no save, when the ticket cannot be read", async () => {
    detail = () => json({ error: "unavailable" }, 503);
    await openTicket();
    expect(await screen.findByTestId("ticket-detail-error")).toBeTruthy();
    expect(screen.queryByTestId("ticket-theme-save")).toBeNull();
  });

  it("does not let a masked action be written back", async () => {
    detail = () => json({ movements: [], theme: { ...stored, action: "•••" } });
    await openTicket();
    await waitFor(() =>
      expect(screen.getByTestId("ticket-theme-masked")).toBeTruthy(),
    );
    expect(screen.queryByTestId("ticket-theme-save")).toBeNull();
    expect(screen.queryByDisplayValue("•••")).toBeNull();
  });
});
