# Exit and retention

*Written 2026-11-20 (CRM-T276, CRM-R99, CRM-R109); updated 2026-12-30 (CRM-T285).* What the software can do today when a
contract ends, and what the supplier must do by other means.

## What the software gives today

- **One contact's data:** `GET /api/contacts/{pid}/subject-access` is one audited JSON export of a contact and what hangs
  off it (CRM-R20).
- **Whole-deployment exit export:** one administrator asks, giving a reason, a second approves in their own signed-in
  request, and the first runs `POST /api/operations/exit-export` once (service tokens and supplier support cannot).
  It exports every public domain table and the audit trail as JSON from one read-only snapshot, with the sealed columns
  decrypted using the active keyring, per-table and overall SHA-256 manifest digests, and writes an `exit_exported`
  audit row (CRM-T285, CRM-R109).
- **A table as a file:** each data table in the UI exports its rows as CSV, TSV or Excel, in the browser, from what the
  person can already see (CRM-R21).
- **Retention per class and table:** soft-deleted rows of the `swept` tables are hard-deleted by an operator-run sweep
  after `CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_DAYS`, with per-table overrides via
  `CONTACT_RELATIONSHIP_MANAGEMENT_RETENTION_OVERRIDES` (minimum 30 days) and separate horizons for event and mail logs.
  Which tables are swept, kept as evidence or have no deletion path is in the
  [personal-data inventory](../personal-data-inventory.md) and the
  [exit and erasure certificate pack](../exit-erasure-certificate.md).
- **Erasure of one contact:** `POST /api/contacts/{pid}/erase` anonymises the contact (CRM-R20).

## What the supplier must still do out-of-band at exit

`POST /api/operations/exit-export` exports database rows and verifies their manifest hashes; the supplier still handles
outside-the-database assets and transfer protection:

1. Archive the binary attachment directory alongside the JSON export and manifest, and encrypt the combined transfer
   package to a PGP/age public key the customer holds.
2. Wait for the customer to verify `manifest_sha256` and each table's SHA-256 digest before destroying any copies.
3. Destroy the database, its replicas and backups, the attachment store, Redis, the logs and the field encryption keys
   (destroying the field keys renders sealed `enc:v1:` copies unreadable even in older snapshots), and sign the
   [exit and erasure certificate template](../exit-erasure-certificate.md).

## Not built

Streaming JSON-lines export for very large databases (the current route loads each table into JSON in memory), automated
attachment archive bundling, and in-process PGP/age envelope encryption.
