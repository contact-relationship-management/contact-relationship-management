// Signing in, reading, and signing out against a stand-in authentication service that behaves as
// the real one does: a session carries a synchroniser token, delivered in `__Host-mxi_csrf` beside
// the session cookie, and the token exchange answers 403 without it in `X-CSRF-Token` (CRM-T540).
// The UI server's own handlers run, joined by one cookie jar, as a browser would join them.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { actions as verify } from "../../src/routes/verify/+page.server";
import { GET } from "../../src/routes/api/proxy/[...path]/+server";
import { POST as signOut } from "../../src/routes/signout/+server";
import { handle } from "../../src/hooks.server";

vi.mock("$app/env/public", () => ({
  PUBLIC_FEDERATION_ONLY: "",
  PUBLIC_OIDC_SIGNIN_ENABLED: "",
}));

const SID = "session-1";
const CSRF = "synchroniser-1";

type Seen = { path: string; authorization: string | null };

/** The authentication service and the CRM service, behind the platform's `fetch`. */
function stubServices() {
  const seen: Seen[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = new URL(String(input)).pathname;
      const headers = new Headers(init?.headers);
      seen.push({ path, authorization: headers.get("authorization") });
      if (path.startsWith("/api/auth/magic-link/")) {
        const reply = new Headers();
        reply.append(
          "set-cookie",
          `__Host-mxi_session=${SID}; HttpOnly; Secure; SameSite=Lax; Path=/`,
        );
        reply.append(
          "set-cookie",
          `__Host-mxi_csrf=${CSRF}; Secure; SameSite=Lax; Path=/`,
        );
        return new Response("{}", { headers: reply });
      }
      if (path === "/api/auth/token") {
        if (headers.get("cookie") !== `__Host-mxi_session=${SID}`) {
          return new Response(null, { status: 401 });
        }
        if (headers.get("x-csrf-token") !== CSRF) {
          return new Response(null, { status: 403 });
        }
        return Response.json({ token: "v4.public.minted" });
      }
      return Response.json([]);
    }),
  );
  return seen;
}

/** The browser's cookies for the UI's origin. */
function jar() {
  const held = new Map<string, string>();
  const options = new Map<string, Record<string, unknown>>();
  return {
    held,
    options,
    cookies: {
      get: (name: string) => held.get(name),
      set: (name: string, value: string, o: Record<string, unknown>) => {
        held.set(name, value);
        options.set(name, o);
      },
      delete: (name: string) => {
        held.delete(name);
      },
    },
  };
}

/** `locals` as the server hook fills them from those cookies. */
async function localsFrom(cookies: ReturnType<typeof jar>["cookies"]) {
  const locals = {} as App.Locals;
  await handle({
    event: {
      cookies,
      locals,
      request: new Request("http://ui.test/"),
    },
    resolve: () => Promise.resolve(new Response()),
  } as unknown as Parameters<typeof handle>[0]);
  return locals;
}

async function signIn(cookies: ReturnType<typeof jar>["cookies"]) {
  const body = new FormData();
  body.set("token", "a-link-token");
  await expect(
    verify.default!({
      request: new Request("http://ui.test/verify", { method: "POST", body }),
      cookies,
    } as unknown as Parameters<NonNullable<typeof verify.default>>[0]),
  ).rejects.toMatchObject({ status: 303, location: "/" });
}

const read = async (cookies: ReturnType<typeof jar>["cookies"]) =>
  GET({
    request: new Request("http://ui.test/api/proxy/contacts"),
    params: { path: "contacts" },
    url: new URL("http://ui.test/api/proxy/contacts"),
    locals: await localsFrom(cookies),
  } as unknown as Parameters<typeof GET>[0]);

describe("a session at an authentication service that requires its synchroniser token", () => {
  let seen: Seen[];
  beforeEach(() => {
    seen = stubServices();
  });
  afterEach(() => vi.unstubAllGlobals());

  it("reads the service with a bearer after signing in by link", async () => {
    const browser = jar();
    await signIn(browser.cookies);
    seen.length = 0;
    await read(browser.cookies);
    expect(seen.at(-1)).toEqual({
      path: "/api/contacts",
      authorization: "Bearer v4.public.minted",
    });
  });

  it("keeps the token where page scripts cannot read it", async () => {
    const browser = jar();
    await signIn(browser.cookies);
    expect(browser.held.get("__Host-mxi_csrf")).toBe(CSRF);
    expect(browser.options.get("__Host-mxi_csrf")).toMatchObject({
      httpOnly: true,
      secure: true,
      path: "/",
      sameSite: "lax",
    });
  });

  it("revokes the session at the authentication service on sign-out", async () => {
    const browser = jar();
    await signIn(browser.cookies);
    seen.length = 0;
    await expect(
      signOut({
        cookies: browser.cookies,
        locals: await localsFrom(browser.cookies),
      } as unknown as Parameters<typeof signOut>[0]),
    ).rejects.toMatchObject({ status: 303, location: "/" });
    expect(seen).toContainEqual({
      path: "/api/auth/signout",
      authorization: "Bearer v4.public.minted",
    });
    expect([...browser.held.keys()]).toEqual([]);
  });
});
