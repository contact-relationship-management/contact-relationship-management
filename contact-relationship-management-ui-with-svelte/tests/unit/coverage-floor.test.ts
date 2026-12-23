// @vitest-environment node
// The coverage floors name files that exist, so a file that is renamed takes its floor with it
// instead of dropping out of it unseen (CRM-T424).
import { existsSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { COVERED, NEARLY } from "../../coverage-floor";

describe("the coverage floors", () => {
  it("are for files that are there, each named once", () => {
    const named = [...COVERED, ...Object.keys(NEARLY)];
    expect(named.filter((path) => !existsSync(path))).toEqual([]);
    expect(new Set(named).size).toBe(named.length);
  });
});
