# Contact Relationship Management — SvelteKit front-end

The browser client for the
[JSON API sibling](../contact-relationship-management-service-with-rust/):
sales, marketing, and support views over the relationship
lifecycle — lead queue, deal Kanban, forecasts, campaign funnels,
nurture sequences, ticket queue with SLA countdowns, knowledge
base, and KPI dashboards.

> ⚠️ **Not ready for production.** Synthetic data only. See the
> [path to production](../locales/en-us/path-to-production/index.md).

**Status: implemented.** The delivery record is
[../spec/tasks.md](../spec/tasks.md) and [CHANGELOG.md](CHANGELOG.md).
The boards, calendar, timeline and tables are Lily Design System
components (`@lilydesignsystem/svelte-*`), with labels from
`@lilydesignsystem/svelte-locale-translations`. The header search is
`/search`, and any page opens under `/<locale>/…` in one of 21
locales (`src/lib/locales/`).

## Quick start

```bash
pnpm install
pnpm dev
```

Set `CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR=on`, then sign in as `example@example.com` for the guided
tour: fictitious data held in the UI server, with no service needed. The tour
is off when the setting is absent. To use the API sibling instead, run it on its dev port (the
default `CONTACT_RELATIONSHIP_MANAGEMENT_API_URL`, `http://localhost:1241/api`, reaches it) and point
`AUTH_API_URL` at the family authentication service, which provides the sign-in routes
(`/api/auth/magic-link`, `/api/auth/token`). The CRM service does not.

## Tests

| Command                     | What it runs                                                                                                                                                                           |
| --------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `pnpm check`                | `svelte-kit sync` and `svelte-check`                                                                                                                                                   |
| `pnpm test`                 | vitest (`tests/unit`)                                                                                                                                                                  |
| `pnpm lint`                 | Prettier and ESLint                                                                                                                                                                    |
| `pnpm exec playwright test` | Playwright (`tests/e2e`: smoke, the tour, axe accessibility) on a built preview at :4373; the tour data and `page.route` stubs stand in for the service                                |
| `pnpm test:live`            | Playwright (`tests/live`: boards, calendar, duplicates, links, records) against a running service on :5160 (or `CONTACT_RELATIONSHIP_MANAGEMENT_API_URL`), with its authentication off |

## Environment variables

Read by `src/lib/server/config.ts` and the routes (declared in
`src/env.ts`); see [`.env.example`](.env.example). Only the `PUBLIC_`
variables reach the browser. The two `PUBLIC_` sign-in switches take
`true`/`1`/`yes`/`on` or `false`/`0`/`no`/`off`/unset, in any case; any
other value stops the server from starting.

| Variable                                    | Default                     | Purpose                                                                                                                                                                                                                                        |
| ------------------------------------------- | --------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `CONTACT_RELATIONSHIP_MANAGEMENT_API_URL`   | `http://localhost:1241/api` | The service's API base, `/api` included. The BFF proxy sends `/api/proxy/<path>` to `<CONTACT_RELATIONSHIP_MANAGEMENT_API_URL>/<path>`; a trailing slash is dropped, and no `/api` is added, so a value without it misses the service's routes. The public help centre (`/help`) is the one exception: the service serves it outside `/api`, so the proxy drops the base's final `/api` for it |
| `BODY_SIZE_LIMIT`                           | `512K` (`10M` in the image) | The largest request body the built server (`node build`) accepts. An attachment passes through it, so set at least the service's `CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_MAX_BYTES` (default 10 MiB) |
| `ORIGIN`                                    | unset                       | The address people use, for example `https://crm.example.org`. The built server (`node build`) otherwise takes it to be `https://` plus the `Host` header, and refuses (`403`) every write that arrives over plain HTTP. See [Serving the built server](#serving-the-built-server) |
| `PROTOCOL_HEADER`                           | unset                       | Instead of `ORIGIN`: the header in which your reverse proxy states the scheme, usually `x-forwarded-proto`. Only behind a proxy that sets it on every request |
| `AUTH_API_URL`                              | `http://localhost:1241`     | The authentication service (session → PASETO exchange, magic link)                                                                                                                                                                             |
| `CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR` | off                         | Set exactly `on` (case-insensitive) to offer the guided tour                                                                                                                                                                                   |
| `PUBLIC_OIDC_SIGNIN_ENABLED`                | unset                       | Public. Set `true` to show "Sign in with SSO" (`/signin/sso`); needs OIDC configured on the auth service. Unset, `/signin/sso` is `404`                                                                                                        |
| `PUBLIC_FEDERATION_ONLY`                    | unset                       | Public. Set `true` to offer only single sign-on, and set `AUTH_MAGIC_LINK_ENABLED=false` on the authentication service too: `/verify` stays open for the single sign-on callback. See [auth](../spec/auth.md#signing-in-by-link-federation-only-mode-and-signing-out-when-idle) |

## Serving the built server

`node build` needs to know the address people use, because it refuses a write whose `Origin` is
not its own. Without being told, it takes the scheme to be `https`.

- Behind a reverse proxy that terminates TLS and passes on the `Host` header: nothing to set.
- Behind a proxy that changes `Host`: set `ORIGIN=https://crm.example.org`.
- Plain HTTP on your own machine, for a trial: set `ORIGIN=http://localhost:3000`, or whatever
  address the browser shows, scheme and port included.

The sign-in cookies are `Secure`, so anywhere but `localhost` serve it over HTTPS.

## Stack

SvelteKit 3 · Svelte 5 runes · TypeScript strict · SPA mode
(`ssr = false`) with a same-origin BFF proxy (session cookie →
short-lived PASETO; no token in browser JS) · 21-locale i18n · Lily
Design System · vitest + Playwright.

## Views

| Area          | Routes                                                                                                                                                                                                          |
| ------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Relationships | `/contacts` (+ `/contacts/import`, a contact's timeline and consent), `/accounts` (+ `/accounts/import`), `/search`                                                                                             |
| Sales         | `/leads` (+ `/leads/board`, `/leads/import`), `/deals` (Kanban board; on a won deal's page, open a delivery idea in PPM), `/quotas` (quotas, teams, the WPM teams import and the employment check), `/fx-rates` |
| Marketing     | `/campaigns` (with segments), `/templates`, `/attribution`                                                                                                                                                      |
| Support       | `/tickets` (+ `/tickets/board`, with SLA countdowns), `/sla-policies`, `/business-calendars`, `/articles`, `/help`                                                                                                                                      |
| Analytics     | `/` (dashboard), `/reports`, `/followups`, `/executive`, `/dpo`                                                                                                                                                 |
| Engagement    | `/engagement`, `/partners`                                                                                                                                                                                      |
| Operations    | `/workflows`, `/notifications`, `/custom-fields`, `/break-glass`, `/jobs`, `/accessibility`, `/tour`                                                                                                                     |
