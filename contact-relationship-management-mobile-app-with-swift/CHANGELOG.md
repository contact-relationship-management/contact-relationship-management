# Changelog — iOS app

## Unreleased

- The log-activity form is hidden in the app switcher and during screen capture, like the other screens (CRM-T563,
  MOB-15).
- A server address with a path keeps it, and a record that appears on two pages of a list is shown once (CRM-T457).
- A contact's screen shows each task's status and how each closed deal ended (CRM-T457).
- The app accepts the activity ID returned on save and protects drafts during a pending request. The sign-in screen explains session expiry.
- Pulling to refresh keeps the list on screen, and a load the app abandoned is no longer shown as an error (CRM-T423). Tested in the package; not seen in the Simulator or on a device.
- An activity's time is shown in the device's time zone and language. It was shown as the text the service sends, which is UTC, so a call late in the evening far from UTC read as another day (CRM-R117, CRM-T383). Tested in the core library with two zones and a change of summer time; not seen in the Simulator or on a device.
- When the service refuses a repeat of an activity it already holds (`409`, code `idempotency`), the app says it may already be saved and to check the contact's activities before sending again; it showed `HTTP 409` (CRM-T343, MOB-7). Tested in the core library; not seen in the Simulator or on a device.
- Ticket badges now read `live_first_response_breached` and `live_resolution_breached` when present on queue responses and fall back to stored flags on bundled contact-detail tickets (CRM-T391); contact detail sections show a truncation notice when `truncated` indicates more than 200 items (CRM-T393).
- A sign-in, refusal or answer that arrives from an earlier session is ignored, and the contacts, deals and tickets screens are rebuilt empty on sign-out and on a change of server, issuer or client ID (CRM-T381). A sign-in still in progress when the configuration changed could set the token for the new one.
- A managed change of the client ID signs the user out, as a change of server or issuer does (CRM-T369).
- First version (CRM-T302): contacts, a contact with its activities, deals and tickets, logging an activity, deals by
  pipeline and stage, tickets with SLA breaches, OIDC sign-in with PKCE, and the demo warning. Lily for Swift at the
  commit in `lily-design-system.lock`.
