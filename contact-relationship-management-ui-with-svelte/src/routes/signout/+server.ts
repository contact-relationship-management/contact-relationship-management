// Sign-out (BFF, PF-T18): best-effort server-side session revocation
// at the authentication service, then clear the httpOnly cookie and
// send the browser home.

import type { RequestHandler } from "./$types";
import { redirect } from "@sveltejs/kit";
import { signout } from "#lib/server/auth.js";
import { endDemoSession, isDemoSession } from "#lib/server/demo.js";
import {
  CSRF_COOKIE,
  SESSION_COOKIE,
  SESSION_COOKIE_OPTIONS,
} from "#lib/server/session.js";

export const POST: RequestHandler = async ({ locals, cookies }) => {
  if (locals.sessionId && isDemoSession(locals.sessionId)) {
    endDemoSession(locals.sessionId);
  } else if (locals.sessionId) {
    await signout(locals.sessionId, locals.csrf);
  }
  cookies.delete(SESSION_COOKIE, SESSION_COOKIE_OPTIONS);
  cookies.delete(CSRF_COOKIE, SESSION_COOKIE_OPTIONS);
  redirect(303, "/");
};
