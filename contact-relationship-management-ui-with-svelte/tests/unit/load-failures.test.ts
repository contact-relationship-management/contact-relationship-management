// A load that fails is shown as a failure, never as an empty list, a zero or "no findings"
// (CRM-T546). A refusal (403) is different: the reader is not shown that part. The pages run over
// the guided tour's sample data, with chosen calls answering 503 or 403.
import { readFileSync, readdirSync } from "node:fs";
import { resolve } from "node:path";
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

import { demoHandle, resetDemo } from "../../src/lib/server/demo";
import Attachments from "#lib/components/Attachments.svelte";
import LinksPanel from "#lib/components/LinksPanel.svelte";
import TagFilter from "#lib/components/TagFilter.svelte";
import Tags from "#lib/components/Tags.svelte";
import Review from "../../src/routes/break-glass/review/+page.svelte";
import Contact from "../../src/routes/contacts/[pid]/+page.svelte";
import Dpo from "../../src/routes/dpo/+page.svelte";
import Engagement from "../../src/routes/engagement/+page.svelte";
import Executive from "../../src/routes/executive/+page.svelte";
import Partners from "../../src/routes/partners/+page.svelte";
import Workflows from "../../src/routes/workflows/+page.svelte";

let failing: Record<string, number> = {};
let asked: string[] = [];

beforeEach(() => {
  resetDemo();
  failing = {};
  asked = [];
  address.url = new URL("http://localhost/");
  address.params = {};
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input), "http://localhost");
      const path = url.pathname.replace(/^\/api\/proxy\//, "");
      asked.push(path);
      const status = failing[path];
      const reply = status
        ? { status, body: { error: "refused_or_down" } }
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

type Case = {
  what: string;
  path: string;
  mount: () => unknown;
  /** Shown when the call fails. */
  error: string;
  /** What would read as "none" or "zero": absent after a failure and after a refusal. */
  emptiness: string[];
  act?: () => Promise<void>;
};

const contact = () => {
  address.params = { pid: "con-1" };
  return render(Contact);
};
const panel = { kind: "contacts" as const, pid: "con-1" };

const cases: Case[] = [
  {
    what: "the contact load",
    path: "insights/contact-load",
    mount: () => render(Engagement),
    error: "contact-load-error",
    emptiness: ["contact-load"],
  },
  {
    what: "the engagement exercises",
    path: "engagement-exercises",
    mount: () => render(Engagement),
    error: "exercises-error",
    emptiness: ["engagement-exercises"],
  },
  {
    what: "the working groups",
    path: "groups",
    mount: () => render(Partners),
    error: "groups-error",
    emptiness: ["working-groups"],
  },
  {
    what: "the leadership outcomes",
    path: "insights/leadership-outcomes",
    mount: () => render(Executive),
    error: "exec-outcomes-error",
    emptiness: ["exec-outcomes-tiles"],
  },
  {
    what: "the pipeline hygiene findings",
    path: "insights/pipeline-hygiene",
    mount: () => render(Executive),
    error: "exec-hygiene-error",
    emptiness: ["exec-hygiene"],
  },
  {
    what: "a workflow's runs",
    path: "workflows/wf-1/runs",
    mount: () => render(Workflows),
    act: async () => {
      const list = await screen.findByTestId("workflow-list");
      await waitFor(() => expect(list.querySelector("button")).not.toBeNull());
      await fireEvent.click(list.querySelector("button")!);
    },
    error: "workflow-runs-error",
    emptiness: ["workflow-no-runs", "workflow-runs"],
  },
  {
    what: "the merge history",
    path: "contacts/con-1/merges",
    mount: contact,
    error: "merges-error",
    emptiness: ["merges"],
  },
  {
    what: "the attachments",
    path: "contacts/con-1/attachments",
    mount: () => render(Attachments, panel),
    error: "att-load-error",
    emptiness: ["att-none", "att-list"],
  },
  {
    what: "the external links",
    path: "contacts/con-1/external-links",
    mount: () => render(LinksPanel, panel),
    error: "links-load-error",
    emptiness: ["links-none", "links"],
  },
  {
    what: "a record's tags",
    path: "contacts/con-1/tags",
    mount: () => render(Tags, panel),
    error: "tags-load-error",
    emptiness: ["tags-none", "tag-list"],
  },
  {
    what: "the tag filter",
    path: "tags",
    mount: () => render(TagFilter),
    error: "tag-filter-error",
    emptiness: ["tag-filter"],
  },
  {
    what: "the supplier support grants",
    path: "support-grants",
    mount: () => render(Review),
    error: "support-grants-load-error",
    emptiness: ["support-grants-counts", "support-grants"],
  },
  {
    what: "the consent profiles",
    path: "consent-profiles",
    mount: () => render(Dpo),
    error: "dpo-profiles-error",
    emptiness: ["dpo-jurisdictions", "dpo-profile-rows"],
  },
  {
    what: "the consent purposes",
    path: "consent-purposes",
    mount: () => render(Dpo),
    error: "dpo-purposes-error",
    emptiness: ["dpo-purposes"],
  },
];

describe.each(cases)("$what", ({ path, mount, act, error, emptiness }) => {
  async function open(status: number) {
    failing = { [path]: status };
    mount();
    await act?.();
    await waitFor(() => expect(asked).toContain(path));
  }

  it("shows a failed load as a failure", async () => {
    await open(503);
    expect((await screen.findByTestId(error)).textContent).toMatch(
      /failed to load: the service could not/i,
    );
    for (const id of emptiness) expect(screen.queryByTestId(id)).toBeNull();
  });

  it("shows nothing of it, and no failure, to a reader who is refused", async () => {
    await open(403);
    // Let the refusal reach the page.
    await new Promise((done) => setTimeout(done, 0));
    expect(screen.queryByTestId(error)).toBeNull();
    for (const id of emptiness) expect(screen.queryByTestId(id)).toBeNull();
  });
});

// The guard for the rest: a page that loads something also says when the load failed.
describe("every loaded resource", () => {
  const root = resolve(__dirname, "../../src");
  const files = (dir: string): string[] =>
    readdirSync(resolve(root, dir), { withFileTypes: true }).flatMap((entry) =>
      entry.isDirectory()
        ? files(`${dir}/${entry.name}`)
        : entry.name.endsWith(".svelte")
          ? [`${dir}/${entry.name}`]
          : [],
    );
  // The header's unread count is a badge: it is absent, not zero, when it cannot be read.
  const quiet = new Set(["routes/+layout.svelte unread"]);

  it("has its failure read by the component that loads it", () => {
    const silent: string[] = [];
    for (const file of [...files("routes"), ...files("lib/components")]) {
      const text = readFileSync(resolve(root, file), "utf8");
      for (const [, name] of text.matchAll(/const (\w+) = resource\b/g))
        if (
          !quiet.has(`${file} ${name}`) &&
          !new RegExp(`\\b${name}\\.error\\b`).test(text)
        )
          silent.push(`${file} ${name}`);
    }
    expect(silent).toEqual([]);
  });
});
