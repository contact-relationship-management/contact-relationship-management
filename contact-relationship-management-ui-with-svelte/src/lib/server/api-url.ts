// The service URL the BFF proxy forwards to, kept free of `$app` imports so a
// unit test can pin it.

/** The service's API base when `CONTACT_RELATIONSHIP_MANAGEMENT_API_URL` is unset: the service service's
 *  `/api` path on its dev port. The proxy appends the path after
 *  `/api/proxy/`, so the base must already end in `/api`. */
export const DEFAULT_CONTACT_RELATIONSHIP_MANAGEMENT_API_URL =
  "http://localhost:1241/api";

/** `CONTACT_RELATIONSHIP_MANAGEMENT_API_URL` as the proxy uses it: the default when unset or blank,
 *  otherwise the value without trailing slashes, so `<base>/<path>` never
 *  doubles the slash. No `/api` is added: a service behind another prefix
 *  sets the whole base itself. */
export function crmApiBase(raw: string | undefined): string {
  const value = (raw ?? "").trim();
  return value === ""
    ? DEFAULT_CONTACT_RELATIONSHIP_MANAGEMENT_API_URL
    : value.replace(/\/+$/, "");
}

function hasControlChar(value: string): boolean {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code <= 0x1f || code === 0x7f) return true;
  }
  return false;
}

/** The upstream URL for a proxied request, or `null` when `path` tries to escape `base`. */
export function safeUpstreamUrl(
  base: string,
  path: string,
  search: string,
): string | null {
  if (path.startsWith("/") || path.includes("\\") || hasControlChar(path)) {
    return null;
  }
  const segments = path === "" ? [] : path.split("/");
  for (const segment of segments) {
    let decoded: string;
    try {
      decoded = decodeURIComponent(segment);
    } catch {
      return null;
    }
    if (
      decoded === "." ||
      decoded === ".." ||
      decoded.includes("/") ||
      decoded.includes("\\") ||
      hasControlChar(decoded)
    ) {
      return null;
    }
  }
  let baseUrl: URL;
  let resolved: URL;
  try {
    baseUrl = new URL(base);
    resolved = new URL(`${base}/${path}${search}`);
  } catch {
    return null;
  }
  const basePath = baseUrl.pathname.replace(/\/+$/, "");
  if (
    resolved.origin !== baseUrl.origin ||
    (resolved.pathname !== basePath &&
      !resolved.pathname.startsWith(`${basePath}/`))
  ) {
    return null;
  }
  return `${base}/${path}${search}`;
}

/** Whether `path` is the public help centre's (CRM-R57): no sign-in, and served by the service
 *  outside `/api`. Nothing else outside `/api` is reachable through the proxy. */
export function isPublicPath(path: string): boolean {
  return path === "kb/articles" || path.startsWith("kb/articles/");
}

/** Where a proxied request goes, or `null` when the path tries to escape. A public path goes to
 *  the service's root, which is the base without its final `/api`; the rest go under the base. */
export function upstreamTarget(
  base: string,
  path: string,
  search: string,
): string | null {
  const root = isPublicPath(path) ? base.replace(/\/api$/, "") : base;
  return safeUpstreamUrl(root, path, search);
}

/** The upstream URL for a proxied request. */
export function upstreamUrl(
  base: string,
  path: string,
  search: string,
): string {
  return `${base}/${path}${search}`;
}
