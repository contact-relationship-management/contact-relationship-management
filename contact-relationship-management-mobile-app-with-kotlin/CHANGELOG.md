# Changelog — Android app

## Unreleased

- While an activity is being saved, the form stays on screen: Back and the tabs wait for the reply, so a failure is not
  lost (CRM-T560, MOB-7).
- A server address with a path keeps it, and a record that appears on two pages of a list is shown once (CRM-T457).
- A contact's screen shows each task's status and how each closed deal ended (CRM-T457).
- Lists refresh on demand and on return to the app, requests belong to their screen's view model, and a change of
  settings between refreshes returns to the Server tab (CRM-T457, CRM-T481).
- The app accepts the activity ID returned on save and protects drafts during a pending request. Reselecting an activity kind keeps the retry key.
- Sign-in no longer calls functions that Android has only since API 33, so it does not fail for that reason on Android 8 to 12 (CRM-T423). Not seen on an emulator or a device.
- An amount in a currency whose ISO 4217 minor unit differs from the platform's display digits, such as IQD, is no longer shown wrong by a power of ten (CRM-T423, MOB-6).
- When a server refuses the session, the Server tab says why (CRM-T423, MOB-9).
- A debug build can reach the computer running the emulator at `http://10.0.2.2`; a release build cannot, and the error text no longer offers it (CRM-T423, MOB-3).
- An activity's time is shown in the device's time zone and language. It was shown as the text the service sends, which is UTC, so a call late in the evening far from UTC read as another day (CRM-R117, CRM-T383). Tested in the core library with two zones and a change of summer time; not seen on an emulator or a device.
- When the service refuses a repeat of an activity it already holds (`409`, code `idempotency`), the app says it may already be saved and to check the contact's activities before sending again; it showed `HTTP 409` (CRM-T343, MOB-7). Tested in the core library; not seen on an emulator or a device.
- A request made under one session is no longer sent with a later session's token: each operation takes the server and the token together and stops once its session has ended, between the pages of a list too, and ending a session cancels its work (CRM-T387). A sign-in press that was overtaken by another press, a sign-out or new settings no longer opens the browser or shows its error (CRM-T390). Tested in the core library; not run on an emulator or a device.
- Ticket badges now prefer `live_first_response_breached` and `live_resolution_breached` when present and fall back to stored flags on bundled contact-detail tickets (CRM-T391); contact detail sections show a truncation notice when `truncated` is set for activities, deals, or tickets (CRM-T393).
- Signing out clears the contacts, deals, tickets, search text and log draft held in memory, and an answer to a request made before a sign-in or sign-out is discarded (CRM-T342).
- The app compiles again: an edit to the log form takes a new `Idempotency-Key`, a retry keeps it (CRM-T364).
- First version (CRM-T303, spec/mobile-apps): contacts with a name filter, a contact's details, activities, deals and
  tickets, logging an activity with an `Idempotency-Key`, deals by pipeline and stage, tickets with SLA breach badges,
  a demo-server warning, and OIDC sign-in with PKCE in the browser. Records are kept in memory only; the server URL, the
  issuer URL and the client ID are the only things stored. Built and unit-tested; not yet run on an emulator or against
  a real identity provider.
