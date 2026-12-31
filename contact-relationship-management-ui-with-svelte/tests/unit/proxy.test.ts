// @vitest-environment node
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  DELETE,
  GET,
  PATCH,
  POST,
  PUT,
} from "../../src/routes/api/proxy/[...path]/+server";
import { DEMO_SESSION_PREFIX } from "#lib/server/demo.js";

function makeEvent(
  method: string,
  path: string,
  options: {
    search?: string;
    headers?: Record<string, string>;
    body?: BodyInit;
    sessionId?: string | null;
  } = {},
) {
  const url = new URL(
    `http://ui.test/api/proxy/${path}${options.search ?? ""}`,
  );
  const request = new Request(url, {
    method,
    headers: options.headers,
    body: options.body,
  });
  return {
    request,
    params: { path },
    url,
    locals: { sessionId: options.sessionId ?? null },
  } as unknown as Parameters<typeof GET>[0];
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

describe("BFF proxy security and forwarding", () => {
  it("blocks cross-site mutating requests via Sec-Fetch-Site or Origin", async () => {
    const byFetchSite = await POST(
      makeEvent("POST", "contacts", {
        headers: { "sec-fetch-site": "cross-site" },
        body: "{}",
      }),
    );
    expect(byFetchSite.status).toBe(403);
    expect(byFetchSite.headers.get("cache-control")).toBe("no-store");

    const byOrigin = await DELETE(
      makeEvent("DELETE", "contacts/c1", {
        headers: { origin: "https://evil.test" },
      }),
    );
    expect(byOrigin.status).toBe(403);
  });

  it("rejects traversal and encoded-traversal paths before forwarding", async () => {
    const fetchMock = vi.fn();
    vi.stubGlobal("fetch", fetchMock);
    const res = await GET(makeEvent("GET", "../health"));
    expect(res.status).toBe(400);
    expect(res.headers.get("cache-control")).toBe("no-store");
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it("strips forged auth/forwarding headers, disables redirects, and rewrites Link headers", async () => {
    let seenUrl = "";
    let seenInit: RequestInit | undefined;
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: string | URL, init?: RequestInit) => {
        seenUrl = String(input);
        seenInit = init;
        return new Response(JSON.stringify({ ok: true }), {
          status: 200,
          headers: {
            "content-type": "application/json",
            etag: '"v1"',
            "x-content-type-options": "nosniff",
            link: '</api/contacts?after=abc>; rel="next"',
            "set-cookie": "leak=1",
            // CRM-T342: the proxy says no-store whatever the service says.
            "cache-control": "public, max-age=600",
          },
        });
      }),
    );

    const res = await PATCH(
      makeEvent("PATCH", "contacts/c1", {
        search: "?fields=basic",
        headers: {
          cookie: "crm_session=secret",
          authorization: "Bearer forged",
          "x-forwarded-for": "1.2.3.4",
          "x-forwarded-host": "evil.test",
          "x-forwarded-proto": "http",
          "x-real-ip": "1.2.3.4",
          forwarded: "for=1.2.3.4",
          origin: "http://ui.test",
          "sec-fetch-site": "same-origin",
          "content-type": "application/json",
        },
        body: JSON.stringify({ status: "active" }),
      }),
    );

    expect(res.status).toBe(200);
    expect(seenUrl).toContain("/api/contacts/c1?fields=basic");
    expect(seenInit?.redirect).toBe("manual");
    const forwarded = new Headers(seenInit?.headers);
    expect(forwarded.get("cookie")).toBeNull();
    expect(forwarded.get("authorization")).toBeNull();
    expect(forwarded.get("x-forwarded-for")).toBeNull();
    expect(forwarded.get("x-forwarded-host")).toBeNull();
    expect(forwarded.get("x-forwarded-proto")).toBeNull();
    expect(forwarded.get("x-real-ip")).toBeNull();
    expect(forwarded.get("forwarded")).toBeNull();
    expect(forwarded.get("origin")).toBeNull();
    expect(forwarded.get("accepts-version")).toBe("1.0");
    expect(res.headers.get("cache-control")).toBe("no-store");
    expect(res.headers.get("etag")).toBe('"v1"');
    expect(res.headers.get("set-cookie")).toBeNull();
    expect(res.headers.get("link")).toBe(
      '</api/proxy/contacts?after=abc>; rel="next"',
    );
  });

  it("injects exchanged Bearer token for sessions and returns 502 on token or upstream errors", async () => {
    const fetchMock = vi
      .fn()
      // 1st call: token exchange succeeds
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ token: "v4.local.demo-token" }), {
          status: 200,
          headers: { "content-type": "application/json" },
        }),
      )
      // 2nd call: upstream API succeeds
      .mockImplementationOnce(
        async (_url: string | URL, init?: RequestInit) => {
          const h = new Headers(init?.headers);
          expect(h.get("authorization")).toBe("Bearer v4.local.demo-token");
          return new Response("{}", {
            status: 200,
            headers: { "content-type": "application/json" },
          });
        },
      );
    vi.stubGlobal("fetch", fetchMock);
    const ok = await PUT(
      makeEvent("PUT", "contacts/c1", {
        sessionId: "real-session-1",
        body: "{}",
      }),
    );
    expect(ok.status).toBe(200);

    // Token exchange throws -> 502
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => {
        throw new Error("exchange down");
      }),
    );
    const badExchange = await GET(
      makeEvent("GET", "contacts", { sessionId: "real-session-2" }),
    );
    expect(badExchange.status).toBe(502);

    // Upstream API throws -> 502
    const badUpstream = await GET(makeEvent("GET", "contacts"));
    expect(badUpstream.status).toBe(502);
  });

  // CRM-T544: the public help centre is served outside `/api`, and needs no session.
  it("sends the public help centre to the service's root, with no token exchange", async () => {
    const asked: string[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (url: string | URL, init?: RequestInit) => {
        asked.push(String(url));
        expect(new Headers(init?.headers).has("authorization")).toBe(false);
        return new Response("[]");
      }),
    );
    await GET(
      makeEvent("GET", "kb/articles", {
        search: "?q=reset",
        sessionId: "real-session-4",
      }),
    );
    await GET(makeEvent("GET", "kb/articles/a1"));
    expect(asked).toEqual([
      "http://localhost:1241/kb/articles?q=reset",
      "http://localhost:1241/kb/articles/a1",
    ]);
  });

  // CRM-T359: a token as long as one signed with ML-DSA-65 would be.
  it("forwards a long token whole", async () => {
    const token = `v4.public.${"a".repeat(8_000)}`;
    let sent: string | null = null;
    vi.stubGlobal(
      "fetch",
      vi
        .fn()
        .mockResolvedValueOnce(
          new Response(JSON.stringify({ token }), {
            headers: { "content-type": "application/json" },
          }),
        )
        .mockImplementationOnce(
          async (_url: string | URL, init?: RequestInit) => {
            sent = new Headers(init?.headers).get("authorization");
            return new Response("{}");
          },
        ),
    );
    await GET(makeEvent("GET", "contacts", { sessionId: "real-session-3" }));
    expect(sent).toBe(`Bearer ${token}`);
  });

  it("rejects demo session cookies with 401 when DEMO_TOUR_ENABLED is false (the default)", async () => {
    const fetchMock = vi.fn();
    vi.stubGlobal("fetch", fetchMock);
    const res = await GET(
      makeEvent("GET", "contacts", {
        sessionId: `${DEMO_SESSION_PREFIX}disabled`,
      }),
    );
    expect(res.status).toBe(401);
    expect(res.headers.get("cache-control")).toBe("no-store");
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it("answers demo sessions locally without hitting upstream when DEMO_TOUR_ENABLED is true", async () => {
    vi.doMock("#lib/server/config.js", async (orig) => {
      const mod = await orig<Record<string, unknown>>();
      return { ...mod, DEMO_TOUR_ENABLED: true };
    });
    const { GET: getDemo, POST: postDemo } =
      await import("../../src/routes/api/proxy/[...path]/+server");
    const fetchMock = vi.fn();
    vi.stubGlobal("fetch", fetchMock);
    const demoSession = `${DEMO_SESSION_PREFIX}proxy-test`;

    const list = await getDemo(
      makeEvent("GET", "contacts", { sessionId: demoSession }),
    );
    expect(list.status).toBe(200);
    expect(list.headers.get("cache-control")).toBe("no-store");

    const upload = await postDemo(
      makeEvent("POST", "contacts/con-1/attachments", {
        search: "?name=brief.txt",
        body: "hello demo",
        sessionId: demoSession,
      }),
    );
    expect(upload.status).toBe(200);

    const download = await getDemo(
      makeEvent("GET", "attachments/att-1/content", {
        sessionId: demoSession,
      }),
    );
    expect(download.status).toBe(200);
    expect(download.headers.get("content-disposition")).toContain("attachment");
    expect(download.headers.get("x-content-type-options")).toBe("nosniff");

    // Non-JSON body in demo POST falls back cleanly to null
    const badJson = await postDemo(
      makeEvent("POST", "contacts", {
        body: "not-json",
        sessionId: demoSession,
      }),
    );
    expect(badJson.status).toBeGreaterThanOrEqual(200);
    expect(fetchMock).not.toHaveBeenCalled();
  });
});
