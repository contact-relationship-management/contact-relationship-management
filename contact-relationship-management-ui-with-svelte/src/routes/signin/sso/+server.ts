// The IdP-initiated sign-in entry point (EV-2,
// `agents/share/authentication-sessions.md` §7a): a plain browser
// navigation (an <a href>, not a fetch) that 303-redirects onward to the
// auth service's `/api/auth/oidc/login`, carrying this app's origin as
// `return_url`. Gated on `PUBLIC_OIDC_SIGNIN_ENABLED` (see `.env.example`).
// Reachable signed-out: the root layout's "/signin" prefix already covers it.

import type { RequestHandler } from "./$types";
import { error, redirect } from "@sveltejs/kit";
import { createSsoHandler } from "axa-sveltekit-bff/kit";
import { PUBLIC_OIDC_SIGNIN_ENABLED } from "$app/env/public";
import { authClient } from "#lib/server/auth.js";

export const GET: RequestHandler = createSsoHandler({
  redirect,
  error,
  enabled: () => PUBLIC_OIDC_SIGNIN_ENABLED === "true",
  auth: authClient,
});
