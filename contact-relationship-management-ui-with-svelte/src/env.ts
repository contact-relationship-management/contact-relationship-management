import { defineEnvVars } from "@sveltejs/kit/env";

const ON = ["true", "1", "yes", "on"];
const OFF = ["", "false", "0", "no", "off"];

/** A sign-in switch as `"true"` or `""`. Any other spelling stops the server at start: read as
 *  off, a misspelt switch would leave a sign-in path open that the operator meant to close. */
const signInSwitch = (name: string) => (input: string | undefined) => {
  const value = (input ?? "").trim().toLowerCase();
  if (ON.includes(value)) return "true";
  if (OFF.includes(value)) return "";
  throw new Error(
    `${name} must be one of ${ON.join(", ")} (on) or ${OFF.slice(1).join(", ")} or unset (off)`,
  );
};

// Empty settings use the server defaults. The demo tour requires explicit opt-in.
export const variables = defineEnvVars({
  PUBLIC_OIDC_SIGNIN_ENABLED: {
    public: true,
    schema: signInSwitch("PUBLIC_OIDC_SIGNIN_ENABLED"),
  },
  PUBLIC_FEDERATION_ONLY: {
    public: true,
    schema: signInSwitch("PUBLIC_FEDERATION_ONLY"),
  },
  CONTACT_RELATIONSHIP_MANAGEMENT_API_URL: { schema: (input) => input ?? "" },
  AUTH_API_URL: { schema: (input) => input ?? "" },
  CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR: { schema: (input) => input ?? "" },
});
