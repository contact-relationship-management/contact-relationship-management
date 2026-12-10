# Changelog — Android app

## Unreleased

- Ticket badges now prefer `live_first_response_breached` and `live_resolution_breached` when present and fall back to stored flags on bundled contact-detail tickets (CRM-T391); contact detail sections show a truncation notice when `truncated` is set for activities, deals, or tickets (CRM-T393).
- Signing out clears the contacts, deals, tickets, search text and log draft held in memory, and an answer to a request made before a sign-in or sign-out is discarded (CRM-T342).
- The app compiles again: an edit to the log form takes a new `Idempotency-Key`, a retry keeps it (CRM-T364).
- First version (CRM-T303, spec/mobile-apps): contacts with a name filter, a contact's details, activities, deals and
  tickets, logging an activity with an `Idempotency-Key`, deals by pipeline and stage, tickets with SLA breach badges,
  a demo-server warning, and OIDC sign-in with PKCE in the browser. Records are kept in memory only; the server URL, the
  issuer URL and the client ID are the only things stored. Built and unit-tested; not yet run on an emulator or against
  a real identity provider.
