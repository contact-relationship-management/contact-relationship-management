// @vitest-environment node
// Pins the BFF proxy's upstream URL: the default `CONTACT_RELATIONSHIP_MANAGEMENT_API_URL` reaches the
// service's `/api` routes, and a trailing slash does not double up.

import { describe, expect, it } from "vitest";

import {
  DEFAULT_CONTACT_RELATIONSHIP_MANAGEMENT_API_URL,
  crmApiBase,
  safeUpstreamUrl,
  upstreamTarget,
  upstreamUrl,
} from "../../src/lib/server/api-url";

describe("crmApiBase", () => {
  it("defaults to the service's /api path when unset or blank", () => {
    expect(DEFAULT_CONTACT_RELATIONSHIP_MANAGEMENT_API_URL).toBe(
      "http://localhost:1241/api",
    );
    expect(crmApiBase(undefined)).toBe(
      DEFAULT_CONTACT_RELATIONSHIP_MANAGEMENT_API_URL,
    );
    expect(crmApiBase("")).toBe(
      DEFAULT_CONTACT_RELATIONSHIP_MANAGEMENT_API_URL,
    );
    expect(crmApiBase("  ")).toBe(
      DEFAULT_CONTACT_RELATIONSHIP_MANAGEMENT_API_URL,
    );
  });

  it("keeps a set value, dropping trailing slashes only", () => {
    expect(crmApiBase("http://crm:1241/api")).toBe("http://crm:1241/api");
    expect(crmApiBase("http://crm:1241/api/")).toBe("http://crm:1241/api");
    expect(crmApiBase("https://x.example/crm/api//")).toBe(
      "https://x.example/crm/api",
    );
  });

  it("adds no /api of its own", () => {
    expect(crmApiBase("http://crm:1241")).toBe("http://crm:1241");
  });
});

describe("upstreamTarget", () => {
  it("serves only the help centre from the service's root", () => {
    const base = "https://crm.example/behind/api";
    expect(upstreamTarget(base, "kb/articles", "?q=a")).toBe(
      "https://crm.example/behind/kb/articles?q=a",
    );
    for (const path of ["kb/articlesx", "kb", "metrics.prom", "webhooks/email"])
      expect(upstreamTarget(base, path, "")).toBe(`${base}/${path}`);
    expect(upstreamTarget(base, "kb/articles/../../x", "")).toBeNull();
    expect(upstreamTarget(base, "kb/articles/%2e%2e", "")).toBeNull();
  });
});

describe("upstreamUrl", () => {
  it("maps /api/proxy/<path>?<query> to <base>/<path>?<query>", () => {
    expect(upstreamUrl(crmApiBase(undefined), "contacts/42", "?limit=5")).toBe(
      "http://localhost:1241/api/contacts/42?limit=5",
    );
    expect(upstreamUrl(crmApiBase("http://crm/api/"), "forecast", "")).toBe(
      "http://crm/api/forecast",
    );
  });
});

describe("safeUpstreamUrl", () => {
  it("allows normal relative API paths", () => {
    expect(
      safeUpstreamUrl(crmApiBase(undefined), "contacts/42", "?limit=5"),
    ).toBe("http://localhost:1241/api/contacts/42?limit=5");
  });

  it("refuses path traversal, encoded dots, backslashes, and leading slashes", () => {
    const base = crmApiBase(undefined);
    for (const bad of [
      "../metrics.prom",
      "contacts/../../metrics.prom",
      "..%2fmetrics.prom",
      "%2e%2e/metrics.prom",
      "/metrics.prom",
      "contacts\\..\\metrics",
      "%E0%A4%A",
    ]) {
      expect(safeUpstreamUrl(base, bad, ""), bad).toBeNull();
    }
    expect(safeUpstreamUrl("not a url", "contacts", "")).toBeNull();
    expect(
      safeUpstreamUrl("http://crm.test/api", "", "/../../secret"),
    ).toBeNull();
    expect(safeUpstreamUrl("http://crm.test", "contacts", "")).toBe(
      "http://crm.test/contacts",
    );
  });
});
