// Whole pages and components, mounted over a stubbed API (CRM-T424). Each test holds a fault the
// audit of 2026-12-22 found: what the page sends, and what it shows when a call fails or is slow.
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const address = vi.hoisted(() => ({
  url: new URL("http://localhost/"),
  params: {} as Record<string, string>,
}));
vi.mock("$app/state", () => ({ page: address }));
vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

import { createRawSnippet } from "svelte";
import CustomFields from "#lib/components/CustomFields.svelte";
import Tags from "#lib/components/Tags.svelte";
import { inboxChanges } from "#lib/inbox.svelte.js";
import BusinessCalendars from "../../src/routes/business-calendars/+page.svelte";
import Campaigns from "../../src/routes/campaigns/+page.svelte";
import Contact from "../../src/routes/contacts/[pid]/+page.svelte";
import Contacts from "../../src/routes/contacts/+page.svelte";
import Layout from "../../src/routes/+layout.svelte";
import Executive from "../../src/routes/executive/+page.svelte";
import Jobs from "../../src/routes/jobs/+page.svelte";
import Kanban from "../../src/routes/[locale=locale]/kanban/+page.svelte";
import Leads from "../../src/routes/leads/+page.svelte";
import Notifications from "../../src/routes/notifications/+page.svelte";
import Quotas from "../../src/routes/quotas/+page.svelte";
import Attribution from "../../src/routes/attribution/+page.svelte";
import Reports from "../../src/routes/reports/+page.svelte";
import SlaPolicies from "../../src/routes/sla-policies/+page.svelte";
import Workflows from "../../src/routes/workflows/+page.svelte";

type Call = { method: string; path: string; body: unknown };
type Answer = { status?: number; json: unknown } | Promise<Response>;

let calls: Call[] = [];
const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });

/** Answer each call by `METHOD path` (no query), else by an empty list; every call is recorded. */
function stubApi(answers: Record<string, (call: Call) => Answer>) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input), "http://localhost");
      const call: Call = {
        method: init?.method ?? "GET",
        path: url.pathname.replace("/api/proxy", ""),
        body: init?.body ? JSON.parse(String(init.body)) : null,
      };
      calls.push(call);
      const answer = answers[`${call.method} ${call.path}`]?.(call);
      if (!answer) return json([]);
      if (answer instanceof Promise) return answer;
      return json(answer.json, answer.status);
    }),
  );
}
const sent = (method: string, path: string) =>
  calls.filter((c) => c.method === method && c.path === path);

/** An answer the test gives by hand. */
function later() {
  let give!: (response: Response) => void;
  const promise = new Promise<Response>((done) => (give = done));
  return { promise, give };
}

beforeEach(() => {
  calls = [];
  address.url = new URL("http://localhost/");
  address.params = {};
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("the kanban page", () => {
  it("gives a reason with a move to a lost stage, which the service requires (A-17)", async () => {
    const stage = (pid: string, position: number, is_lost: boolean) => ({
      pid,
      name: pid,
      position,
      probability_percent: 0,
      is_won: false,
      is_lost,
    });
    stubApi({
      "GET /pipelines": () => ({
        json: [
          {
            pipeline: { pid: "p1", name: "Sales" },
            stages: [stage("Open", 0, false), stage("Lost", 1, true)],
          },
        ],
      }),
      "GET /deals": () => ({
        json: [
          {
            pid: "d1",
            name: "Big deal",
            stage_pid: "Open",
            amount_minor: 100,
            currency: "GBP",
            closed_at: null,
          },
        ],
      }),
      "POST /deals/d1/stage": () => ({ json: {} }),
    });
    render(Kanban);
    await fireEvent.click(
      await screen.findByRole("button", { name: /Move Big deal/ }),
    );
    await fireEvent.click(screen.getByRole("option", { name: /Lost/ }));
    await waitFor(() =>
      expect(sent("POST", "/deals/d1/stage")).toHaveLength(1),
    );
    expect(sent("POST", "/deals/d1/stage")[0]!.body).toMatchObject({
      stage_pid: "Lost",
      lost_reason: expect.stringMatching(/\S/),
    });
  });
});

describe("the notifications page", () => {
  const entry = (pid: string, subject_kind: string) => ({
    pid,
    kind: "sla_breach",
    subject_kind,
    subject_pid: "x1",
    created_at: "2026-12-22T09:00:00Z",
    read_at: null,
  });

  it("links a ticket to the ticket list, as there is no page for one ticket (A-18)", async () => {
    stubApi({
      "GET /notifications": () => ({
        json: [entry("n1", "ticket"), entry("n2", "deal")],
      }),
    });
    render(Notifications);
    const links = await screen.findAllByRole("link");
    expect(links.map((a) => a.getAttribute("href"))).toEqual([
      "/tickets",
      "/deals/x1",
    ]);
  });

  it("tells the menu's unread count when one is read", async () => {
    stubApi({
      "GET /notifications": () => ({ json: [entry("n1", "deal")] }),
      "PUT /notifications/n1/read": () => ({ json: {} }),
    });
    render(Notifications);
    const before = inboxChanges.count;
    await fireEvent.click(
      await screen.findByRole("button", { name: "Mark as read" }),
    );
    await waitFor(() => expect(inboxChanges.count).toBe(before + 1));
  });
});

describe("the campaigns page", () => {
  const campaign = (pid: string, status: string) => ({
    pid,
    kind: "email",
    name: `Campaign ${pid}`,
    status,
    cost_minor: 0,
    currency: "GBP",
    segment_pid: null,
    recipients: 0,
    delivered: 0,
    opened: 0,
    clicked: 0,
    unsubscribed: 0,
  });
  const select = async (pid: string) =>
    fireEvent.click(
      (await screen.findAllByText(`Campaign ${pid}`))[0] as HTMLElement,
    );

  it("shows a campaign as scheduled when the run after it was refused, and can run it again (A-19)", async () => {
    let status = "draft";
    stubApi({
      "GET /campaigns": () => ({ json: [campaign("k1", status)] }),
      "POST /campaigns/k1/status": (call) => {
        if (status !== "draft") return { status: 422, json: {} };
        status = (call.body as { to: string }).to;
        return { json: campaign("k1", status) };
      },
      "POST /campaigns/k1/run": () => ({ status: 422, json: {} }),
    });
    render(Campaigns);
    await select("k1");
    const run = () => screen.getByRole("button", { name: /^Run/ });
    await fireEvent.click(run());
    await screen.findByTestId("action-error");
    await waitFor(() =>
      expect(screen.getByTestId("campaigns").textContent).toContain(
        "scheduled",
      ),
    );
    await fireEvent.click(run());
    await waitFor(() =>
      expect(sent("POST", "/campaigns/k1/run")).toHaveLength(2),
    );
    expect(sent("POST", "/campaigns/k1/status")).toHaveLength(1);
  });

  it("can run a running campaign on, and cancel it after asking", async () => {
    let status = "running";
    const ask = vi.fn(() => false);
    vi.stubGlobal("confirm", ask);
    stubApi({
      "GET /campaigns": () => ({ json: [campaign("k1", status)] }),
      "POST /campaigns/k1/status": (call) => {
        status = (call.body as { to: string }).to;
        return { json: campaign("k1", status) };
      },
      "POST /campaigns/k1/run": () => ({ json: campaign("k1", status) }),
    });
    render(Campaigns);
    await select("k1");
    await fireEvent.click(screen.getByRole("button", { name: /^Run/ }));
    await waitFor(() =>
      expect(sent("POST", "/campaigns/k1/run")).toHaveLength(1),
    );
    expect(sent("POST", "/campaigns/k1/status")).toHaveLength(0);

    await fireEvent.click(screen.getByTestId("campaign-cancel"));
    expect(ask).toHaveBeenCalledOnce();
    expect(sent("POST", "/campaigns/k1/status")).toHaveLength(0);
    ask.mockReturnValue(true);
    await fireEvent.click(screen.getByTestId("campaign-cancel"));
    await waitFor(() =>
      expect(screen.queryByTestId("campaign-cancel")).toBeNull(),
    );
    expect(sent("POST", "/campaigns/k1/status")[0]!.body).toEqual({
      to: "cancelled",
    });
  });

  const figures = (leads: number) =>
    json({
      leads,
      won_revenue_minor: 0,
      roi: null,
      rate_date: null,
      rates: [],
      unconverted: [],
    });

  it("says so when the funnel cannot be read, and leaves no old figures", async () => {
    let fails = false;
    stubApi({
      "GET /campaigns": () => ({ json: [campaign("k1", "completed")] }),
      "GET /campaigns/k1/funnel": () =>
        fails ? { status: 500, json: {} } : Promise.resolve(figures(7)),
    });
    render(Campaigns);
    await select("k1");
    const show = () => screen.getByRole("button", { name: "Funnel" });
    await fireEvent.click(show());
    await screen.findByTestId("funnel");
    fails = true;
    await fireEvent.click(show());
    await screen.findByTestId("action-error");
    expect(screen.queryByTestId("funnel")).toBeNull();
  });

  it("drops a slow funnel answer that a later one has overtaken", async () => {
    const answers = [later(), later()];
    let asked = 0;
    stubApi({
      "GET /campaigns": () => ({ json: [campaign("k1", "completed")] }),
      "GET /campaigns/k1/funnel": () => answers[asked++]!.promise,
    });
    render(Campaigns);
    await select("k1");
    const show = screen.getByRole("button", { name: "Funnel" });
    await fireEvent.click(show);
    await fireEvent.click(screen.getByTestId("funnel-convert"));
    await waitFor(() => expect(asked).toBe(2));
    answers[1]!.give(figures(22));
    await waitFor(() =>
      expect(screen.getByTestId("funnel").textContent).toContain("22"),
    );
    answers[0]!.give(figures(11));
    await answers[0]!.promise;
    await new Promise((done) => setTimeout(done, 0));
    expect(screen.getByTestId("funnel").textContent).toContain("22");
  });
});

describe("the leads page", () => {
  it("says so when a score cannot be explained", async () => {
    stubApi({
      "GET /leads": () => ({
        json: [
          {
            pid: "l1",
            display_name: "Ada",
            source: "web",
            status: "new",
            score: 5,
          },
        ],
      }),
      "GET /leads/l1": () => ({ status: 500, json: {} }),
    });
    render(Leads);
    await fireEvent.click(
      await screen.findByRole("button", { name: "Score breakdown" }),
    );
    expect(await screen.findByTestId("action-error")).toBeTruthy();
    expect(screen.queryByTestId("breakdown")).toBeNull();
  });
});

describe("record edits while a save is pending", () => {
  const field = (key: string, value: string) => ({
    key,
    value,
    label: key,
    kind: "text",
    masked: false,
    choices: [],
  });
  const path = "/contacts/c1/custom-fields";
  it("keeps later typing and sends only the remaining edits on the next save", async () => {
    const first = later();
    stubApi({
      [`GET ${path}`]: () => ({ json: [field("note", ""), field("role", "")] }),
      [`PUT ${path}`]: () =>
        sent("PUT", path).length === 1
          ? first.promise
          : { json: [field("note", "later"), field("role", "owner")] },
    });
    render(CustomFields, { kind: "contacts", pid: "c1" });
    const note = (await screen.findByTestId("cf-note")) as HTMLInputElement;
    const save = screen.getByTestId("cf-save") as HTMLButtonElement;
    await fireEvent.input(note, { target: { value: "first" } });
    await fireEvent.input(screen.getByTestId("cf-role"), {
      target: { value: "owner" },
    });
    await fireEvent.click(save);
    expect(save.disabled).toBe(true);
    await fireEvent.input(note, { target: { value: "later" } });
    first.give(json([field("note", "first"), field("role", "owner")]));
    await waitFor(() => expect(save.disabled).toBe(false));
    expect(note.value).toBe("later");
    expect(screen.queryByTestId("cf-saved")).toBeNull();
    await fireEvent.click(save);
    expect(await screen.findByTestId("cf-saved")).toBeTruthy();
    expect(sent("PUT", path).map((c) => c.body)).toEqual([
      { values: { note: "first", role: "owner" } },
      { values: { note: "later" } },
    ]);
    await fireEvent.input(note, { target: { value: "another" } });
    expect(screen.queryByTestId("cf-saved")).toBeNull();
  });

  it("drops a previous record's draft and ignores its late response", async () => {
    const first = later();
    stubApi({
      [`GET ${path}`]: () => ({ json: [field("note", "one")] }),
      [`PUT ${path}`]: () => first.promise,
      "GET /contacts/c2/custom-fields": () => ({
        json: [field("note", "two")],
      }),
    });
    const { rerender } = render(CustomFields, { kind: "contacts", pid: "c1" });
    await fireEvent.input(await screen.findByTestId("cf-note"), {
      target: { value: "draft" },
    });
    await fireEvent.click(screen.getByTestId("cf-save"));
    await rerender({ kind: "contacts", pid: "c2" });
    const next = (await screen.findByDisplayValue("two")) as HTMLInputElement;
    first.give(json([field("note", "draft")]));
    await first.promise;
    await fireEvent.input(next, { target: { value: "new draft" } });
    expect(next.value).toBe("new draft");
    expect(screen.queryByTestId("cf-saved")).toBeNull();
  });
});

describe("the contacts page", () => {
  it("keeps Update bound to the edited view, never the next selection or a new draft", async () => {
    stubApi({
      "GET /views": () => ({
        json: ["a", "b"].map((pid) => ({
          pid,
          mine: true,
          name: pid,
          kind: "contact",
          filter: {},
          sort: null,
          columns: null,
        })),
      }),
      "PUT /views/a": () => ({ json: { pid: "a" } }),
    });
    render(Contacts);
    await screen.findByRole("option", { name: "a" });
    const select = screen.getByTestId("view-select");
    await fireEvent.change(select, { target: { value: "a" } });
    await fireEvent.click(screen.getByTestId("view-edit"));
    await fireEvent.input(screen.getByTestId("view-name"), {
      target: { value: "renamed" },
    });
    await fireEvent.change(select, { target: { value: "b" } });
    expect(screen.queryByTestId("view-replace")).toBeNull();
    await fireEvent.change(select, { target: { value: "a" } });
    await fireEvent.click(screen.getByTestId("view-replace"));
    await waitFor(() => expect(screen.queryByTestId("view-editor")).toBeNull());
    expect(sent("PUT", "/views/a")[0].body).toMatchObject({ name: "renamed" });
    expect(sent("PUT", "/views/b")).toHaveLength(0);
    await fireEvent.click(screen.getByTestId("view-new"));
    expect(screen.queryByTestId("view-replace")).toBeNull();
  });
  it("opens on an address whose query is not valid percent-encoding", async () => {
    address.url = new URL("http://localhost/contacts?%");
    stubApi({});
    render(Contacts);
    expect(await screen.findByTestId("contact-table")).toBeTruthy();
  });
});

describe("the workflows page", () => {
  const workflow = (due: number | null) => ({
    pid: "w1",
    name: "Welcome",
    enabled: true,
    trigger: "contact_created",
    every_minutes: null,
    conditions: { statuses: [], channels: [], account_tiers: [], sources: [] },
    actions: [
      {
        type: "create_task",
        summary: "Call",
        assignee_ref: null,
        due_in_days: due,
      },
    ],
  });

  it("ignores the previous rule's dry run and history", async () => {
    const dry = later();
    const runs = later();
    stubApi({
      "GET /workflows": () => ({
        json: [workflow(0), { ...workflow(0), pid: "w2", name: "Next rule" }],
      }),
      "GET /workflows/w1/runs": () => runs.promise,
      "POST /workflows/w1/dry-run": () => dry.promise,
      "POST /workflows/w2/dry-run": () => ({
        json: { examined: 5, would_fire: 2, samples: [] },
      }),
    });
    render(Workflows);
    await fireEvent.click(await screen.findByText("Welcome"));
    await fireEvent.click(screen.getByTestId("workflow-dry"));
    await fireEvent.click(screen.getByText("Next rule"));
    await fireEvent.click(screen.getByTestId("workflow-dry"));
    expect((await screen.findByTestId("workflow-would-fire")).textContent).toBe(
      "2",
    );
    dry.give(json({ examined: 9, would_fire: 9, samples: [] }));
    runs.give(
      json([
        { pid: "run1", outcome: "ok", reason: "previous rule", steps: [] },
      ]),
    );
    await Promise.all([dry.promise, runs.promise]);
    await fireEvent.input(screen.getByTestId("workflow-name"), {
      target: { value: "next" },
    });
    expect(screen.getByTestId("workflow-would-fire").textContent).toBe("2");
    expect(screen.queryByTestId("workflow-runs")).toBeNull();
  });

  it.each([
    ["today, as 0 days", 0],
    ["no due date, as nothing", null],
    ["later", 3],
  ])("saves a task due %s (A-20)", async (_label, due) => {
    stubApi({
      "GET /workflows": () => ({ json: [workflow(due)] }),
      "PUT /workflows/w1": () => ({ json: workflow(due) }),
    });
    render(Workflows);
    await fireEvent.click(
      await screen.findByRole("button", { name: "Welcome" }),
    );
    await fireEvent.submit(screen.getByTestId("workflow-form"));
    await waitFor(() => expect(sent("PUT", "/workflows/w1")).toHaveLength(1));
    const body = sent("PUT", "/workflows/w1")[0]!.body as {
      actions: { due_in_days: number | null }[];
    };
    expect(body.actions[0]!.due_in_days).toBe(due);
  });
});

describe("the tags panel", () => {
  it("does not save a second change over one still being saved (A-21)", async () => {
    let held = ["A", "B", "C"];
    const first = later();
    stubApi({
      "GET /contacts/c1/tags": () => ({ json: held }),
      "PUT /contacts/c1/tags": (call) => {
        held = (call.body as { tags: string[] }).tags;
        return sent("PUT", "/contacts/c1/tags").length === 1
          ? first.promise
          : { json: held };
      },
    });
    render(Tags, { kind: "contacts", pid: "c1" });
    const remove = (name: string) =>
      screen.getByRole("button", { name: new RegExp(`: ${name}$`) });
    await screen.findByTestId("tag-list");
    await fireEvent.click(remove("A"));
    expect((remove("B") as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByTestId("tag-add") as HTMLButtonElement).disabled).toBe(
      true,
    );
    first.give(json(held));
    await waitFor(() =>
      expect((remove("B") as HTMLButtonElement).disabled).toBe(false),
    );
    await fireEvent.click(remove("B"));
    await waitFor(() => expect(held).toEqual(["C"]));
    // Each change goes with the names it was made from (CRM-T434).
    expect(sent("PUT", "/contacts/c1/tags").map((call) => call.body)).toEqual([
      { tags: ["B", "C"], from: ["A", "B", "C"] },
      { tags: ["C"], from: ["B", "C"] },
    ]);
  });
});

describe("the reports page", () => {
  it("keeps exact minor units for sums, credit, and missing rates", async () => {
    const exact = "9007199254740993";
    const amount = { amount_minor: Number(exact), amount_minor_text: exact };
    const common = {
      as_of: "2026-12-25T00:00:00Z",
      rates: [],
      unconverted: [{ currency: "KWD", ...amount, groups: 1 }],
    };
    stubApi({
      "GET /organization": () => ({ status: 500, json: {} }),
      "POST /reports/run": () => ({
        json: {
          ...common,
          spec: { kind: "deal", measure: "sum_amount", group_by: "stage" },
          rows: [
            {
              group: "Won",
              currency: "USD",
              value: Number(exact),
              value_text: exact,
            },
          ],
        },
      }),
      "GET /attribution": () => ({
        json: {
          ...common,
          deals: 1,
          campaigns: [
            {
              campaign_pid: "c1",
              name: "Sale",
              touches: 1,
              deals: 1,
              credit: [{ currency: "JPY", ...amount }],
            },
          ],
        },
      }),
    });
    const digits = async (id: string) =>
      (await screen.findByTestId(id)).textContent?.replace(/\D/g, "");
    render(Reports);
    await fireEvent.submit(screen.getByTestId("report-form"));
    expect(await digits("report-row")).toContain(exact);
    expect(await digits("report-unconverted")).toContain(exact);
    cleanup();
    render(Attribution);
    await fireEvent.click(screen.getByTestId("attribution-run"));
    expect(await digits("attribution-row")).toContain(exact);
    expect(await digits("attribution-unconverted")).toContain(exact);
  });

  it("restores the rate date after removing the closed-deals filter", async () => {
    stubApi({ "POST /reports/run": () => ({ status: 500, json: {} }) });
    render(Reports);
    const change = (id: string, value: string) =>
      fireEvent.change(screen.getByTestId("report-" + id), {
        target: { value },
      });
    await change("kind", "deal");
    await change("measure", "sum_amount");
    await change("filter-field", "state");
    await fireEvent.input(screen.getByTestId("report-filter-values"), {
      target: { value: "won" },
    });
    await fireEvent.input(screen.getByTestId("report-convert"), {
      target: { value: "EUR" },
    });
    const date = screen.getByTestId("report-rate-date") as HTMLInputElement;
    await fireEvent.input(date, { target: { value: "2026-01-01" } });
    const box = screen.getByTestId("report-close-day") as HTMLInputElement;
    await fireEvent.click(box);
    expect(box.checked).toBe(true);
    await change("filter-field", "");
    expect(box.checked).toBe(false);
    expect(date.disabled).toBe(false);
    await fireEvent.submit(screen.getByTestId("report-form"));
    expect(sent("POST", "/reports/run")[0].body).toMatchObject({
      rate_basis: null,
      rate_date: "2026-01-01",
    });
  });

  it("keeps every filter of a saved report, and shows the ones it cannot edit", async () => {
    const spec = {
      kind: "deal",
      group_by: "stage",
      measure: "count",
      filter: { state: ["won"], currency: ["GBP", "EUR"] },
      from: null,
      to: null,
      convert_to: null,
      rate_date: null,
      rate_basis: null,
    };
    const result = {
      spec,
      as_of: "2026-12-22T09:00:00Z",
      rows: [],
      truncated: false,
      suppressed: 0,
      min_cell_size: 0,
      rates: [],
      unconverted: [],
      note: "",
      time_zone: null,
      fiscal_year_start_month: 1,
      rate_date: null,
    };
    stubApi({
      "GET /reports": () => ({
        json: [{ pid: "r1", name: "Won", spec, shared: false, mine: true }],
      }),
      "GET /reports/r1/run": () => ({ json: result }),
      "POST /reports/r1/run": () => ({ json: result }),
      "POST /reports/run": () => ({ json: result }),
      "GET /organization": () => ({ status: 500, json: {} }),
    });
    render(Reports);
    await fireEvent.click(await screen.findByRole("button", { name: "Won" }));
    const kept = await screen.findByTestId("report-other-filters");
    expect(kept.textContent).toContain("GBP, EUR");
    await fireEvent.submit(screen.getByTestId("report-form"));
    await waitFor(() => expect(sent("POST", "/reports/run")).toHaveLength(1));
    const filter = () =>
      (sent("POST", "/reports/run").at(-1)!.body as { filter: unknown }).filter;
    expect(filter()).toEqual(spec.filter);

    // It can be taken off.
    await fireEvent.click(kept.querySelector("button")!);
    await fireEvent.submit(screen.getByTestId("report-form"));
    await waitFor(() => expect(sent("POST", "/reports/run")).toHaveLength(2));
    expect(filter()).toEqual({ state: ["won"] });
  });
});

describe("a contact's page", () => {
  it("reads the links again after a merge is undone, as after a merge", async () => {
    const contact = {
      pid: "c1",
      person_ref: "person:1",
      account_pid: null,
      owner_ref: null,
      display_name: "Ada",
      given_name: null,
      family_name: null,
      status: "active",
      job_title: null,
      preferred_channel: "email",
      marketing_consent: "unknown",
    };
    stubApi({
      "GET /contacts/c1": () => ({
        json: {
          contact,
          activities: [],
          deals: [],
          tickets: [],
          consent: [],
          truncated: { activities: false, deals: false, tickets: false },
        },
      }),
      "GET /contacts/c1/merges": () => ({
        json: {
          merges: [
            {
              merged_pid: "c2",
              merged_name: "A. Lovelace",
              merged_at: "2026-12-22T09:00:00Z",
              undoable: true,
            },
          ],
        },
      }),
      "GET /contacts/c1/duplicates": () => ({
        json: {
          contact_pid: "c1",
          compared: 0,
          truncated: false,
          duplicates: [],
        },
      }),
      "GET /contacts/c1/external-links": () => ({ json: { links: [] } }),
      "POST /contacts/c2/unmerge": () => ({
        json: {
          restored: {},
          left_behind: {},
          dropped_restored: {},
          fields_cleared: [],
          fields_kept: [],
          consent: { survivor: "", merged_before: "", merged_result: "none" },
        },
      }),
    });
    address.params = { pid: "c1" };
    render(Contact);
    await fireEvent.click(
      await screen.findByRole("button", { name: /^Undo merge/ }),
    );
    await fireEvent.input(await screen.findByTestId("unmerge-reason"), {
      target: { value: "wrong person" },
    });
    const before = sent("GET", "/contacts/c1/external-links").length;
    expect(before).toBeGreaterThan(0);
    await fireEvent.click(screen.getByTestId("unmerge-confirm"));
    await screen.findByTestId("unmerge-done");
    await waitFor(() =>
      expect(sent("GET", "/contacts/c1/external-links").length).toBe(
        before + 1,
      ),
    );
  });
});

describe("a contact marketing is stopped for", () => {
  const page = {
    "GET /contacts/c1": () => ({
      json: {
        contact: {
          pid: "c1",
          person_ref: "person:1",
          account_pid: null,
          owner_ref: null,
          display_name: "Ada",
          given_name: null,
          family_name: null,
          status: "active",
          job_title: null,
          preferred_channel: "email",
          marketing_consent: "granted",
        },
        activities: [],
        deals: [],
        tickets: [],
        consent: [],
        truncated: { activities: false, deals: false, tickets: false },
      },
    }),
    "GET /contacts/c1/merges": () => ({ json: { merges: [] } }),
    "GET /contacts/c1/duplicates": () => ({
      json: {
        contact_pid: "c1",
        compared: 0,
        truncated: false,
        duplicates: [],
      },
    }),
    "GET /contacts/c1/external-links": () => ({ json: { links: [] } }),
  };
  const stop = {
    suppressed: true,
    reason: "do_not_contact",
    since: "2026-12-01T00:00:00Z",
  };
  const PATH = "/contacts/c1/email-suppression";

  it("says why, and a person lifts it only after confirming", async () => {
    let stopped = true;
    stubApi({
      ...page,
      [`GET ${PATH}`]: () => ({
        json: stopped ? stop : { suppressed: false, reason: null, since: null },
      }),
      [`DELETE ${PATH}`]: () => {
        stopped = false;
        return { json: {} };
      },
    });
    address.params = { pid: "c1" };
    const confirmed = vi.fn(() => false);
    vi.stubGlobal("confirm", confirmed);
    render(Contact);
    const panel = await screen.findByTestId("marketing-stop");
    expect(panel.textContent).toContain("asked not to be contacted");
    expect(panel.textContent).toContain("2026");
    expect(panel.textContent).toContain("even if consent is recorded again");

    await fireEvent.click(screen.getByTestId("stop-lift"));
    expect(sent("DELETE", PATH)).toHaveLength(0);

    confirmed.mockReturnValue(true);
    await fireEvent.click(screen.getByTestId("stop-lift"));
    await screen.findByTestId("stop-lifted");
    expect(sent("DELETE", PATH)).toHaveLength(1);
    expect(screen.queryByTestId("marketing-stop")).toBeNull();
  });

  it("keeps the stop on screen when the reader may not lift it", async () => {
    stubApi({
      ...page,
      [`GET ${PATH}`]: () => ({ json: { ...stop, reason: "complaint" } }),
      [`DELETE ${PATH}`]: () => ({ status: 403, json: {} }),
    });
    address.params = { pid: "c1" };
    vi.stubGlobal("confirm", () => true);
    render(Contact);
    await fireEvent.click(await screen.findByTestId("stop-lift"));
    await screen.findByTestId("stop-error");
    expect(screen.getByTestId("marketing-stop").textContent).toContain(
      "reported a message as unwanted",
    );
    expect(screen.queryByTestId("stop-lifted")).toBeNull();
  });

  it("does not pass a failed check off as no stop", async () => {
    stubApi({ ...page, [`GET ${PATH}`]: () => ({ status: 503, json: {} }) });
    address.params = { pid: "c1" };
    render(Contact);
    const said = await screen.findByTestId("stop-unknown");
    expect(said.textContent).toContain("Could not check");
  });
});

describe("the layout", () => {
  it("asks for the unread count again when the inbox changes", async () => {
    let unread = 3;
    stubApi({
      "GET /notifications/unread-count": () => ({ json: { unread } }),
    });
    render(Layout, {
      data: { signedIn: true, demo: false },
      children: createRawSnippet(() => ({ render: () => "<p>page</p>" })),
    } as never);
    await waitFor(() =>
      expect(document.body.textContent).toContain("Notifications (3)"),
    );
    unread = 2;
    inboxChanges.count += 1;
    await waitFor(() =>
      expect(document.body.textContent).toContain("Notifications (2)"),
    );
  });
});

describe("the waiting jobs page (CRM-T384)", () => {
  const job = {
    id: "j1",
    name: "CampaignSendWorker",
    campaign_pid: "c1",
    campaign_name: "Autumn news",
    status: "needs_review",
    attempts: 1,
    reason: "abandoned by its worker",
    queued_at: "2026-12-01T08:00:00Z",
    waiting_since: "2026-12-01T08:05:00Z",
  };
  const list = (jobs: unknown[]) => ({
    json: { read: true, truncated: false, note: "", jobs },
  });
  const posts = () => calls.filter((c) => c.method === "POST");

  it("clears a job only once the person confirms", async () => {
    let jobs: unknown[] = [job];
    stubApi({
      "GET /operations/jobs/waiting": () => list(jobs),
      "POST /operations/jobs/j1/clear": () => {
        jobs = [];
        return { json: { id: "j1", status: "cancelled" } };
      },
    });
    const confirmed = vi.fn(() => false);
    vi.stubGlobal("confirm", confirmed);
    render(Jobs);
    await fireEvent.click(await screen.findByText("Autumn news"));
    const clear = await screen.findByRole("button", { name: "Clear" });
    await fireEvent.click(clear);
    expect(confirmed).toHaveBeenCalledOnce();
    expect(posts()).toEqual([]);

    confirmed.mockReturnValue(true);
    await fireEvent.click(clear);
    await screen.findByTestId("jobs-none");
    expect(posts().map((c) => c.path)).toEqual(["/operations/jobs/j1/clear"]);
    expect(screen.getByTestId("jobs-done").textContent).toContain("cleared");
  });

  it("says why a job cannot be run again, and reads the list afresh", async () => {
    stubApi({
      "GET /operations/jobs/waiting": () => list([job]),
      "POST /operations/jobs/j1/release": () => ({
        status: 422,
        json: { error: "unprocessable", description: "campaign is completed" },
      }),
    });
    render(Jobs);
    await fireEvent.click(await screen.findByText("Autumn news"));
    await fireEvent.click(
      await screen.findByRole("button", { name: "Run again" }),
    );
    const said = await screen.findByTestId("action-error");
    expect(said.textContent).toContain("can no longer be run");
    expect(screen.queryByTestId("jobs-done")).toBeNull();
    await waitFor(() =>
      expect(calls.filter((c) => c.method === "GET")).toHaveLength(2),
    );
  });
});

describe("SLA policies (CRM-T439)", () => {
  const policy = {
    pid: "s1",
    priority: "high",
    first_response_minutes: 60,
    resolution_minutes: 240,
    calendar_pid: null,
    max_wait_minutes: 30,
    wait_limit_action: "escalate",
    escalate_to: "person:p1",
    auto_close_days: 7,
  };
  const type = (id: string, value: string) =>
    fireEvent.input(screen.getByTestId(id), { target: { value } });
  const save = () => fireEvent.submit(screen.getByTestId("sla-form"));

  it("sends only what was changed", async () => {
    stubApi({
      "GET /sla-policies": () => ({ json: [policy] }),
      "PUT /sla-policies/s1": () => ({ json: policy }),
    });
    render(SlaPolicies);
    await fireEvent.click(
      await screen.findByRole("button", { name: "Change" }),
    );
    await type("sla-resolution", "480");
    await type("sla-close", "");
    await save();
    await waitFor(() =>
      expect(sent("PUT", "/sla-policies/s1").map((c) => c.body)).toEqual([
        { resolution_minutes: 480, auto_close_days: null },
      ]),
    );
  });

  it("clears the action and the person with the limit they act on", async () => {
    stubApi({
      "GET /sla-policies": () => ({ json: [policy] }),
      "PUT /sla-policies/s1": () => ({ json: policy }),
    });
    render(SlaPolicies);
    await fireEvent.click(
      await screen.findByRole("button", { name: "Change" }),
    );
    await type("sla-wait", "");
    await save();
    await waitFor(() =>
      expect(sent("PUT", "/sla-policies/s1").map((c) => c.body)).toEqual([
        {
          max_wait_minutes: null,
          wait_limit_action: "flag",
          escalate_to: null,
        },
      ]),
    );
  });

  it("offers only a priority without a policy, and refuses backwards targets itself", async () => {
    stubApi({
      "GET /sla-policies": () => ({ json: [policy] }),
      "POST /sla-policies": () => ({ json: policy }),
    });
    render(SlaPolicies);
    const choice = await screen.findByTestId<HTMLSelectElement>("sla-priority");
    expect([...choice.options].map((o) => o.value)).toEqual([
      "urgent",
      "normal",
      "low",
    ]);
    await type("sla-first", "100");
    await type("sla-resolution", "10");
    await save();
    expect((await screen.findByTestId("sla-error")).textContent).toContain(
      "cannot be due after",
    );
    expect(sent("POST", "/sla-policies")).toEqual([]);

    await type("sla-resolution", "1000");
    await save();
    await waitFor(() =>
      expect(sent("POST", "/sla-policies").map((c) => c.body)).toEqual([
        {
          priority: "urgent",
          first_response_minutes: 100,
          resolution_minutes: 1000,
          max_wait_minutes: null,
          wait_limit_action: "flag",
          escalate_to: null,
          auto_close_days: null,
          calendar_pid: null,
        },
      ]),
    );
  });

  it("asks before it removes a policy, and keeps what was typed when a save fails", async () => {
    const confirmed = vi.spyOn(window, "confirm").mockReturnValue(false);
    stubApi({
      "GET /sla-policies": () => ({ json: [policy] }),
      "PUT /sla-policies/s1": () => ({ status: 403, json: {} }),
    });
    render(SlaPolicies);
    await fireEvent.click(
      await screen.findByRole("button", { name: "Remove" }),
    );
    expect(confirmed).toHaveBeenCalledOnce();
    expect(sent("DELETE", "/sla-policies/s1")).toEqual([]);

    await fireEvent.click(screen.getByRole("button", { name: "Change" }));
    await type("sla-first", "45");
    await save();
    await screen.findByTestId("sla-error");
    expect(screen.getByTestId<HTMLInputElement>("sla-first").value).toBe("45");
  });
});

describe("business calendars (CRM-T441)", () => {
  const day = [{ start: "09:00", end: "17:00" }];
  const calendar = {
    pid: "b1",
    name: "Desk",
    timezone: "Europe/London",
    week: {
      mon: day,
      tue: day,
      wed: [],
      thu: [],
      fri: [],
      sat: [],
      sun: [],
    },
    holidays: ["2026-12-25"],
    in_use: 1,
  };
  const type = (id: string, value: string) =>
    fireEvent.input(screen.getByTestId(id), { target: { value } });
  const save = () => fireEvent.submit(screen.getByTestId("cal-form"));
  const refusal = async () =>
    (await screen.findByTestId("cal-error")).textContent;

  it("replaces a calendar whole, with what was not touched", async () => {
    stubApi({
      "GET /business-calendars": () => ({ json: [calendar] }),
      "PUT /business-calendars/b1": () => ({ json: { pid: "b1" } }),
    });
    render(BusinessCalendars);
    await fireEvent.click(
      await screen.findByRole("button", { name: "Change" }),
    );
    await type("cal-tue", "");
    await type("cal-sat", "10:00-12:00");
    await type("cal-holidays", "2027-01-01\n2026-12-25");
    await save();
    await waitFor(() =>
      expect(sent("PUT", "/business-calendars/b1").map((c) => c.body)).toEqual([
        {
          name: "Desk",
          timezone: "Europe/London",
          week: {
            ...calendar.week,
            tue: [],
            sat: [{ start: "10:00", end: "12:00" }],
          },
          holidays: ["2026-12-25", "2027-01-01"],
        },
      ]),
    );
  });

  it("says what is wrong before it sends anything", async () => {
    stubApi({});
    render(BusinessCalendars);
    await screen.findByTestId("cal-none");
    await type("cal-name", "Desk");
    await type("cal-zone", "UTC");
    await save();
    expect(await refusal()).toContain("At least one day");
    await type("cal-mon", "17:00-09:00");
    await save();
    await waitFor(async () => expect(await refusal()).toMatch(/^Monday: /));
    await type("cal-mon", "09:00-17:00");
    await type("cal-holidays", "25/12/2026");
    await save();
    await waitFor(async () => expect(await refusal()).toContain("2026-12-25"));
    expect(sent("POST", "/business-calendars")).toEqual([]);
  });

  it("says why a calendar in use stays, and keeps a refused one on the form", async () => {
    vi.spyOn(window, "confirm").mockReturnValue(true);
    stubApi({
      "GET /business-calendars": () => ({ json: [calendar] }),
      "DELETE /business-calendars/b1": () => ({ status: 409, json: {} }),
      "PUT /business-calendars/b1": () => ({ status: 422, json: {} }),
    });
    render(BusinessCalendars);
    await fireEvent.click(
      await screen.findByRole("button", { name: "Remove" }),
    );
    expect(await refusal()).toContain("An SLA policy uses");
    await fireEvent.click(screen.getByRole("button", { name: "Change" }));
    await type("cal-zone", "Mars/Olympus");
    await save();
    await waitFor(async () => expect(await refusal()).toContain("time zone"));
    expect(screen.getByTestId<HTMLInputElement>("cal-zone").value).toBe(
      "Mars/Olympus",
    );
  });

  it("is chosen for a policy, and a failed choice is tried again alone", async () => {
    const policy = {
      pid: "s1",
      priority: "high",
      first_response_minutes: 60,
      resolution_minutes: 240,
      calendar_pid: null,
      max_wait_minutes: null,
      wait_limit_action: "flag",
      escalate_to: null,
      auto_close_days: null,
    };
    let refuse = true;
    stubApi({
      "GET /sla-policies": () => ({ json: [policy] }),
      "GET /business-calendars": () => ({ json: [calendar] }),
      "PUT /sla-policies/s1": () => {
        policy.resolution_minutes = 480;
        return { json: policy };
      },
      "PUT /sla-policies/s1/calendar": () =>
        refuse ? { status: 503, json: {} } : { json: policy },
    });
    render(SlaPolicies);
    await fireEvent.click(
      await screen.findByRole("button", { name: "Change" }),
    );
    await type("sla-resolution", "480");
    await fireEvent.change(await screen.findByTestId("sla-clock"), {
      target: { value: "b1" },
    });
    const form = screen.getByTestId("sla-form");
    await fireEvent.submit(form);
    await screen.findByTestId("sla-error");
    expect(screen.getByTestId("sla-row").textContent).toContain("480");
    expect((screen.getByTestId("sla-clock") as HTMLSelectElement).value).toBe(
      "b1",
    );
    refuse = false;
    await fireEvent.submit(form);
    await waitFor(() =>
      expect(sent("PUT", "/sla-policies/s1/calendar")).toHaveLength(2),
    );
    expect(sent("PUT", "/sla-policies/s1").map((c) => c.body)).toEqual([
      { resolution_minutes: 480 },
    ]);
    expect(sent("PUT", "/sla-policies/s1/calendar")[1]!.body).toEqual({
      calendar_pid: "b1",
    });
  });
});

describe("the quotas page", () => {
  it("hides old team figures when a refresh fails after a save", async () => {
    let saved = false;
    stubApi({
      "GET /quotas/teams": () => ({ json: [{ pid: "t1" }] }),
      "GET /quotas/team-attainment": () =>
        saved
          ? { status: 503, json: {} }
          : {
              json: {
                rows: [
                  {
                    team_pid: "t1",
                    name: "Old",
                    members: [],
                    without_quota: [],
                    currencies: [],
                    other_currencies: {},
                  },
                ],
              },
            },
      "PUT /quotas/teams": () => {
        saved = true;
        return { json: {} };
      },
    });
    render(Quotas);
    expect((await screen.findByTestId("team-row")).textContent).toContain(
      "Old",
    );
    await fireEvent.submit(screen.getByTestId("team-form"));
    await screen.findByTestId("team-load-error");
    expect(screen.queryByTestId("team-row")).toBeNull();
  });

  it("is refused as a whole when it would credit a deal the reader may not open (CRM-T445)", async () => {
    stubApi({
      "GET /quotas/attainment": () => ({
        status: 403,
        json: { error: "hidden_deals", description: "written for a developer" },
      }),
    });
    render(Quotas);
    const said = await screen.findByTestId("quota-refused");
    expect(said.textContent).toContain("deals you do not have access to");
    expect(screen.queryByTestId("quota-form")).toBeNull();
    expect(screen.queryByTestId("quota-standing-none")).toBeNull();
  });

  it("says that the standings failed, not that no quota covers today", async () => {
    stubApi({
      "GET /quotas/attainment": () => ({
        status: 403,
        json: { error: "forbidden" },
      }),
    });
    render(Quotas);
    await screen.findByTestId("quota-standing-error");
    expect(screen.queryByTestId("quota-standing-none")).toBeNull();
    expect(screen.queryByTestId("quota-refused")).toBeNull();
    expect(screen.getByTestId("quota-form")).toBeTruthy();
  });
});

describe("the executive page (CRM-T446)", () => {
  const rest = {
    "GET /insights/stale-deals": () => ({
      json: { deals: [], stale_deals: 0, derivation: "" },
    }),
    "GET /insights/pipeline-hygiene": () => ({ json: { findings: [] } }),
    "GET /insights/leadership-outcomes": () => ({ status: 503, json: {} }),
  };
  const window = { from: "2026-12-01T00:00:00Z", to: "2026-12-24T00:00:00Z" };
  const pack = {
    window,
    note: "",
    deals_won: 7,
    deals_lost: 0,
    new_leads: 0,
    tickets_opened: 0,
    tickets_resolved: 0,
    consent_withdrawals: 0,
    won_value_by_currency_minor: {},
    lost_reasons: {},
  };

  it("says why the saved forecasts are not shown and goes on to load the rest", async () => {
    stubApi({
      ...rest,
      "GET /insights/executive": () => ({ json: pack }),
      "GET /insights/forecast-trends": () => ({
        status: 403,
        json: { error: "hidden_deals", description: "written for a developer" },
      }),
      "GET /insights/sla-attainment": () => ({ status: 503, json: {} }),
    });
    render(Executive);
    const said = await screen.findByTestId("exec-trends-refused");
    expect(said.textContent).toContain("Saved forecasts count every deal");
    expect(screen.queryByTestId("exec-trends")).toBeNull();
    expect(screen.getByTestId("exec-tiles").textContent).toContain("7");
    await waitFor(() =>
      expect(sent("GET", "/insights/sla-attainment")).toHaveLength(1),
    );
  });
});
