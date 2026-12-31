// @vitest-environment node
// Every path the browser asks the proxy for reaches a route the service documents (CRM-T544).
// The list is read from the client's source, the service's routes from its OpenAPI types, and the
// address from the proxy's own mapping, so a route that moves fails here.
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { upstreamTarget } from "../../src/lib/server/api-url";

const source = (path: string) =>
  readFileSync(resolve(__dirname, "../../src", path), "utf8");

const documented = [
  ...source("lib/api/schema.d.ts").matchAll(/^ {4}"(\/[^"]*)": \{/gm),
].map((m) => m[1]!.split("/"));

/** The path of each request in the client: `{}` for a whole segment filled at run time, the query
 *  and anything appended to the last segment dropped. */
function clientPaths(text: string): string[] {
  const found = new Set<string>();
  for (const call of text.matchAll(
    /\bapi(?:All|Conditional|Upload)?(?:<[^(]*?>)?\(\s*([`"])\//g,
  )) {
    const quote = call[1]!;
    let i = call.index + call[0].length;
    let path = "/";
    while (i < text.length && text[i] !== quote && text[i] !== "?") {
      if (text[i] === "$" && text[i + 1] === "{") {
        if (!path.endsWith("/")) break;
        for (let depth = 0; i < text.length; i += 1) {
          if (text[i] === "{") depth += 1;
          if (text[i] === "}" && --depth === 0) break;
        }
        path += "{}";
      } else path += text[i];
      i += 1;
    }
    found.add(path);
  }
  return [...found];
}

const matches = (asked: string[], route: string[]) =>
  asked.length === route.length &&
  asked.every(
    (part, i) =>
      part === route[i] || part === "{}" || /^\{.*\}$/.test(route[i]!),
  );

describe("the client's paths", () => {
  const paths = clientPaths(source("lib/api/crm.ts"));

  it("are found", () => {
    expect(paths.length).toBeGreaterThan(100);
    expect(paths).toContain("/kb/articles/{}/feedback");
    expect(paths).toContain("/contacts/{}");
  });

  it("each reach a documented route of the service", () => {
    const base = "http://service.test/api";
    const lost = paths.filter((path) => {
      const target = upstreamTarget(
        base,
        path.slice(1).replaceAll("{}", "x"),
        "",
      );
      if (target === null) return true;
      const asked = new URL(target).pathname
        .split("/")
        .map((part) => (part === "x" ? "{}" : part));
      return !documented.some((route) => matches(asked, route));
    });
    expect(lost).toEqual([]);
  });
});
