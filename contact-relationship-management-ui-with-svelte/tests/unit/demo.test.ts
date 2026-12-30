// @vitest-environment node
import { readFileSync } from "node:fs";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  COLUMN_NAMES,
  DEMO_EMAIL,
  TEMPLATE_FALLBACKS,
  fiscalLabel,
  MAX_DEMO_SESSIONS,
  demoHandle,
  demoHandleFor,
  demoSessionCount,
  endDemoSession,
  isDemoEmail,
  isDemoSession,
  resetDemo,
  startDemoSession,
  userRef,
} from "../../src/lib/server/demo";

const get = (path: string) => {
  const [p, q] = path.split("?");
  return demoHandle("GET", p!, new URLSearchParams(q ?? ""), null);
};
const post = (path: string, body: unknown = null) =>
  demoHandle("POST", path, new URLSearchParams(), body);

beforeEach(() => resetDemo());

describe("a CRM user is a person: reference (CRM-D18)", () => {
  const id = "3f2c6b7e-0000-4000-8000-000000000001";
  it("reads a legacy worker: reference as person: with the same id", () => {
    expect(userRef(`worker:${id}`)).toBe(`person:${id}`);
    expect(userRef(` worker:${id} `)).toBe(`person:${id}`);
    expect(userRef(`person:${id}`)).toBe(`person:${id}`);
    expect(userRef("organization:x")).toBe("organization:x");
  });
  it("stores a team's legacy members as person:, as the service does", () => {
    const put = demoHandle("PUT", "quotas/teams", new URLSearchParams(), {
      name: "North",
      members: [`worker:${id}`],
    });
    expect(put.status).toBe(200);
    expect((put.body as { members: string[] }).members).toEqual([
      `person:${id}`,
    ]);
  });
});

describe("the guided tour's identity", () => {
  it("accepts only example@example.com, ignoring case and spacing", () => {
    expect(isDemoEmail(DEMO_EMAIL)).toBe(true);
    expect(isDemoEmail("  Example@Example.COM ")).toBe(true);
    expect(isDemoEmail("someone@example.com")).toBe(false);
    expect(isDemoEmail("example@example.com.evil.test")).toBe(false);
  });

  it("recognises only its own session ids", () => {
    expect(isDemoSession(startDemoSession())).toBe(true);
    expect(isDemoSession("a-real-session")).toBe(false);
    expect(isDemoSession(null)).toBe(false);
  });

  it("gives every sign-in a different session id", () => {
    expect(startDemoSession()).not.toBe(startDemoSession());
  });
});

describe("each visitor's own copy of the tour", () => {
  const consent = (sid: string, action: string) =>
    demoHandleFor(
      sid,
      "POST",
      "contacts/con-1/consent",
      new URLSearchParams(),
      {
        action,
      },
    );
  const consentOf = (sid: string) =>
    (
      demoHandleFor(sid, "GET", "contacts/con-1", new URLSearchParams(), null)
        .body as { contact: { marketing_consent: string } }
    ).contact.marketing_consent;

  it("keeps one visitor's writes out of another's", () => {
    const a = startDemoSession();
    const b = startDemoSession();
    const before = consentOf(b);
    consent(a, "withdrawn");
    expect(consentOf(a)).toBe("withdrawn");
    expect(consentOf(b)).toBe(before);
    // ...and out of the default copy that `demoHandle` uses.
    expect(
      (get("contacts/con-1").body as { contact: { marketing_consent: string } })
        .contact.marketing_consent,
    ).toBe(before);
  });

  it("keeps at most MAX_DEMO_SESSIONS copies, dropping the least recently used", () => {
    const first = startDemoSession();
    consent(first, "withdrawn");
    for (let i = 0; i < MAX_DEMO_SESSIONS; i += 1) startDemoSession();
    expect(demoSessionCount()).toBe(MAX_DEMO_SESSIONS);
    // The first copy went, so that visitor starts again from the original data.
    expect(consentOf(first)).not.toBe("withdrawn");
  });

  it("forgets a copy at sign-out", () => {
    const sid = startDemoSession();
    consent(sid, "withdrawn");
    endDemoSession(sid);
    expect(consentOf(sid)).not.toBe("withdrawn");
  });
});

const SAMPLE_ID: Record<string, string> = {
  contacts: "con-1",
  leads: "lead-1",
  campaigns: "camp-1",
  workflows: "wf-1",
  reports: "rep-1",
  deals: "deal-1",
  tickets: "tkt-1",
  articles: "kb-1",
  accounts: "acc-1",
  "engagement-exercises": "ex-1",
  groups: "grp-1",
  "support-grants": "sg-1",
};

describe("every read the UI makes has sample data", () => {
  // Scan the typed API surface so a new endpoint cannot ship without tour data.
  const source = readFileSync("src/lib/api/crm.ts", "utf8");
  const reads = [
    ...source.matchAll(/api(?:All)?\(\s*[`"]([^`"]+)[`"]([^)]{0,80})/g),
  ]
    .filter((m) => !/method:/.test(m[2] ?? ""))
    // A `${…}` straight after a path segment starts a query string; one after
    // a slash is an id.
    .map((m) =>
      m[1]!
        .replace(/([^/])\$\{.*$/, "$1")
        .replace(/\$\{[^}]*\}/g, "x")
        .replace(/\?.*$/, ""),
    )
    .map((p) => p.replace(/^\//, ""))
    // The record kind is a parameter (links work on four kinds): try contacts.
    .map((p) => p.replace(/^x\/x\//, "contacts/x/"))
    // The public help centre names an article one segment further in.
    .map((p) => p.replace(/^kb\/articles\/x/, "kb/articles/kb-1"))
    // A completed campaign has no pre-run preview. Use the draft for this read.
    .map((p) =>
      p.replace(/^campaigns\/x\/preview$/, "campaigns/camp-4/preview"),
    )
    .map((p) =>
      p.replace(
        /^(\w+)\/x/,
        (_, head: string) => `${head}/${SAMPLE_ID[head] ?? "x"}`,
      ),
    );

  it("finds the reads it expects", () => {
    expect(reads.length).toBeGreaterThan(25);
  });

  it.each([...new Set(reads)])("GET /%s answers 200", (path) => {
    const reply = get(path);
    expect(reply.status, JSON.stringify(reply.body)).toBe(200);
  });
});

describe("the sample data hangs together", () => {
  it("the forecast counts the open deals and weights by stage", () => {
    const f = get("forecast").body as {
      open_deals: number;
      totals_minor: { GBP: number };
    };
    expect(f.open_deals).toBe(8);
    expect(f.totals_minor.GBP).toBeGreaterThan(0);
  });

  it("moving a deal to Won updates the forecast and the win rate", () => {
    const before = get("dashboards/sales").body as {
      win_rate: { numerator: number };
    };
    const moved = post("deals/deal-1/stage", { stage_pid: "stg-5" });
    expect(moved.status).toBe(200);
    expect((moved.body as { won: boolean }).won).toBe(true);
    const after = get("dashboards/sales").body as {
      win_rate: { numerator: number };
    };
    expect(after.win_rate.numerator).toBe(before.win_rate.numerator + 1);
    expect((get("forecast").body as { open_deals: number }).open_deals).toBe(7);
  });

  it("refuses to erase a contact with an open deal, and erases one without", () => {
    const before = structuredClone(get("contacts/con-1").body);
    const refused = post("contacts/con-1/erase");
    expect(refused.status).toBe(422);
    expect(get("contacts/con-1").body).toEqual(before);
    const erased = post("contacts/con-4/erase");
    expect(erased.status).toBe(200);
    const row = get("contacts/con-4").body as {
      contact: { display_name: string };
    };
    expect(row.contact.display_name).toBe("Erased contact");
  });

  it("keeps only a read-only placeholder for an erased contact and its merged duplicates", () => {
    const path = "contacts/con-4";
    const edit = (body: unknown) =>
      demoHandle("PUT", path, new URLSearchParams(), body);
    expect(
      edit({
        given_name: "Old",
        family_name: "Name",
        consent_jurisdiction: "XA",
      }).status,
    ).toBe(200);
    expect(
      post("contacts/con-9/merge", {
        into_pid: "con-13",
        reason: "Earlier duplicate",
      }).status,
    ).toBe(200);
    expect(
      post("contacts/con-13/merge", { into_pid: "con-4", reason: "Duplicate" })
        .status,
    ).toBe(200);
    expect(post(path + "/erase").status).toBe(200);
    for (const pid of ["con-4", "con-13", "con-9"]) {
      expect(get("contacts").body).not.toContainEqual(
        expect.objectContaining({ pid }),
      );
      expect(get(`contacts/${pid}`).body).toMatchObject({
        contact: {
          pid,
          display_name: "Erased contact",
          status: "erased",
          marketing_consent: "withdrawn",
          person_ref: "person:00000000-0000-0000-0000-000000000000",
          given_name: null,
          family_name: null,
          consent_jurisdiction: null,
          job_title: null,
          account_pid: null,
          owner_ref: null,
        },
        activities: [],
        deals: [],
        tickets: [],
      });
      expect(
        post(`contacts/${pid}/consent`, { action: "granted" }).status,
      ).toBe(404);
      expect(post(`contacts/${pid}/unmerge`, { reason: "Undo" }).status).toBe(
        404,
      );
    }
    expect(edit({ display_name: "Restored" }).status).toBe(404);
  });

  it("keeps marketing stopped through a new consent until it is lifted", () => {
    const path = "contacts/con-8/email-suppression";
    post("contacts/con-8/consent", { action: "granted" });
    expect(get(path).body).toMatchObject({
      suppressed: true,
      reason: "do_not_contact",
    });
    const lift = () =>
      demoHandle("DELETE", path, new URLSearchParams(), null).status;
    expect(lift()).toBe(200);
    expect(get(path).body).toMatchObject({ suppressed: false, reason: null });
    expect(lift()).toBe(404);
    expect(get("contacts/con-1/email-suppression").body).toMatchObject({
      suppressed: false,
    });
    expect(get("contacts/missing/email-suppression").status).toBe(404);
  });

  it("records consent and resolves a ticket", () => {
    post("contacts/con-9/consent", { action: "granted" });
    expect(
      (get("contacts/con-9").body as { contact: { marketing_consent: string } })
        .contact.marketing_consent,
    ).toBe("granted");
    post("tickets/tkt-1/status", { to: "resolved" });
    const sla = get("dashboards/sla").body as { open_tickets: number };
    expect(sla.open_tickets).toBe(5);
  });

  it("searches articles and runs a scheduled campaign", () => {
    const hits = get("articles?q=forecast").body as unknown[];
    expect(hits).toHaveLength(1);
    const run = post("campaigns/camp-3/run").body as {
      status: string;
      delivered: number;
    };
    expect(run.status).toBe("completed");
    expect(run.delivered).toBeGreaterThan(0);
    expect(post("campaigns/camp-4/run").status).toBe(422);
  });

  it("edits a contact jurisdiction atomically without changing consent and erases it with the contact", () => {
    const path = "contacts/con-4";
    const read = () =>
      (
        get(path).body as {
          contact: {
            consent_jurisdiction?: string | null;
            marketing_consent: string;
            display_name: string;
          };
        }
      ).contact;
    const edit = (body: unknown) =>
      demoHandle("PUT", path, new URLSearchParams(), body);
    const { marketing_consent, display_name } = read();
    expect(edit({ consent_jurisdiction: "XA" }).status).toBe(200);
    expect(
      edit({ consent_jurisdiction: "xx", display_name: "Refused" }).status,
    ).toBe(422);
    expect(edit({ job_title: "Analyst" }).status).toBe(200);
    expect(read()).toMatchObject({
      display_name,
      marketing_consent,
      consent_jurisdiction: "XA",
    });
    expect(edit({ consent_jurisdiction: null }).status).toBe(200);
    expect(read()).toMatchObject({
      marketing_consent,
      consent_jurisdiction: null,
    });
    expect(edit({ consent_jurisdiction: "XB-01" }).status).toBe(200);
    expect(post(path + "/erase").status).toBe(200);
    expect(read().consent_jurisdiction).toBeNull();
  });

  it("previews visible grants by code, excludes stops and rechecks at run time", () => {
    expect(get("campaigns/missing/preview").status).toBe(404);
    expect(get("campaigns/camp-1/preview").status).toBe(422);
    expect(get("campaigns/camp-2/preview").status).toBe(422);
    const make = (extra: object) =>
      (
        post("campaigns", {
          name: "Audience",
          currency: "GBP",
          ...extra,
        }).body as { pid: string }
      ).pid;
    expect(get(`campaigns/${make({})}/preview`).status).toBe(422);
    const other = make({ segment_pid: "seg-1", purpose: "newsletter" });
    expect(get(`campaigns/${other}/preview`).body).toMatchObject({
      count: 0,
      groups: [],
    });
    const pid = make({ segment_pid: "seg-1", consent_jurisdiction: "XB-01" });
    demoHandle("PUT", "contacts/con-1", new URLSearchParams(), {
      consent_jurisdiction: "XA",
    });
    const path = `campaigns/${pid}`;
    expect(get(path + "/preview").body).toMatchObject({
      count: 8,
      suppressed: 1,
      time_zone: "UTC",
      groups: [
        {
          consent_jurisdiction: "XA",
          count: 1,
          basis: "granted",
          regime: "opt_in",
          profile_status: "example",
        },
        {
          consent_jurisdiction: "XB-01",
          count: 7,
          unacknowledged_regime: "implied",
        },
      ],
    });
    expect(post(path + "/status", { to: "scheduled" }).status).toBe(200);
    post("contacts/con-1/consent", { action: "withdrawn" });
    expect(get(path + "/preview").body).toMatchObject({ count: 7 });
    demoHandle(
      "DELETE",
      "contacts/con-8/email-suppression",
      new URLSearchParams(),
      null,
    );
    expect(post(path + "/run").body).toMatchObject({ recipients: 8 });
    expect(get(path + "/preview").status).toBe(422);
  });

  it("accepts only registered demo jurisdictions and leaves a new campaign unset by default", () => {
    for (const code of ["", "xa", "ZZ", "XB-02"]) {
      expect(
        post("campaigns", {
          name: "Unknown",
          currency: "GBP",
          consent_jurisdiction: code,
        }).status,
      ).toBe(422);
    }
    for (const code of ["XA", "XB", "XB-01", null, undefined]) {
      const made = post("campaigns", {
        name: "Draft",
        currency: "GBP",
        ...(code !== undefined ? { consent_jurisdiction: code } : {}),
      }).body as { pid: string };
      const campaigns = get("campaigns").body as {
        pid: string;
        consent_jurisdiction?: string | null;
      }[];
      expect(
        campaigns.find((row) => row.pid === made.pid)?.consent_jurisdiction,
      ).toBe(code ?? null);
    }
  });

  it("keeps a campaign's purpose and unknown-outcome rule, and changes the rule until it stops sending (CRM-T380, CRM-T413)", () => {
    const put = (path: string, body: unknown) =>
      demoHandle("PUT", path, new URLSearchParams(), body);
    const made = post("campaigns", {
      name: "Recall",
      currency: "GBP",
      purpose: "newsletter",
      unknown_outcome: "resend",
    }).body as { pid: string };
    const list = () =>
      get("campaigns").body as {
        pid: string;
        purpose?: string;
        unknown_outcome?: string;
      }[];
    const row = list().find((c) => c.pid === made.pid)!;
    expect(row.purpose).toBe("newsletter");
    expect(row.unknown_outcome).toBe("resend");
    const plain = post("campaigns", { name: "Plain", currency: "GBP" })
      .body as {
      pid: string;
    };
    expect(list().find((c) => c.pid === plain.pid)!.unknown_outcome).toBe(
      "do_not_resend",
    );
    expect(
      post("campaigns", {
        name: "Odd",
        currency: "GBP",
        unknown_outcome: "maybe",
      }).status,
    ).toBe(422);
    expect(
      post("campaigns", { name: "Odd", currency: "GBP", purpose: "care" })
        .status,
    ).toBe(422);

    const changed = put(`campaigns/${made.pid}/unknown-outcome`, {
      unknown_outcome: "do_not_resend",
    });
    expect(changed.status).toBe(200);
    expect(list().find((c) => c.pid === made.pid)!.unknown_outcome).toBe(
      "do_not_resend",
    );
    expect(
      put(`campaigns/${made.pid}/unknown-outcome`, { unknown_outcome: "x" })
        .status,
    ).toBe(422);
    // camp-1 is completed: it sends nothing more.
    expect(
      put("campaigns/camp-1/unknown-outcome", {
        unknown_outcome: "do_not_resend",
      }).status,
    ).toBe(422);
    expect(
      put("campaigns/nope/unknown-outcome", { unknown_outcome: "resend" })
        .status,
    ).toBe(404);
  });

  it("lists one fictitious job waiting for review, which is run again or cleared once", () => {
    const waiting = get("operations/jobs/waiting");
    expect(waiting.status).toBe(200);
    const body = waiting.body as {
      read: boolean;
      truncated: boolean;
      jobs: {
        id: string;
        name: string;
        campaign_name: string;
        args?: unknown;
      }[];
    };
    expect(body.read).toBe(true);
    expect(body.truncated).toBe(false);
    expect(body.jobs).toHaveLength(1);
    expect(body.jobs[0]!.name).toBe("CampaignSendWorker");
    expect(body.jobs[0]!.campaign_name).toBe("Customer webinar series");
    expect(body.jobs[0]!.args).toBeUndefined();
    expect(post("operations/jobs/waiting").status).toBe(404);
    expect(post("operations/jobs/job-1/other").status).toBe(404);
    expect(post("operations/jobs/job-1/release").body).toEqual({
      id: "job-1",
      status: "queued",
    });
    expect(
      (get("operations/jobs/waiting").body as { jobs: unknown[] }).jobs,
    ).toEqual([]);
    expect(post("operations/jobs/job-1/clear").status).toBe(404);
    resetDemo();
    expect(post("operations/jobs/job-1/clear").body).toEqual({
      id: "job-1",
      status: "cancelled",
    });
  });

  it("break-glass needs a real reason, and a grantee cannot review their own", () => {
    expect(post("break-glass", { reason: "short", minutes: 15 }).status).toBe(
      422,
    );
    const made = post("break-glass", {
      reason: "Customer is on the phone and I need to see unmasked values.",
      minutes: 15,
    });
    expect(made.status).toBe(200);
    const pid = (made.body as { pid: string }).pid;
    expect(post(`break-glass/${pid}/review`, { note: "mine" }).status).toBe(
      422,
    );
    expect(
      post("break-glass/bg-2/review", {
        note: "Checked with the account owner.",
      }).status,
    ).toBe(200);
    expect(post("break-glass/bg-2/review", { note: "again" }).status).toBe(422);
  });

  it("answers an unknown path with a 404 problem, not a crash", () => {
    expect(get("nope").status).toBe(404);
    expect(get("contacts/missing").status).toBe(404);
  });

  it("resetDemo restores the original data", () => {
    post("deals/deal-1/stage", { stage_pid: "stg-5" });
    resetDemo();
    expect((get("forecast").body as { open_deals: number }).open_deals).toBe(8);
  });
});

describe("the tour's notifications inbox (CRM-R32)", () => {
  it("lists two unread, marks one read, then the rest", () => {
    expect((get("notifications").body as unknown[]).length).toBe(2);
    expect(get("notifications/unread-count").body).toEqual({
      unread: 2,
      capped: false,
    });
    const read = demoHandle(
      "PUT",
      "notifications/note-1/read",
      new URLSearchParams(),
      null,
    );
    expect(read.status).toBe(200);
    expect((get("notifications?unread=true").body as unknown[]).length).toBe(1);
    expect(post("notifications/read-all").body).toEqual({ marked: 1 });
    expect(
      demoHandle("PUT", "notifications/nope/read", new URLSearchParams(), null)
        .status,
    ).toBe(404);
  });
});

describe("the tour's data is in more than one shape (CRM-T176)", () => {
  const exponent = (code: string) =>
    new Intl.NumberFormat("en", {
      style: "currency",
      currency: code,
    }).resolvedOptions().maximumFractionDigits;

  it("has deals in a zero-exponent and a three-exponent currency, totalled apart", () => {
    const deals = get("deals").body as Array<{ currency: string }>;
    const codes = new Set(deals.map((d) => d.currency));
    expect([...codes].map(exponent)).toEqual(expect.arrayContaining([0, 2, 3]));
    const forecast = get("forecast").body as {
      totals_minor: Record<string, number>;
    };
    expect(Object.keys(forecast.totals_minor).sort()).toEqual([
      "GBP",
      "JPY",
      "KWD",
    ]);
  });

  it("has rates from more than one base", () => {
    const rates = get("fx-rates").body as Array<{ from: string }>;
    expect(new Set(rates.map((r) => r.from)).size).toBeGreaterThanOrEqual(3);
  });

  it("has names in more than one script and order, parts never derived", () => {
    const contacts = get("contacts").body as Array<{
      display_name: string;
      given_name: string | null;
      family_name: string | null;
    }>;
    const scripts = ["Han", "Arabic", "Devanagari", "Latin"].filter((s) =>
      contacts.some((c) =>
        new RegExp(`\\p{Script=${s}}`, "u").test(c.display_name),
      ),
    );
    expect(scripts).toHaveLength(4);
    // Family name first, as stored.
    expect(
      contacts.some(
        (c) => c.family_name && c.display_name.startsWith(c.family_name),
      ),
    ).toBe(true);
    // A name with no parts stored keeps them empty.
    expect(contacts.some((c) => c.given_name === null)).toBe(true);
  });

  it("names amounts in minor units, never pounds times a unit", () => {
    const source = readFileSync("src/lib/server/demo.ts", "utf8");
    expect(source).not.toMatch(/\bpounds\b/);
  });
});

describe("template fallbacks and import columns in the UI's languages (CRM-T169)", () => {
  const service = (path: string) =>
    readFileSync(
      `../contact-relationship-management-service-with-rust/contact-relationship-management-domain/src/rules/${path}`,
      "utf8",
    );

  it("has the service's built-in fallbacks, language by language", () => {
    const source = service("templates.rs");
    const table = source.slice(
      source.indexOf("pub const FALLBACKS"),
      source.indexOf("];", source.indexOf("pub const FALLBACKS")),
    );
    const rows = [...table.matchAll(/"([a-z]{2})",\s*\[([^\]]*)\]/g)].map(
      ([, code, list]) => [
        code!,
        [...list!.matchAll(/"([^"]*)"/g)].map((m) => m[1]!),
      ],
    );
    expect(Object.fromEntries(rows)).toEqual(TEMPLATE_FALLBACKS);
  });

  it("gives the tokens' fallbacks in the language asked for, and none where it has none", () => {
    const de = get("email-templates/tokens?language=de-AT").body as Array<{
      name: string;
      fallback: string | null;
    }>;
    expect(de.find((x) => x.name === "given_name")?.fallback).toBe("zusammen");
    const tr = get("email-templates/tokens?language=tr").body as Array<{
      fallback: string | null;
    }>;
    expect(tr.every((x) => x.fallback === null)).toBe(true);
  });

  it("refuses a template in a language with no built-in fallbacks until it has its own", () => {
    const draft = {
      name: "Turkish",
      language: "tr",
      subject: "{{given_name}} Bey",
      body: "{{unsubscribe_url}}",
    };
    expect(post("email-templates", draft).status).toBe(422);
    expect(
      post("email-templates", {
        ...draft,
        fallbacks: { given_name: "Müşteri" },
      }).status,
    ).toBe(200);
  });

  it("guesses import columns named in other languages, as the service does", () => {
    const preview = post("lead-imports/preview", {
      csv: "Vollständiger Name,E-Mail-Adresse,Firma\nAnna Schmidt,anna@example.org,Muster",
    }).body as { suggested_mapping: Record<string, string | null> };
    expect(preview.suggested_mapping).toEqual({
      display_name: "Vollständiger Name",
      email: "E-Mail-Adresse",
      company: "Firma",
    });
    const source = service("column_names.rs");
    for (const name of Object.values(COLUMN_NAMES).flat())
      expect(source, name).toContain(`"${name}"`);
  });

  it("refuses a repeated mapped header on preview and commit", () => {
    const body = {
      csv: "Name,Name,Email\nA,B,a@example.test",
      mapping: { display_name: "Name", email: "Email" },
      source_note: "Trade show",
      obtained_on: "2026-01-01",
    };
    for (const path of ["lead-imports", "contact-imports", "account-imports"]) {
      expect(post(path + "/preview", body).status).toBe(422);
      expect(post(path, body).status).toBe(422);
    }
  });

  it("checks only an explicitly mapped contact jurisdiction and counts the same rows at commit", () => {
    const csv =
      "Name,Email,Zone\nAda,a@x.test, XB-01 \nGrace,g@x.test,\nMia,m@x.test,xa\nBen,b@x.test,ZZ";
    const mapping = { display_name: "Name", email: "Email" };
    const preview = "contact-imports/preview";
    expect(post(preview, { csv }).body).toMatchObject({
      suggested_mapping: { consent_jurisdiction: null },
    });
    expect(post(preview, { csv, mapping }).body).toMatchObject({
      valid: 4,
      invalid: 0,
    });
    const body = { csv, mapping: { ...mapping, consent_jurisdiction: "Zone" } };
    expect(post(preview, body).body).toMatchObject({ valid: 2, invalid: 2 });
    expect(
      post("contact-imports", {
        ...body,
        source_note: "Test",
        obtained_on: "2026-01-01",
      }).body,
    ).toMatchObject({ created_count: 2, invalid_count: 2 });
    expect(
      post(preview, {
        csv,
        mapping: { ...mapping, consent_jurisdiction: "Missing" },
      }).status,
    ).toBe(422);
  });

  it("reads quoted headers and cells as complete CSV records", () => {
    const csv = [
      '\uFEFFNotes,"Name, as filed",Email',
      '"first line\r\nsecond line","Rivera, Lee ""Kit""",kit@example.test',
      ",,",
      "follow up,,missing@example.test",
    ].join("\r\n");
    for (const path of ["lead-imports", "contact-imports", "account-imports"]) {
      expect(post(path + "/preview", { csv }).body).toMatchObject({
        columns: ["Notes", "Name, as filed", "Email"],
        rows: 2,
      });
      const mapping =
        path === "contact-imports"
          ? { display_name: "Name, as filed", email: "Email" }
          : { display_name: "Name, as filed" };
      expect(post(path + "/preview", { csv, mapping }).body).toMatchObject({
        valid: 1,
        invalid: 1,
        report: [
          { row: 1, name: 'Rivera, Lee "Kit"', status: "valid" },
          { row: 2, name: null, status: "invalid" },
        ],
      });
      expect(
        post(path, {
          csv,
          mapping,
          source_note: "Test",
          obtained_on: "2026-01-01",
        }).body,
      ).toMatchObject({
        row_count: 2,
        created_count: 1,
        invalid_count: 1,
      });
    }
  });

  it("counts logical rows and checks the CSV's byte and row limits", () => {
    const preview = (csv: string) =>
      post("lead-imports/preview", { csv, mapping: { display_name: "Name" } });
    expect(
      preview('Name,Notes\n"Two\nlines",ok\nExtra,cell,here\nGood,ok').body,
    ).toMatchObject({
      valid: 1,
      invalid: 2,
      report: [
        { row: 1, reason: "the name is too long or has a line break" },
        { row: 2, reason: "has 3 columns, the header has 2" },
        { row: 3, name: "Good" },
      ],
    });
    const full = "Name,Note\n" + 'Ada,"a\nb"\n'.repeat(500);
    expect(preview(full).body).toMatchObject({ rows: 500, valid: 500 });
    expect(preview(full + "One,more").status).toBe(422);
    const atLimit = "Name,Note\nAda," + "é".repeat(499_993);
    expect(preview(atLimit).status).toBe(200);
    expect(preview(atLimit + "a").status).toBe(422);
    expect(preview('Name\n"unfinished').status).toBe(422);
    expect(preview(" , , \nA,B,C").status).toBe(422);
  });
});

describe("the organization's calendar (CRM-T171)", () => {
  it("labels fiscal years and quarters from any start month, as the service does", () => {
    expect(fiscalLabel("2026-03", true, 1)).toBe("2026-Q1");
    expect(fiscalLabel("2026-03", true, 4)).toBe("2025/26-Q4");
    expect(fiscalLabel("2026-04", false, 4)).toBe("2026/27");
    expect(fiscalLabel("2026-12", true, 10)).toBe("2026/27-Q1");
    expect(fiscalLabel("2026-06", true, 7)).toBe("2025/26-Q4");
  });

  it("is set and checked, and the reports follow it", () => {
    expect(
      demoHandle("PUT", "settings/organization", new URLSearchParams(), {
        time_zone: "Tokyo",
        fiscal_year_start_month: 4,
      }).status,
    ).toBe(422);
    const set = demoHandle(
      "PUT",
      "settings/organization",
      new URLSearchParams(),
      {
        time_zone: "Asia/Kolkata",
        fiscal_year_start_month: 4,
      },
    );
    expect(set.status).toBe(200);
    const run = post("reports/run", {
      kind: "deal",
      group_by: "created_fiscal_quarter",
      measure: "count",
      filter: {},
    }).body as { time_zone: string; rows: Array<{ group: string }> };
    expect(run.time_zone).toBe("Asia/Kolkata");
    expect(run.rows.map((r) => r.group)).toContain("2026/27-Q3");
  });
});

describe("the stalled deal flag, as the service derives it (CRM-R4, CRM-D20)", () => {
  type Listed = {
    pid: string;
    stalled: boolean;
    last_touched_at: string;
    closed_at: string | null;
  };
  const deals = () => get("deals").body as Listed[];
  const put = (body: unknown) =>
    demoHandle("PUT", "settings/organization", new URLSearchParams(), body);

  it("flags the open deals untouched for the organization's days, and no closed one", () => {
    const stalled = deals()
      .filter((d) => d.stalled)
      .map((d) => d.pid);
    expect(stalled.sort()).toEqual(["deal-4", "deal-6"]);
    expect(deals().some((d) => d.stalled && d.closed_at !== null)).toBe(false);
  });

  it("clears the flag on a stage move, which is a touch", () => {
    const before = Date.now();
    expect(post("deals/deal-6/stage", { stage_pid: "stg-2" }).status).toBe(200);
    const moved = deals().find((d) => d.pid === "deal-6")!;
    expect(moved.stalled).toBe(false);
    expect(Date.parse(moved.last_touched_at)).toBeGreaterThanOrEqual(
      before - 1000,
    );
    expect(deals().find((d) => d.pid === "deal-4")?.stalled).toBe(true);
  });

  it("keeps omitted commercial sender fields, rejects invalid changes and clears on null", () => {
    const base = { time_zone: "UTC", fiscal_year_start_month: 1 };
    const details = {
      sender_name: "商".repeat(200),
      postal_address: "東京\n一丁目",
      contact_link: "help@example.test",
    };
    expect(put({ ...base, ...details }).body).toMatchObject(details);
    for (const invalid of [
      { sender_name: " \n" },
      { postal_address: "商".repeat(342) },
      { contact_link: "x\ny" },
      { contact_link: "x".repeat(501) },
    ]) {
      expect(put({ ...base, ...invalid }).status).toBe(422);
    }
    expect(put(base).body).toMatchObject(details);
    const preview = post("email-templates/preview", {
      subject: "Example",
      body: "<Team> {{unsubscribe_url}}",
      fallbacks: {},
    }).body as { text: string; html: string };
    expect(preview.text).toContain("\n東京\n一丁目\nhelp@example.test");
    expect(preview.html).toContain("&lt;Team&gt;");
    expect(preview.html).toContain("東京<br>\n一丁目");
    expect(put({ ...base, postal_address: null }).body).toMatchObject({
      ...details,
      postal_address: null,
    });
  });

  it("takes N from the organization's settings, checked from 1 to 365, and keeps it when absent", () => {
    expect(
      put({
        time_zone: "UTC",
        fiscal_year_start_month: 1,
        stalled_after_days: 0,
      }).status,
    ).toBe(422);
    expect(
      put({
        time_zone: "UTC",
        fiscal_year_start_month: 1,
        stalled_after_days: 366,
      }).status,
    ).toBe(422);
    expect(
      put({
        time_zone: "UTC",
        fiscal_year_start_month: 1,
        stalled_after_days: 60,
      }).status,
    ).toBe(200);
    expect(deals().filter((d) => d.stalled)).toEqual([]);
    const kept = put({ time_zone: "UTC", fiscal_year_start_month: 1 });
    expect(
      (kept.body as { stalled_after_days: number }).stalled_after_days,
    ).toBe(60);
    expect(
      put({
        time_zone: "UTC",
        fiscal_year_start_month: 1,
        stalled_after_days: 1,
      }).status,
    ).toBe(200);
    expect(
      deals().filter((d) => d.stalled && d.closed_at === null).length,
    ).toBeGreaterThan(2);
  });
});

describe("demo additional routes, groupings, FX unconverted, and error branches", () => {
  beforeEach(() => resetDemo());

  const req = (method: string, path: string, body?: unknown, search = "") =>
    demoHandle(method, path, new URLSearchParams(search), body);

  it("edits deal numeric amounts, account industries, follow-up dates, and record external links", () => {
    expect(req("PUT", "deals/deal-1", { amount_minor: 12345.6 }).status).toBe(
      200,
    );
    expect(
      req("PUT", "accounts/acc-1", { industry: "  Energy  " }).status,
    ).toBe(200);
    expect(req("PUT", "accounts/acc-1", { industry: "   " }).status).toBe(200);

    const fu = (
      req("GET", "insights/followups").body as {
        overdue: { pid: string }[];
      }
    ).overdue[0]!;
    expect(req("PUT", `activities/${fu.pid}`, {}).status).toBe(422);
    expect(
      req("PUT", `activities/${fu.pid}`, { due_on: "not-a-date" }).status,
    ).toBe(422);
    expect(
      req("PUT", `activities/${fu.pid}`, { due_on: "2026-12-01" }).status,
    ).toBe(200);

    expect(req("GET", "accounts/acc-1/external-links").status).toBe(200);
    expect(
      req("POST", "contacts/con-1/external-links", {
        system: "other",
        url: "https://example.test/c1",
        label: "Profile",
      }).status,
    ).toBe(200);
    expect(
      req("POST", "contacts/con-1/merge", {
        into_pid: "con-2",
        reason: "dedup",
      }).status,
    ).toBe(200);
    expect(req("GET", "deals/deal-1/external-links").status).toBe(200);
    expect(req("GET", "leads/lead-1/external-links").status).toBe(200);
  });

  it("rejects closed ticket handover, non-open customer reply, and non-owner view edits", () => {
    expect(req("POST", "tickets/tkt-1/status", { to: "resolved" }).status).toBe(
      200,
    );
    expect(req("POST", "tickets/tkt-1/status", { to: "closed" }).status).toBe(
      200,
    );
    expect(
      req("POST", "tickets/tkt-1/assign", {
        assignee_ref: "person:ada",
        reason: "late",
      }).status,
    ).toBe(422);
    expect(req("POST", "tickets/tkt-1/customer-reply").status).toBe(422);

    const views = req("GET", "views").body as { pid: string; mine: boolean }[];
    const shared = views.find((v) => !v.mine);
    if (shared) {
      expect(req("PUT", `views/${shared.pid}`, { name: "x" }).status).toBe(403);
    }
  });

  it("evaluates every report grouping and handles unconverted FX currencies", () => {
    const specs = [
      { kind: "contact", group_by: "status", measure: "count", filter: {} },
      {
        kind: "contact",
        group_by: "account_tier",
        measure: "count",
        filter: {},
      },
      { kind: "contact", group_by: "owner", measure: "count", filter: {} },
      {
        kind: "contact",
        group_by: "created_month",
        measure: "count",
        filter: {},
      },
      {
        kind: "contact",
        group_by: "created_fiscal_year",
        measure: "count",
        filter: {},
      },
      { kind: "account", group_by: "industry", measure: "count", filter: {} },
      { kind: "deal", group_by: "stage", measure: "count", filter: {} },
      { kind: "deal", group_by: "closed_month", measure: "count", filter: {} },
      {
        kind: "deal",
        group_by: "closed_fiscal_year",
        measure: "count",
        filter: {},
      },
      { kind: "ticket", group_by: "channel", measure: "count", filter: {} },
      { kind: "ticket", group_by: "assignee", measure: "count", filter: {} },
      {
        kind: "ticket",
        group_by: "opened_month",
        measure: "count",
        filter: {},
      },
      {
        kind: "ticket",
        group_by: "opened_fiscal_quarter",
        measure: "count",
        filter: {},
      },
      {
        kind: "ticket",
        group_by: "opened_fiscal_year",
        measure: "count",
        filter: {},
      },
    ];
    for (const spec of specs) {
      expect(req("POST", "reports/run", spec).status).toBe(200);
    }

    // Two FX rates on the same pair trigger latest-rate sorting, and converting to CHF exercises unconverted paths.
    expect(
      req("PUT", "fx-rates", {
        from: "GBP",
        to: "EUR",
        rate: "1.18",
        effective_on: "2025-01-01",
        source: "test",
      }).status,
    ).toBe(200);
    expect(
      req("PUT", "fx-rates", {
        from: "GBP",
        to: "EUR",
        rate: "1.20",
        effective_on: "2026-01-01",
        source: "test",
      }).status,
    ).toBe(200);
    const unconverted = req("POST", "reports/run", {
      kind: "deal",
      group_by: "currency",
      measure: "sum_amount",
      filter: {},
      convert_to: "CHF",
    });
    expect(unconverted.status).toBe(200);
    const datedUnconverted = req("POST", "reports/run", {
      kind: "deal",
      group_by: "currency",
      measure: "sum_amount",
      filter: { state: ["won"] },
      convert_to: "CHF",
      rate_basis: "close_day",
    });
    expect(datedUnconverted.status).toBe(200);
    expect(
      req(
        "GET",
        "accounts/acc-1/clv",
        undefined,
        "convert_to=CHF&rate_basis=close_day",
      ).status,
    ).toBe(200);
  });

  it("exercises quota splits, clawbacks, teams, territories, bridges, and unsupported methods", () => {
    expect(req("GET", "quotas/splits/deal-1").status).toBe(200);
    const wonDeal = (
      req("GET", "deals").body as {
        pid: string;
        won: boolean;
        owner_ref: string | null;
        amount_minor: number | null;
      }[]
    ).find((d) => d.won && d.owner_ref && (d.amount_minor ?? 0) > 10)!;
    expect(
      req("PUT", `quotas/clawbacks/${wonDeal.pid}`, {
        owner_ref: wonDeal.owner_ref,
        amount_minor: 0,
      }).status,
    ).toBe(422);
    expect(
      req("PUT", `quotas/clawbacks/${wonDeal.pid}`, {
        owner_ref: wonDeal.owner_ref,
        amount_minor: (wonDeal.amount_minor ?? 0) + 1000,
      }).status,
    ).toBe(422);
    expect(
      req("PUT", `quotas/clawbacks/${wonDeal.pid}`, {
        owner_ref: wonDeal.owner_ref,
        amount_minor: 5,
        reason: "first",
      }).status,
    ).toBe(200);
    expect(
      req("PUT", `quotas/clawbacks/${wonDeal.pid}`, {
        owner_ref: wonDeal.owner_ref,
        amount_minor: 10,
        reason: "updated",
      }).status,
    ).toBe(200);
    expect(
      req("PUT", "quotas", {
        owner_ref: "person:ada",
        period_from: "2026-01-01",
        period_to: "2026-12-31",
        currency: "GBP",
        amount_minor: 1000,
        plan_pid: "no-such-plan",
      }).status,
    ).toBe(422);
    expect(
      req("PUT", "quotas/teams", { name: "Beta", members: ["person:ada"] })
        .status,
    ).toBe(200);
    expect(
      req("PUT", "quotas/teams", { name: "Alpha", members: ["person:grace"] })
        .status,
    ).toBe(200);
    expect(req("GET", "quotas/teams/attainment").status).toBe(200);
    expect(
      req("PUT", "quotas/territories", {
        name: "North",
        owner_ref: "person:ada",
        accounts: ["acc-1"],
      }).status,
    ).toBe(200);
    expect(
      req("PUT", "quotas/territories", {
        name: "East",
        owner_ref: "person:grace",
        accounts: ["acc-2"],
      }).status,
    ).toBe(200);
    expect(req("GET", "quotas/territories/attainment").status).toBe(200);
    const wf = (req("GET", "workflows").body as { pid: string }[])[0]!;
    expect(req("POST", "bridges/unknown").status).toBe(404);
    expect(req("GET", "no-such-endpoint").status).toBe(404);
    expect(req("PATCH", `workflows/${wf.pid}`).status).toBe(405);
    expect(req("PATCH", "fx-rates").status).toBe(405);
    expect(req("PATCH", "sla-policies/sla-1").status).toBe(405);
    const [desk] = req("GET", "business-calendars").body as {
      pid: string;
      in_use: number;
    }[];
    const { pid: deskPid, in_use, ...hours } = desk!;
    expect(in_use).toBe(0);
    const use = (calendar_pid: string | null, id = "sla-1") =>
      req("PUT", `sla-policies/${id}/calendar`, { calendar_pid }).status;
    expect([use("none"), use(deskPid, "none"), use(deskPid)]).toEqual([
      422, 404, 200,
    ]);
    const deskPath = `business-calendars/${deskPid}`;
    expect(req("DELETE", deskPath).status).toBe(409);
    expect(use(null)).toBe(200);
    expect(req("POST", "business-calendars", hours).status).toBe(422);
    const other = { ...hours, name: "Other", timezone: "UTC" };
    expect(
      req("POST", "business-calendars", { ...other, timezone: "Mars/One" })
        .status,
    ).toBe(422);
    expect(req("POST", "business-calendars", other).status).toBe(200);
    expect(req("PUT", deskPath, hours).status).toBe(200);
    expect(req("PATCH", deskPath).status).toBe(405);
    expect(req("DELETE", deskPath).status).toBe(200);
    expect(req("DELETE", deskPath).status).toBe(404);
    const targets = { first_response_minutes: 60, resolution_minutes: 240 };
    for (const refused of [
      { priority: "urgent", ...targets },
      { priority: "low", first_response_minutes: 0, resolution_minutes: 1 },
      { priority: "low", first_response_minutes: 9, resolution_minutes: 1 },
      { priority: "low", ...targets, wait_limit_action: "resolve" },
      { priority: "low", ...targets, escalate_to: "person:p1" },
    ])
      expect(req("POST", "sla-policies", refused).status).toBe(422);
    const policy = req("POST", "sla-policies", {
      priority: "low",
      ...targets,
      max_wait_minutes: 30,
      wait_limit_action: "escalate",
      escalate_to: "person:p1",
    }).body as { pid: string };
    const path = `sla-policies/${policy.pid}`;
    expect(req("PUT", path, { resolution_minutes: 5 }).status).toBe(422);
    expect(req("PUT", path, { wait_limit_action: "flag" }).body).toMatchObject({
      escalate_to: null,
      max_wait_minutes: 30,
      resolution_minutes: 240,
    });
    expect(req("DELETE", path).status).toBe(200);
    expect(req("DELETE", path).status).toBe(404);
    expect(req("PATCH", "quotas/plans").status).toBe(405);
    expect(req("PATCH", "quotas").status).toBe(405);
  });

  it("handles close-day CLV unconverted currencies, split remainders, and KB article ranking", () => {
    // Set non-divisible amount (101) on an open deal, close it won, and apply a 3-way split
    // to exercise largest-remainder allocation and close-day CLV unconverted aggregation.
    expect(req("PUT", "deals/deal-1", { amount_minor: 101 }).status).toBe(200);
    expect(
      req("POST", "deals/deal-1/stage", { stage_pid: "stg-5" }).status,
    ).toBe(200);
    expect(
      req("PUT", "quotas/splits/deal-1", {
        shares: [
          { owner_ref: "person:ada", share_bps: 3333 },
          { owner_ref: "person:grace", share_bps: 3333 },
          { owner_ref: "person:lin", share_bps: 3334 },
        ],
      }).status,
    ).toBe(200);
    expect(req("GET", "quotas/attainment").status).toBe(200);

    const clv = req(
      "GET",
      "accounts/acc-1/clv",
      undefined,
      "convert_to=CHF&rate_basis=close_day",
    );
    expect(clv.status).toBe(200);
    const clvBody = clv.body as { unconverted: { currency: string }[] };
    expect(clvBody.unconverted.length).toBeGreaterThanOrEqual(1);

    // Update a ticket title to match multiple seeded KB articles and query suggested-articles.
    const kb = req("GET", "kb/articles").body as { title: string }[];
    const words = kb
      .slice(0, 3)
      .map((a) => a.title)
      .join(" ");
    expect(req("PUT", "tickets/tkt-1", { title: words }).status).toBe(200);
    const suggested = req("GET", "tickets/tkt-1/suggested-articles");
    expect(suggested.status).toBe(200);
    expect((suggested.body as unknown[]).length).toBeGreaterThanOrEqual(2);
  });

  it("exercises quota overlaps, team/territory attainment sorting, erase guards, FX multi-date sorting, and 404/405 guards", () => {
    const today = new Date().toISOString().slice(0, 10);
    const year = today.slice(0, 4);

    // 1. Overlapping quotas (422) and split remainder allocation through attainmentRows.
    const deal1 = (
      req("GET", "deals").body as { pid: string; currency: string }[]
    ).find((d) => d.pid === "deal-1")!;
    expect(req("PUT", "deals/deal-1", { amount_minor: 101 }).status).toBe(200);
    expect(
      req("POST", "deals/deal-1/stage", { stage_pid: "stg-5" }).status,
    ).toBe(200);
    expect(
      req("PUT", "quotas/splits/deal-1", {
        shares: [
          { owner_ref: "person:ada", share_bps: 3333 },
          { owner_ref: "person:grace", share_bps: 3333 },
          { owner_ref: "person:lin", share_bps: 3334 },
        ],
      }).status,
    ).toBe(200);
    expect(
      req("PUT", "quotas", {
        owner_ref: "person:ada",
        period_from: `${year}-01-01`,
        period_to: `${year}-12-31`,
        currency: deal1.currency,
        amount_minor: 5000,
      }).status,
    ).toBe(200);
    // Overlapping period for the same worker and currency is refused (422).
    expect(
      req("PUT", "quotas", {
        owner_ref: "person:ada",
        period_from: `${year}-06-01`,
        period_to: `${year}-12-31`,
        currency: deal1.currency,
        amount_minor: 2000,
      }).status,
    ).toBe(422);
    // Also give person:grace a quota in a different currency so team-attainment records other_currencies.
    const otherCurrency = deal1.currency === "USD" ? "EUR" : "USD";
    expect(
      req("PUT", "quotas", {
        owner_ref: "person:grace",
        period_from: `${year}-01-01`,
        period_to: `${year}-12-31`,
        currency: otherCurrency,
        amount_minor: 5000,
      }).status,
    ).toBe(200);
    expect(
      req("GET", "quotas/attainment", undefined, `at=${today}`).status,
    ).toBe(200);

    // 2. Multiple teams and territories + duplicate territory account (422).
    expect(
      req("PUT", "quotas/teams", {
        name: "Zulu Team",
        members: ["person:grace"],
      }).status,
    ).toBe(200);
    expect(
      req("PUT", "quotas/teams", {
        name: "Alpha Team",
        members: ["person:ada"],
      }).status,
    ).toBe(200);
    expect(
      req("GET", "quotas/team-attainment", undefined, `at=${today}`).status,
    ).toBe(200);

    expect(
      req("PUT", "quotas/territories", {
        name: "South",
        owner_ref: "person:ada",
        accounts: ["acc-1"],
      }).status,
    ).toBe(200);
    expect(
      req("PUT", "quotas/territories", {
        name: "North",
        owner_ref: "person:grace",
        accounts: ["acc-2"],
      }).status,
    ).toBe(200);
    // Assigning an account already in another territory is refused (422).
    expect(
      req("PUT", "quotas/territories", {
        name: "West",
        owner_ref: "person:lin",
        accounts: ["acc-1"],
      }).status,
    ).toBe(422);
    expect(req("GET", "quotas/territory-attainment").status).toBe(200);

    // 3. Multi-date FX rate sorting + multi-currency close_day & as-of unconverted report sorting.
    // Seeded deals hold GBP, JPY, and KWD: set two GBP->CHF dates and one JPY->CHF date,
    // leaving KWD unrated, and also query AUD with no rates so all three currencies are unconverted.
    expect(
      req("PUT", "fx-rates", {
        from: "GBP",
        to: "CHF",
        rate: "1.10",
        effective_on: "2020-01-01",
        source: "test",
      }).status,
    ).toBe(200);
    expect(
      req("PUT", "fx-rates", {
        from: "GBP",
        to: "CHF",
        rate: "1.12",
        effective_on: "2021-01-01",
        source: "test",
      }).status,
    ).toBe(200);
    expect(
      req("PUT", "fx-rates", {
        from: "JPY",
        to: "CHF",
        rate: "0.006",
        effective_on: "2020-01-01",
        source: "test",
      }).status,
    ).toBe(200);
    // Mark all open deals won (including deal-2 in JPY, deal-5 in KWD, and unlinked deal-7)
    // so GBP, JPY, and KWD all appear in close_day reports, acc-2 CLV, and unassigned territory revenue.
    for (const d of req("GET", "deals").body as {
      pid: string;
      won: boolean;
      closed_at: string | null;
    }[]) {
      if (!d.closed_at) {
        req("POST", `deals/${d.pid}/stage`, { stage_pid: "stg-5" });
      }
    }
    expect(req("GET", "quotas/territory-attainment").status).toBe(200);
    expect(
      req("POST", "reports/run", {
        kind: "deal",
        group_by: "stage",
        measure: "sum_amount",
        filter: { state: ["won"] },
        convert_to: "CHF",
        rate_basis: "close_day",
      }).status,
    ).toBe(200);
    // Target AUD with no rates leaves multiple currencies (GBP, JPY, KWD) unconverted and sorted.
    expect(
      req("POST", "reports/run", {
        kind: "deal",
        group_by: "stage",
        measure: "sum_amount",
        filter: {},
        convert_to: "AUD",
      }).status,
    ).toBe(200);
    expect(
      req("POST", "reports/run", {
        kind: "deal",
        group_by: "stage",
        measure: "sum_amount",
        filter: { state: ["won"] },
        convert_to: "AUD",
        rate_basis: "close_day",
      }).status,
    ).toBe(200);
    // Close-day CLV on acc-2 (holds both GBP and JPY won deals via con-3) exercises rates & unconverted sort.
    expect(
      req(
        "GET",
        "accounts/acc-2/clv",
        undefined,
        "convert_to=CHF&rate_basis=close_day",
      ).status,
    ).toBe(200);
    expect(
      req(
        "GET",
        "accounts/acc-2/clv",
        undefined,
        "convert_to=AUD&rate_basis=close_day",
      ).status,
    ).toBe(200);
    // Advance clock 400 days so seeded won deals fall into the prior-year CLV retention bucket.
    vi.useFakeTimers();
    try {
      vi.setSystemTime(Date.now() + 400 * 86_400_000);
      expect(req("GET", "accounts/acc-2/clv").status).toBe(200);
    } finally {
      vi.useRealTimers();
    }

    // 4. Erasing a contact with no open deals but an open ticket is refused (422, open-ticket guard).
    const contacts = req("GET", "contacts").body as { pid: string }[];
    let refusedErase = false;
    for (const c of contacts) {
      const detail = req("GET", `contacts/${c.pid}`).body as {
        tickets?: { status: string }[];
      };
      if (
        detail.tickets?.some(
          (t) => t.status === "open" || t.status === "pending",
        )
      ) {
        const res = req("POST", `contacts/${c.pid}/erase`);
        expect(res.status).toBe(422);
        expect(JSON.stringify(res.body)).toContain("open ticket");
        refusedErase = true;
        break;
      }
    }
    expect(refusedErase).toBe(true);

    // 5. Remaining 404/405 guards across sub-routers.
    expect(req("GET", "insights/no-such-insight").status).toBe(404);
    expect(req("DELETE", "break-glass").status).toBe(404);
    expect(req("DELETE", "kb/articles/kb-1").status).toBe(404);
    expect(req("PATCH", "commission-plans").status).toBe(405);
    const rep = (req("GET", "reports").body as { pid: string }[])[0]!;
    expect(req("PATCH", `reports/${rep.pid}`).status).toBe(405);
    const cf = (req("GET", "custom-fields").body as { pid: string }[])[0]!;
    expect(req("PATCH", `custom-fields/${cf.pid}`).status).toBe(405);
    expect(req("PATCH", "contacts/con-1/custom-fields").status).toBe(405);
    const tpl = (req("GET", "email-templates").body as { pid: string }[])[0]!;
    expect(req("PATCH", `email-templates/${tpl.pid}`).status).toBe(405);
  });
});

describe("answers counted by days name the zone they are counted in (CRM-T383)", () => {
  it("the tour counts in UTC and says so", () => {
    expect((get("attribution").body as { time_zone: string }).time_zone).toBe(
      "UTC",
    );
    expect(
      (get("insights/kb-deflection?days=30").body as { time_zone: string })
        .time_zone,
    ).toBe("UTC");
    for (const path of [
      "quotas/attainment",
      "quotas/team-attainment",
      "quotas/territory-attainment",
    ])
      expect((get(path).body as { time_zone: string }).time_zone, path).toBe(
        "UTC",
      );
  });
});
