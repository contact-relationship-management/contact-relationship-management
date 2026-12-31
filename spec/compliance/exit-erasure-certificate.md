# Exit export, key destruction, and erasure certificate (CRM-R109, CRM-T285)

This document defines the end-of-contract exit procedure and signable erasure certificate template
for a single-tenant CRM deployment (`CRM-R105`, `CRM-R109`).

## 1. Per-class retention schedule

Retention horizons are configured by environment variables and validated at startup (any invalid
value or horizon below the safety floor stops start-up):

| Class | Tables | Setting | Default | Floor |
| --- | --- | --- | --- | --- |
| Soft-deleted domain records | Every table in `SOFT_DELETED_TABLES` (`contacts`, `accounts`, `leads`, `deals`, `tickets`, `activities`, etc.) | `CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS` | 365 days | 30 days |
| Per-table overrides | Any subset of `SOFT_DELETED_TABLES`, e.g. `{"leads": 90, "tickets": 730}` | `CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_OVERRIDES` | `{}` | 30 days per table |
| Event outbox, webhook deliveries & employment events | `event_outbox`, `webhook_deliveries`, `wpm_events`, `employment_last_events` (a hire is kept while a live or merged contact carries the person) | `CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_RETENTION_DAYS` | 30 days | 7 days |
| Email delivery & event logs | `email_deliveries`, `email_events` | `CONTACT_RELATIONSHIP_MANAGEMENT_MAIL_RETENTION_DAYS` | 730 days | 400 days |
| Compliance evidence | `audit_logs`, `consent_events`, `consent_profile_rows`, `consent_profile_acknowledgements`, `break_glass_grants`, `support_grants`, `support_grant_record_approvals`, `exit_export_requests`, `deployment` | Kept for the customer's statutory schedule (never auto-pruned by the sweep) | — | — |
| Short-lived tokens / idempotency | `link_tokens`, `idempotency_keys` | Fixed TTL (24h idempotency; 7d post-expiry/spent tokens) | — | — |

## 2. Exit export procedure

1. **Freeze writes:** Put the ingress into maintenance mode or scale workers to zero so no new
   writes land during the export.
2. **Ask for the export:** An administrator, signed in as themselves, calls
   `POST /api/operations/exit-export/requests` with `{"reason": "..."}` (20 to 500 characters) and passes the returned
   `pid` to a second administrator.
3. **Approve it:** The second administrator reads the request (`GET /api/audits/{pid}`) and calls
   `POST /api/operations/exit-export/requests/{pid}/approve`, signed in as themselves. The request lapses 24 hours
   after it was made.
4. **Run it:** The administrator who asked calls `POST /api/operations/exit-export` with
   `{"request_pid": "..."}` and no `Idempotency-Key`. One approval gives one export. The service:
   - Exports every public table and `audit_logs` as JSON, all from one read-only snapshot.
   - Decrypts the sealed columns with the active keyring.
   - Computes per-table SHA-256 digests (`manifest[].sha256`) and an overall `manifest_sha256`.
   - Writes an `exit_exported` audit entry with the reason and the second approver.

   The answer is assembled in memory: give the service memory for about twice the size of the export.
5. **Export the attachments, readable:** Attached files are stored sealed with the field keys, so a copy of the
   attachment volume cannot be read once the keys are destroyed. With the keys still configured, run
   `task export_attachments dir:<empty directory>`. It opens each file, checks it against the size and SHA-256 that
   its row records, and writes it as `<pid>.<extension>` with `manifest.json` (names, records, digests) and
   `SHA256SUMS`. If any file fails it names each one and writes neither list: stop, and recover the file before going
   on. The directory holds personal data in the clear, so put it on encrypted storage.
6. **Encrypt for transfer:** Encrypt the JSON export and the attachment directory to the customer's
   PGP or `age` public key before transferring out of the hosting environment, then delete the clear copy.
7. **Customer verification:** The customer decrypts the package, verifies `manifest_sha256` and
   each table's SHA-256 digest, runs `sha256sum -c SHA256SUMS` in the attachment directory, checks that it holds one
   file for each row of the exported `attachments` table with the digest the row records, opens a sample of the
   files, and signs written confirmation to proceed to erasure.

## 3. Post-export key destruction and erasure steps

Do not execute these steps until the customer has confirmed receipt and hash verification of the
exit export, and that the attachment files open:

1. **Destroy cryptographic keys:** Permanently destroy all copies of:
   - `CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS` (and KMS/HSM key versions if brokered externally)
   - `CONTACT_RELATIONSHIP_MANAGEMENT_DO_NOT_CONTACT_KEY`
   - Webhook signing secrets and OIDC client secrets
2. **Destroy primary storage:**
   - Drop and wipe the tenant PostgreSQL database, WAL segments, and point-in-time recovery (PITR)
     archives.
   - Flush and delete the tenant Redis instance/namespace.
   - Wipe and delete the attachment object store / persistent volume.
3. **Destroy backups and replicas:** Delete all automated and manual snapshots of the database and
   attachment volume across every region/availability zone.
4. **Record and issue certificate:** Complete and countersign the template below.

## 4. Certificate of data erasure and key destruction (template)

```text
CERTIFICATE OF DATA ERASURE AND KEY DESTRUCTION (CRM-R109)

Deployment ID:            ________________________________________
Customer Organisation:    ________________________________________
Supplier Organisation:    ________________________________________
Contract / Exit Ref:      ________________________________________

Exit Export Verification:
  Exported At (UTC):      ________________________________________
  Requested By:           ________________________________________
  Second Approver:        ________________________________________
  Manifest SHA-256:       ________________________________________
  Attachment Files:       ________________________________________
  Attachment Manifest SHA-256: ___________________________________
  Customer Confirmed On:  ________________________________________

Assets Destroyed (date/time UTC and method):
  [ ] Field encryption keys & DNC key:   _________________________
  [ ] Primary PostgreSQL database & WAL: _________________________
  [ ] Attachment storage volume:         _________________________
  [ ] Redis cache / session store:       _________________________
  [ ] All backups and snapshots:         _________________________
  [ ] Application logs (per schedule):   _________________________

Supplier Sign-off:
  Name & Role:            ________________________________________
  Date (UTC):             ________________________________________

Customer Acknowledgement:
  Name & Role:            ________________________________________
  Date (UTC):             ________________________________________
```
