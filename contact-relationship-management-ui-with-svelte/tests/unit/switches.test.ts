// @vitest-environment node
// The sign-in switches are read once, when the server starts. A value that is neither a known "on"
// nor a known "off" stops the start: a misspelt switch must not read as off (CRM-T543).
import { describe, expect, it } from "vitest";
import { variables } from "../../src/env";

const read = (name: keyof typeof variables, value: string | undefined) =>
  variables[name].schema!["~standard"].validate(value) as {
    value?: unknown;
    issues?: { message: string }[];
  };

describe.each(["PUBLIC_FEDERATION_ONLY", "PUBLIC_OIDC_SIGNIN_ENABLED"] as const)(
  "%s",
  (name) => {
    it.each(["true", "TRUE", " True ", "1", "on", "yes"])(
      "reads %j as on",
      (value) => {
        expect(read(name, value)).toEqual({ value: "true" });
      },
    );

    it.each([undefined, "", "  ", "false", "FALSE", "0", "off", "no"])(
      "reads %j as off",
      (value) => {
        expect(read(name, value)).toEqual({ value: "" });
      },
    );

    it.each(["enabled", "ture", "2", "true,false"])(
      "refuses %j rather than reading it as off",
      (value) => {
        expect(read(name, value).issues?.[0]?.message).toContain(name);
      },
    );
  },
);
