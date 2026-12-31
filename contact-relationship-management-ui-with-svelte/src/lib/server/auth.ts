// BFF server-side calls to the authentication service (never bundled into
// the browser). Backed by `axa-sveltekit-bff`'s `createAuthClient` (with
// bounded timeouts, `AuthUnavailable` outage classification, and
// `X-CSRF-Token` support); the browser never sees an access token.

import { createAuthClient } from "axa-sveltekit-bff";
import { AUTH_API_URL } from "./config";
import { SESSION_COOKIE } from "./session";

type FetchFn = typeof fetch;

// Each call defaults to the platform's `fetch`. Do not pass SvelteKit's event `fetch`: on a request
// to another origin it sets `Origin` to this UI, and a service on axa 0.13 refuses a write whose
// `Origin` is not its own host when there is no `Sec-Fetch-Site` (CRM-T240, as CRM-T237 found in
// the API proxy). The parameter is there for tests.
const platformFetch: FetchFn = (input, init) => globalThis.fetch(input, init);

/** Shared `axa-sveltekit-bff` auth client bound to `AUTH_API_URL`. */
export const authClient = createAuthClient(() => AUTH_API_URL, {
  sessionCookie: SESSION_COOKIE,
});

/** Consume a magic-link token; returns the raw upstream response so the
 *  caller can read the `Set-Cookie` that establishes the session. */
export function verifyMagicLink(
  token: string,
  fetchFn: FetchFn = platformFetch,
): Promise<Response> {
  return authClient.verifyMagicLink(fetchFn, token);
}

/** Request a magic link for an existing account, telling the auth service
 *  to return to THIS app's `/verify` (per-app login). `false` when the
 *  service refuses or cannot be reached, so the page says it failed. */
export async function requestMagicLink(
  email: string,
  returnUrl: string,
  _locale?: string,
  fetchFn: FetchFn = platformFetch,
): Promise<boolean> {
  try {
    return await authClient.requestMagicLink(fetchFn, email, returnUrl);
  } catch {
    return false;
  }
}

/** Exchange the opaque session id for a short-lived PASETO (server-to-
 *  server; sends the session as a `Cookie` header and its synchroniser token
 *  as `X-CSRF-Token`). `null` if the service refuses the session. */
export function exchangeToken(
  sid: string,
  csrf: string | null,
  fetchFn: FetchFn = platformFetch,
): Promise<string | null> {
  return authClient.exchangeToken(fetchFn, sid, csrf);
}

/** Revoke the session server-side (best-effort) before the cookie clear:
 *  an unreachable auth service must not stop the sign-out. */
export async function signout(
  sid: string,
  csrf: string | null,
  fetchFn: FetchFn = platformFetch,
): Promise<void> {
  try {
    await authClient.signout(fetchFn, sid, csrf);
  } catch {
    // Best-effort: the cookie is cleared either way.
  }
}

/**
 * The auth service's OIDC login URL (EV-2, `authentication-sessions.md`
 * §7a). A BROWSER NAVIGATION target, not a BFF `fetch`: the browser itself
 * must visit the identity provider and come back to `originForReturn`.
 */
export function oidcLoginUrl(originForReturn: string): string {
  return authClient.oidcLoginUrl(originForReturn);
}
