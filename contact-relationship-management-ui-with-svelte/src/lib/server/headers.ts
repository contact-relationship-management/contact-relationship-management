// Security response headers for every UI response (CRM-T33). Pure so
// vitest can pin the set; applied in `hooks.server.ts`. Built on
// `axa-sveltekit-bff`'s `SECURITY_HEADERS`. The Content-Security-Policy
// itself comes from SvelteKit's `kit.csp` so it can hash the framework's
// inline bootstrap script.

import { SECURITY_HEADERS as BFF_SECURITY_HEADERS } from "axa-sveltekit-bff";

export const SECURITY_HEADERS: Readonly<Record<string, string>> = {
  ...BFF_SECURITY_HEADERS,
  "Strict-Transport-Security": "max-age=63072000; includeSubDomains",
  // `same-origin`, not `no-referrer`: with `no-referrer` Chrome sends
  // `Origin: null` on a plain same-origin form POST (the Sign out button), and
  // SvelteKit's CSRF check then refuses it with 403. Nothing is sent to other
  // sites either way.
  "Referrer-Policy": "same-origin",
};
