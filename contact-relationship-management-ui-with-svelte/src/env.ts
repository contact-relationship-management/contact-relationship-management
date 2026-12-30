import { defineEnvVars } from "@sveltejs/kit/env";

// Empty settings use the server defaults. The demo tour requires explicit opt-in.
export const variables = defineEnvVars({
  PUBLIC_OIDC_SIGNIN_ENABLED: { public: true, schema: (input) => input ?? "" },
  PUBLIC_FEDERATION_ONLY: { public: true, schema: (input) => input ?? "" },
  CONTACT_RELATIONSHIP_MANAGEMENT_API_URL: { schema: (input) => input ?? "" },
  AUTH_API_URL: { schema: (input) => input ?? "" },
  CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR: { schema: (input) => input ?? "" },
});
