// BFF server-side session helpers (never imported by browser code).
//
// The durable session lives in the authentication service; the browser
// holds only an opaque session id in the httpOnly `__Host-mxi_session`
// cookie (see `agents/share/authentication-sessions.md` §6). The SvelteKit
// server reads/sets that cookie and exchanges it for short-lived PASETO
// tokens server-side — the browser never sees a token. Cookie parsing is
// delegated to `axa-sveltekit-bff`.

import {
  CSRF_COOKIE,
  cookieFromResponse,
  parseCookie,
} from "axa-sveltekit-bff";

/** The session's synchroniser token, beside the session cookie (`__Host-mxi_csrf`). The
 *  authentication service sets it at sign-in and requires it back in `X-CSRF-Token` on the token
 *  exchange. Only this server reads it, so it is re-hosted `HttpOnly` like the session. */
export { CSRF_COOKIE };

/** The httpOnly session cookie name (host-locked via the `__Host-` prefix). */
export const SESSION_COOKIE = "__Host-mxi_session";

/** Cookie attributes for `cookies.set` — httpOnly, Secure, host-locked. */
export const SESSION_COOKIE_OPTIONS = {
  path: "/",
  httpOnly: true,
  secure: true,
  sameSite: "lax",
} as const;

/** Extract `__Host-mxi_session` from a single `Set-Cookie` header line. */
export function parseSessionId(setCookie: string): string | null {
  return parseCookie(setCookie, SESSION_COOKIE);
}

/** The synchroniser token a sign-in response set beside the session, if it set one. */
export function csrfFromResponse(response: Response): string | null {
  return cookieFromResponse(response, CSRF_COOKIE);
}

/** Find the session id across all `Set-Cookie` lines of an upstream
 *  response (uses `getSetCookie()` where available). */
export function sessionIdFromResponse(response: Response): string | null {
  return cookieFromResponse(response, SESSION_COOKIE);
}
