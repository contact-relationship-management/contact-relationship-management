// BFF reverse proxy for contact-relationship-management API calls.
//
// The browser calls this same-origin proxy; the server forwards to the
// contact-relationship-management service. No token ever lives in browser JS: when a
// session cookie is present (PF-T18 magic-link flow), the server
// exchanges it for a short-lived PASETO and injects the bearer here.
// With `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH` off (the shipped default) the
// unauthenticated forward is sufficient and the exchange is skipped.

import type { RequestHandler } from "./$types";
import { crossSiteRefusal, forwardedRequestHeaders } from "axa-sveltekit-bff";
import { CONTACT_RELATIONSHIP_MANAGEMENT_API_URL } from "#lib/server/config.js";
import { isPublicPath, upstreamTarget } from "#lib/server/api-url.js";
import { exchangeToken } from "#lib/server/auth.js";
import { DEMO_TOUR_ENABLED } from "#lib/server/config.js";
import { demoHandleFor, isDemoSession } from "#lib/server/demo.js";

const NO_STORE = { "cache-control": "no-store" } as const;

const proxy: RequestHandler = async ({ request, params, url, locals }) => {
  // Defense-in-depth CSRF check on mutating proxy requests before stripping `Origin`
  // and injecting the server-side Bearer token.
  if (crossSiteRefusal(request.method, request.headers, url.origin) !== null) {
    return new Response(JSON.stringify({ error: "forbidden" }), {
      status: 403,
      headers: { "content-type": "application/json", ...NO_STORE },
    });
  }

  // Guided tour: a demo session is answered from fictitious data and is never
  // forwarded to the service — even when the tour is turned off.
  if (isDemoSession(locals.sessionId)) {
    if (!DEMO_TOUR_ENABLED) {
      return new Response(JSON.stringify({ error: "unauthorized" }), {
        status: 401,
        headers: { "content-type": "application/json", ...NO_STORE },
      });
    }
    let body: unknown = null;
    const query = new URLSearchParams(url.searchParams);
    const path = params.path ?? "";
    if (request.method !== "GET" && request.method !== "HEAD") {
      if (path.endsWith("/attachments")) {
        // A file upload: the tour keeps its name and size, not its bytes.
        query.set("size", String((await request.arrayBuffer()).byteLength));
      } else {
        try {
          body = await request.json();
        } catch {
          body = null;
        }
      }
    }
    if (
      request.method === "GET" &&
      /^attachments\/[^/]+\/content$/.test(path)
    ) {
      return new Response("This is a sample file from the guided tour.\n", {
        status: 200,
        headers: {
          "content-type": "text/plain; charset=utf-8",
          "content-disposition": 'attachment; filename="sample.txt"',
          "x-content-type-options": "nosniff",
          ...NO_STORE,
        },
      });
    }
    const reply = demoHandleFor(
      locals.sessionId!,
      request.method,
      path,
      query,
      body,
    );
    return new Response(JSON.stringify(reply.body), {
      status: reply.status,
      headers: { "content-type": "application/json", ...NO_STORE },
    });
  }

  const target = upstreamTarget(
    CONTACT_RELATIONSHIP_MANAGEMENT_API_URL,
    params.path ?? "",
    url.search,
  );
  if (target === null) {
    return new Response(JSON.stringify({ error: "invalid_path" }), {
      status: 400,
      headers: { "content-type": "application/json", ...NO_STORE },
    });
  }

  // Copy request headers via `axa-sveltekit-bff`, dropping hop-by-hop, origin-specific, and
  // client-forged auth or forwarding headers, and never forwarding the browser's cookie to the
  // entity service (CRM-T237).
  const headers = forwardedRequestHeaders(request.headers);
  headers.set("accepts-version", "1.0");

  // Session → short-lived PASETO, server-side only (PF-T18). The public help centre needs none,
  // and stays readable when the authentication service is not there.
  if (locals.sessionId && !isPublicPath(params.path ?? "")) {
    try {
      const token = await exchangeToken(locals.sessionId, locals.csrf);
      if (token) headers.set("authorization", `Bearer ${token}`);
    } catch {
      return new Response(JSON.stringify({ error: "upstream_unavailable" }), {
        status: 502,
        headers: { "content-type": "application/json", ...NO_STORE },
      });
    }
  }

  const init: RequestInit = {
    method: request.method,
    headers,
    redirect: "manual",
  };
  if (request.method !== "GET" && request.method !== "HEAD") {
    init.body = await request.arrayBuffer();
  }

  // The platform's `fetch`, not SvelteKit's: SvelteKit's sets `Origin` to this UI on a request
  // to another origin, which would undo the line above (CRM-T237).
  let upstream: Response;
  try {
    upstream = await globalThis.fetch(target, init);
  } catch {
    return new Response(JSON.stringify({ error: "upstream_unavailable" }), {
      status: 502,
      headers: { "content-type": "application/json", ...NO_STORE },
    });
  }

  const responseHeaders = new Headers();
  responseHeaders.set("cache-control", "no-store");
  for (const name of [
    "content-type",
    "etag",
    "content-disposition",
    "x-content-type-options",
  ]) {
    const value = upstream.headers.get(name);
    if (value) responseHeaders.set(name, value);
  }
  // Pagination (CRM-T51): forward the next-page link, re-pointed from the
  // service's /api/... path at this proxy so the browser can follow it.
  const link = upstream.headers.get("link");
  if (link) {
    responseHeaders.set("link", link.replace("</api/", "</api/proxy/"));
  }
  return new Response(upstream.body, {
    status: upstream.status,
    headers: responseHeaders,
  });
};

export const GET = proxy;
export const POST = proxy;
export const PUT = proxy;
export const PATCH = proxy;
export const DELETE = proxy;
