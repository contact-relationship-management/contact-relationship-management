// Unit tests for the /verify BFF: opening the page spends nothing, and the
// action does the exchange (CRM-T424; before it, the exchange ran in
// `load`). Both are plain functions, so this is the cheapest way to pin
// the error branches without standing up a whole Playwright +
// stub-auth-server harness. See `+page.server.ts`'s own comments.
import { cleanup, render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

const mockEnv: { PUBLIC_FEDERATION_ONLY?: string } = {};

vi.mock("$app/env/public", () => ({
  get PUBLIC_FEDERATION_ONLY() {
    return mockEnv.PUBLIC_FEDERATION_ONLY;
  },
}));

import { actions, load } from "../../src/routes/verify/+page.server";
import Verify from "../../src/routes/verify/+page.svelte";

const TITLE = "Sign-in link — Contact Relationship Management";
const cookies = { set: vi.fn(), delete: vi.fn() };

const open = (query: string) =>
  load({
    url: new URL(`http://localhost/verify${query}`),
    cookies,
  } as unknown as Parameters<typeof load>[0]);

function press(token?: string) {
  const body = new FormData();
  if (token !== undefined) body.set("token", token);
  return actions.default!({
    request: new Request("http://localhost/verify", { method: "POST", body }),
    cookies,
  } as unknown as Parameters<NonNullable<typeof actions.default>>[0]);
}

// The action calls the authentication service with the platform's `fetch`, not the event's
// (CRM-T240), so each test stubs the global one.
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  cookies.set.mockClear();
  cookies.delete.mockClear();
  delete mockEnv.PUBLIC_FEDERATION_ONLY;
});

describe("verify load", () => {
  it("returns missingToken when no token is present", async () => {
    expect(await open("")).toEqual({
      token: null,
      error: "missingToken",
      title: TITLE,
    });
  });

  it("hands the token to the page, and neither calls the service nor signs in", async () => {
    const upstream = vi.fn().mockResolvedValue(
      new Response(null, {
        headers: { "set-cookie": "__Host-mxi_session=opaque; Secure" },
      }),
    );
    vi.stubGlobal("fetch", upstream);
    expect(await open("?token=abc")).toEqual({
      token: "abc",
      error: null,
      title: TITLE,
    });
    expect(upstream).not.toHaveBeenCalled();
    expect(cookies.set).not.toHaveBeenCalled();
  });

  // The authentication service ends single sign-on by sending the browser here (CRM-T542).
  it("stays open in federation-only mode, for the single sign-on callback", async () => {
    mockEnv.PUBLIC_FEDERATION_ONLY = "true";
    expect(await open("?token=abc")).toEqual({
      token: "abc",
      error: null,
      title: TITLE,
    });
  });
});

describe("verify action", () => {
  it("returns missingToken, with no call, when the form has none", async () => {
    const upstream = vi.fn();
    vi.stubGlobal("fetch", upstream);
    expect(await press()).toEqual({ error: "missingToken" });
    expect(upstream).not.toHaveBeenCalled();
  });

  // A network-level failure (fetch rejects) must not propagate out of the
  // action — it must resolve to a friendly error state instead (CRM-T24).
  it("returns serviceUnavailable when the upstream fetch rejects", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn().mockRejectedValue(new Error("fetch failed")),
    );
    expect(await press("abc")).toEqual({ error: "serviceUnavailable" });
  });

  it("returns invalidToken when the upstream responds not-ok", async () => {
    const upstream = vi
      .fn()
      .mockResolvedValue(new Response(null, { status: 401 }));
    vi.stubGlobal("fetch", upstream);
    expect(await press("abc")).toEqual({ error: "invalidToken" });
    expect(upstream).toHaveBeenCalledOnce();
    expect(cookies.set).not.toHaveBeenCalled();
  });

  it("reports an upstream success that omitted its session cookie", async () => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response(null)));
    expect(await press("abc")).toEqual({ error: "noSession" });
    expect(cookies.set).not.toHaveBeenCalled();
  });

  it("sets the host-only cookie and redirects after a valid exchange", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn().mockResolvedValue(
        new Response(null, {
          headers: {
            "set-cookie": "__Host-mxi_session=opaque; Secure; HttpOnly",
          },
        }),
      ),
    );
    await expect(press("abc")).rejects.toMatchObject({
      status: 303,
      location: "/",
    });
    expect(cookies.set).toHaveBeenCalledWith(
      "__Host-mxi_session",
      "opaque",
      expect.objectContaining({ httpOnly: true, secure: true, path: "/" }),
    );
    // No synchroniser token came with this session, so none is left from an earlier one.
    expect(cookies.delete).toHaveBeenCalledWith(
      "__Host-mxi_csrf",
      expect.anything(),
    );
  });

  it("signs in from the single sign-on callback in federation-only mode", async () => {
    mockEnv.PUBLIC_FEDERATION_ONLY = "true";
    vi.stubGlobal(
      "fetch",
      vi.fn().mockResolvedValue(
        new Response(null, {
          headers: { "set-cookie": "__Host-mxi_session=opaque; Secure" },
        }),
      ),
    );
    await expect(press("abc")).rejects.toMatchObject({
      status: 303,
      location: "/",
    });
    expect(cookies.set).toHaveBeenCalledWith(
      "__Host-mxi_session",
      "opaque",
      expect.anything(),
    );
  });
});

describe("the sign-in link page", () => {
  it("asks for a press, and posts the token rather than spending it on opening", () => {
    render(Verify, {
      data: { token: "abc", error: null, title: "", signedIn: false },
      form: null,
    } as never);
    const form = screen.getByTestId("verify-form") as HTMLFormElement;
    expect(form.method).toBe("post");
    expect(form.getAttribute("action")).toBe("/verify");
    expect(new FormData(form).get("token")).toBe("abc");
    expect(screen.getByRole("button", { name: "Sign in" })).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it.each([
    ["missingToken", /missing its token/, false],
    ["serviceUnavailable", /could not reach/, true],
    ["invalidToken", /invalid or has expired/, false],
  ])("explains %s", (error, words, again) => {
    render(Verify, {
      data: { token: "abc", error: null, title: "", signedIn: false },
      form: { error },
    } as never);
    expect(screen.getByRole("alert").textContent).toMatch(words);
    // The link is still good only when the service was not reached.
    expect(screen.queryByTestId("verify-form") !== null).toBe(again);
  });
});
