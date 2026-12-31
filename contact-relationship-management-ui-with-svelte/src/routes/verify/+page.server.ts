// BFF verify flow (server-side; the credential never reaches the
// browser, PF-T18). The emailed magic link lands at `/verify?token=…`.
// Opening the link changes nothing: the page shows a Sign in button, and
// pressing it posts the token to the action here (CRM-T424). The action
// exchanges the single-use token at the authentication service and
// re-hosts the resulting opaque session id, and the session's synchroniser
// token, as httpOnly cookies on THIS origin, then redirects home. No access token is ever exposed to client
// JS, localStorage, or a URL fragment.

import type { Actions, PageServerLoad } from "./$types";
import { redirect } from "@sveltejs/kit";
import {
  CSRF_COOKIE,
  SESSION_COOKIE,
  SESSION_COOKIE_OPTIONS,
  csrfFromResponse,
  sessionIdFromResponse,
} from "#lib/server/session.js";
import { verifyMagicLink } from "#lib/server/auth.js";

// `page.data.title` convention (see `../+layout.svelte`): mirrors this
// route's own <svelte:head><title> so SharePicker gets the right title
// without reading the DOM.
const TITLE = "Sign-in link — Contact Relationship Management";

// Open in federation-only mode too: the authentication service ends single sign-on by sending the
// browser here with a single-use token (CRM-T542). That mode's "no e-mailed links" is the
// authentication service's to enforce (`AUTH_MAGIC_LINK_ENABLED=false`).
export const load: PageServerLoad = ({ url }) => {
  const token = url.searchParams.get("token");
  return token
    ? { token, error: null, title: TITLE }
    : { token: null, error: "missingToken" as const, title: TITLE };
};

export const actions: Actions = {
  default: async ({ request, cookies }) => {
    const token = String((await request.formData()).get("token") ?? "");
    if (!token) return { error: "missingToken" as const };
    // A network-level failure (the authentication service unreachable,
    // timed out, DNS failure, connection reset, …) is a different failure
    // mode from a token the service actively rejected: `fetch` throws
    // rather than resolving with a non-ok `Response`. Uncaught, SvelteKit
    // renders its generic 500 error page instead of this route's own
    // friendly UI (CRM-T24). Caught so the visitor sees an honest "try
    // again" message instead, distinct from "this link is invalid or has
    // expired" (which would misattribute the problem to the token when the
    // real cause is the service being unreachable).
    let upstream: Response;
    try {
      upstream = await verifyMagicLink(token);
    } catch {
      return { error: "serviceUnavailable" as const };
    }
    if (!upstream.ok) return { error: "invalidToken" as const };
    const sid = sessionIdFromResponse(upstream);
    if (!sid) return { error: "noSession" as const };
    cookies.set(SESSION_COOKIE, sid, SESSION_COOKIE_OPTIONS);
    // The session's synchroniser token is kept with it; one left from an earlier session is not.
    const csrf = csrfFromResponse(upstream);
    if (csrf) cookies.set(CSRF_COOKIE, csrf, SESSION_COOKIE_OPTIONS);
    else cookies.delete(CSRF_COOKIE, SESSION_COOKIE_OPTIONS);
    redirect(303, "/");
  },
};
