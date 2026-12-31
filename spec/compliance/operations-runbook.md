# Operations runbook

Written for the team deploying the service and UI in a regulated environment.
Commands assume the container images from the repository's `Containerfile`s.

## 1. Deployment baseline

1. Run the images read-only with a tmpfs for `/tmp`, as non-root, all Linux
   capabilities dropped, `no-new-privileges`, CPU and memory limits set.
2. Terminate TLS 1.2+ (prefer 1.3) at the ingress. Both services send HSTS;
   do not expose either over plain HTTP.
3. Put the service on a private network. Only the UI/BFF and operators reach
   it; browsers never do (the BFF keeps tokens out of JavaScript).
4. Set `APP_ENV=production` and `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH=1`. The service refuses to
   start in production otherwise (`CONTACT_RELATIONSHIP_MANAGEMENT_ALLOW_INSECURE=1` overrides and logs an
   error; do not use it). Set `CONTACT_RELATIONSHIP_MANAGEMENT_CURSOR_SECRET`, 32 bytes or more and the same
   on every replica: it signs the list cursors, and production refuses to start
   without it. Changing it makes every `Link: rel="next"` already handed out
   answer `422`, so a client starts its list again. Set `CONTACT_RELATIONSHIP_MANAGEMENT_DEPLOYMENT_ID` (production refuses to start without it) to a
   name for this customer's deployment, the same on every replica. The first start
   writes it to the database and every later start compares, so a `DB_URL` that
   points at another customer's database stops the start (CRM-R105). The name cannot
   be changed once written. The software has no shared multi-customer mode: give each
   customer its own database, file store, Redis and keys.
   Where the customer has a residency rule, set `CONTACT_RELATIONSHIP_MANAGEMENT_OUTBOUND_HOSTS`
   to the outside hosts it allows (the mail provider, the family services, the identity
   provider, each webhook receiver) and `CONTACT_RELATIONSHIP_MANAGEMENT_DATA_REGION` to the
   region. A configured service on another host then stops the start, and
   `GET /api/operations/residency` shows the list for the assurance pack (CRM-R106). Host the
   database, Redis, the file store, backups and logs in the region yourself: the list does not
   cover them.
   Where the customer wants the audit trail in its SIEM, set `CONTACT_RELATIONSHIP_MANAGEMENT_AUDIT_STREAM_URL`
   and schedule `cargo run -- task stream_audit` ([audit.md](../audit.md#stream-to-a-siem)). Alert when the task
   fails: the service does not say that the stream has fallen behind.
5. Mount an ABAC policy (`CONTACT_RELATIONSHIP_MANAGEMENT_ABAC_POLICY_FILE`) derived from
   `config/abac-policy.reference.json` and run
   `cargo test --test main requests::enforcement -- --ignored` against it in staging.
6. Configure token verification (`CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS_URL` or Keycloak settings).
   See "OAuth 2.0 in front of the service" below.
7. Restrict `/metrics.prom` and `/api-docs/*` at the ingress to the monitoring
   network; both are public inside the service.
8. Abuse limits are on by default in production (`CONTACT_RELATIONSHIP_MANAGEMENT_RATE_LIMIT_PER_MIN`,
   `CONTACT_RELATIONSHIP_MANAGEMENT_AUTH_FAIL_LIMIT`, `CONTACT_RELATIONSHIP_MANAGEMENT_AUTH_FAIL_WINDOW_SECS`; `0` disables). With
   `CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL` set the counters are shared across replicas through Redis (a
   Redis error falls back to per-replica counters); production requires that
   variable because replicas share the response cache there, so also limit at the ingress anyway.
   A caller whose token verifies is counted by its subject, and any other by its address. Behind
   proxies, list every one in `TRUSTED_PROXIES` (addresses or CIDR ranges, comma-separated), or
   all unauthenticated callers count as the nearest proxy and share its bucket and its lockout.
   Each listed proxy must append to `X-Forwarded-For`: the service believes the header from the
   right, and only as far as the proxies on this list. A bad entry trusts none. The UI's BFF does
   not append, so list it only if something in front of it does the appending for it.
   `CONTACT_RELATIONSHIP_MANAGEMENT_TRUST_FORWARDED_FOR` is no longer read, and a start with it set logs a warning.
   `LOCKOUT_CLIENT_ADDRESS_AFTER_COUNT=N` adds axa's lockout by address (CRM-T224): after N
   `401`s from one address in the window above, that address answers `429` until the window ends,
   signed-in callers at it included. It is off unless set, counts in each replica on its own, and
   behind the BFF one address is every browser, so set it there only knowing a few made-up tokens
   would lock everyone out for the window. A value that is not a whole number stops the start.
9. Set `CONTACT_RELATIONSHIP_MANAGEMENT_CORS_ORIGIN` only if a browser must call the service directly.
   Keep the hosts' clocks and the database's in sync (NTP). Record times follow the
   database's clock (CRM-T221), measured again every minute, and a host more than a second
   off logs `this host's clock is off from the database's`. Signed webhook and bridge
   timestamps and token expiry are still checked against the host's clock.
10. Run migrations as a separate, privileged step (`auto_migrate` is off in
   production). The runtime database role needs no DDL rights. `db down`, `db reset`
   and `db truncate` are refused in production, so undo a migration there by
   restoring a backup. Elsewhere they need `AXA_DESTROY_DATA=true`; `db down` is refused
   everywhere while the baseline is the only migration, as it has no down step (CRM-T229).
   A database the `SeaORM` migrations built takes the baseline as applied on its first
   `db migrate` and runs nothing; one with only part of that history is refused, and is
   first migrated with an image from before CRM-T229.
    From the image: `podman run --rm --entrypoint /app/crm-service <env> <image> db migrate`
    (the image's entrypoint is `start`, so `db migrate` needs the override). The
    production config refuses to load without `DB_URL` and
    `CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL`, and refuses a `DB_URL` that could go in the clear: set
    `sslmode` to `require`, `verify-ca` or `verify-full`, or `DB_ALLOW_INSECURE=true`
    on a network that encrypts its own traffic. It refuses a remote `redis://` the same way: use
    `rediss://`, or set `CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_ALLOW_INSECURE=true` on such a network.
    A loopback address or a socket is exempt (images up to v0.1.5 also require `JWT_SECRET`, which
    nothing reads: the service has no JWT support). Checked 2026-10-19 with a locally built image on a fresh
    PostgreSQL 18 and Redis: all 17 migrations applied, the service started,
    `/_ping` answered 200 and `/api/contacts` answered 401 (authentication on).
    Since axa 0.11 (CRM-T228) the database setting is `DB_URL`, and the probes are
    `/_health/live`, `/_health/ready` and `/_health/startup`; images before it read
    `DATABASE_URL` and answer on `/_ping`, `/_health` and `/_readiness`.
    Since axa 0.17 (CRM-T254) the binary has a `health` command for an image with no `curl`:
    `contact-relationship-management health` asks `/_health/live` on this machine, `--ready`
    asks `/_health/ready`, and `--port` names another port; it exits non-zero unless the answer
    is `2xx` within five seconds, and connects to no database.
    A `start` without `--worker` runs no background jobs; run a second container
    with `--worker` for campaign sends (the image's entrypoint is already `start`, so the
    argument is `--worker`, not `start --worker`). **Releases up to v0.1.3 have a bug here (fixed in v0.1.4):**
    a worker-only container sends with the simulated sender and marks the campaign delivered
    while no mail leaves; use `--server-and-worker` in one container on those releases (see the service changelog).

## 2. Database

- PostgreSQL 19, TLS required between service and database, a dedicated role
  with DML only, a separate migration role.
- **Post-quantum key exchange (CRM-R112):** the service's own connection to the database does **not** offer the hybrid
  yet (CRM-T357, [inventory](../post-quantum-cryptography/inventory.md)). Where that traffic could be recorded, tunnel
  it through something that does. For other clients of the server, set
  `ssl_groups = 'X25519MLKEM768:X25519:prime256v1'` (OpenSSL 3.5 or later) and test each one. Offer
  `X25519MLKEM768` on the proxy in front of the API and the UI, and check what is negotiated:
  `openssl s_client -connect <host>:443 -tls1_3 -groups X25519MLKEM768 </dev/null 2>&1 | grep -i group`.
- **Encryption at rest:** use an encrypted volume or managed-database
  encryption with a customer-managed key. The application also encrypts the
  contact channel and activity text (CRM-T41): set `CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS`
  (`id:base64,...`, 32-byte keys, first is active) or `CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS_FILE`
  from your secret manager, and `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_FIELD_ENCRYPTION=1` so a missing
  key stops the service instead of storing plaintext. Keys that are set but cannot be loaded (an invalid list
  or an unreadable file) stop the service whether or not encryption is required. Back up the keys
  separately from the database: losing them makes the data unreadable.
  Audit snapshots and the event outbox may hold copies and are not encrypted.
- **Backups:** continuous WAL archiving or daily full plus frequent
  incrementals; encrypt backups; keep at least one copy off the primary
  account or region. Test a restore at least quarterly and record the result.
- **Leaving:** `task export_attachments dir:<empty directory>` hands over the attached files readable; see
  [exit-erasure-certificate.md](exit-erasure-certificate.md) before destroying any key.
- **Attachment files:** after a restore, and from time to time, run `task orphan_files`. It lists the files older
  than an hour that no attachment names (an upload stopped half way, or a removal an earlier release lost) and changes
  nothing. `task orphan_files apply:yes` removes them and cannot be undone; it refuses when no stored file is named
  by any attachment, which means the directory and the database are not a pair. A database restored from a backup
  older than the files makes the newer files orphans: decide whether they should be kept before applying.
- **Audit chain:** after a restore, call `GET /api/audits/verify`; a broken
  chain after restoring from backup means the backup or the live data was
  altered.
- **Retention:** schedule `POST /api/retention/sweep` (admin or service
  credential) at the cadence your policy states, and keep the audit rows it
  writes.

## 2a. Break-glass review

Alert on audit rows with action `break_glass_granted`. A reviewer other than
the grantee works the queue from `GET /api/break-glass` (the `unreviewed`
count) and records the outcome with `POST /api/break-glass/{pid}/review`.
Define your own review deadline (for example one working day) and report
overdue reviews.

## 3. Audit chain anchoring

The chain proves internal consistency. Deleting the newest rows leaves a valid
shorter chain, so anchor the head outside the database:

1. On a schedule (at least daily), call `GET /api/audits/verify`.
2. Alert if `ok` is false.
3. Write `head` and `rows` to storage the database operators cannot alter
   (object-lock bucket, WORM log, or a separate team's system).
4. On investigation, compare the stored `head` with a recomputed chain.

Do not disable the `audit_logs_append_only` trigger. Dropping it needs the
table owner, so keep the owner role out of day-to-day use.

## 4. Key management

- Token verification keys come from the identity provider's key endpoint and
  rotate there. Confirm rotation works in staging before go-live.
- Secrets (database URL, SMTP, any signing keys) come from your secret manager
  at runtime, never baked into images or committed.
- Record who can read each secret and review quarterly.

### Rotating the field keys

1. Add a new key **first** in `CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS`, keeping the old one after it.
2. Roll the service so every replica has both.
3. Run `cargo run -- task rotate_field_keys` (idempotent; it also seals any
   legacy plaintext) and confirm it reports zero on a second run.
4. Only then remove the old key. A value sealed under a removed key cannot be
   read and the service returns an error for that row.

### The do-not-contact key

`CONTACT_RELATIONSHIP_MANAGEMENT_DO_NOT_CONTACT_KEY` is optional. Unset, an erasure keeps nothing, and a person who comes
back starts with no consent recorded. Set, an erasure keeps a fingerprint of a person who had asked not to be contacted,
so that marketing stays stopped if they are added again (CRM-T379).

- Decide with your privacy adviser before setting it, and record the decision: the fingerprint is likely to count as
  personal data.
- Use at least 32 random bytes, from your secret manager. Never store it in the database or its backups.
- Do not change it. The fingerprints are one-way, so they cannot be made again under a new key: the earlier ones would no
  longer match, and those people could be sent marketing again. Losing it has the same effect.
- To stop keeping fingerprints, unset the key and delete the rows of `do_not_contact_fingerprints`.

## 5. Logging and monitoring

- Logs are JSON on stdout; ship them to a central store with at least the
  retention your regime requires (HIPAA documentation: six years;
  adjust to local law). Logs carry no request bodies by default.
- Alert on: failed authentication spikes, `ok:false` from audit verify, 5xx
  rate, database connection exhaustion, backup failure, certificate expiry.
- Scrape metrics from the monitoring network only.
- **A change with no audit row (CRM-T343).** Alert on `writes_without_audit_total > 0`: a change
  under `/api` succeeded without an audit row on a route not listed as making none. It is a defect
  in the service, not an attack; the log line names the method and route. Report it.
- **Jobs waiting for a person (CRM-T384).** A campaign send whose worker was lost is not run again by
  itself: once its worker has sent no heartbeat for the queue's `stale_minutes` (60 by default), the
  queue keeps it as `needs_review`; until then it reads `running`. Scrape `/metrics.prom` from a process started with
  `WORKER_MODE=BackgroundQueue` and alert on `jobs_needs_review > 0 and job_queue_counts_read == 1`; a
  process with no queue reports `job_queue_counts_read 0` and zeros that mean nothing. A rising
  `jobs_oldest_ready_seconds` means no worker is running jobs. `GET /api/operations/jobs/waiting`
  (admin) lists what waits and since when, and the campaign it is for. To go on with the campaign, release the job on
  `/jobs` in the web UI or with `POST /api/operations/jobs/{pid}/release`: contacts already marked sent are not sent
  again. If the campaign was run again meanwhile, or can no longer be run, clear the job instead
  (`POST /api/operations/jobs/{pid}/clear`). Both are audited. A campaign send that failed is listed there too
  (CRM-T437): the service log has the error; release the job once its cause is gone. One whose
  delivery was handed to the provider when the worker was lost is sent again only if the campaign's
  `unknown_outcome` is `resend`; otherwise it is recorded as failed and counted in the run's audit row
  as `unknown_not_resent` (CRM-T380). Campaigns that existed before that setting
  are `resend`; review each one after the upgrade, and move a newsletter to `do_not_resend` with
  `PUT /api/campaigns/{pid}/unknown-outcome` or on the campaign's page in the web UI (CRM-T413).
- **Example alert rules.** `contact-relationship-management-service-with-rust/config/prometheus-alerts.example.yml`
  holds Prometheus rules for the two items above, for ready jobs not being run, failed jobs and a process
  that is not reading the queue. A unit test holds every metric it names to the service's registry, and
  `prometheus-alerts.test.yml` beside it is a `promtool test rules` file: each rule fires on the series it is
  written for, and the job rules stay quiet while `job_queue_counts_read` is 0. Both passed under promtool
  from Prometheus 3.16.0 on 2026-12-13 (the command is at the top of the test file); the gate does not run
  them. Add your own rules for the rest of the alert list above, which the service has no metric for.

## 5a. Scheduled calls

The server makes task reminders, SLA-breach notifications and due workflow runs on its own, every minute. The work
below happens only when something calls its route, so schedule each with cron, a systemd timer or your platform's
scheduler. Until it is called, nothing closes, sends or is deleted, whatever the settings say.

| Call | What it does | Suggested interval |
| --- | --- | --- |
| `POST /api/sla/sweep` | Records SLA breaches, applies waiting limits and closes tickets resolved for longer than "Close after resolved for (days)" | 5 minutes |
| `POST /api/nurture/advance` | Sends the nurture steps that are due, at most 500 enrolments a call | 5 minutes |
| `POST /api/webhook-subscriptions/relay` | Sends new events to webhook subscriptions and retries the ones due | 1 minute |
| `POST /api/retention/sweep` | Deletes what is past its retention horizon (section 2) | daily, or as your policy states |

Each call takes a bearer token of a service or administrator account and no body:

```bash
curl --fail --silent --show-error -X POST \
  -H "Authorization: Bearer ${CRM_SERVICE_TOKEN}" https://crm.example.org/api/sla/sweep
```

Alert when a scheduled call fails or stops running: the service does not notice that it was not called. Publishing the
event outbox and the audit stream are command-line tasks (`task publish_events`, `task stream_audit`) and need the same.

## 6. Vulnerability and change management

- CI runs `cargo audit`, `cargo deny`, `pnpm audit`, and publishes SBOMs on
  every change. Review a failure the same day.
- Dependabot (`.github/dependabot.yml`) opens weekly pull requests for Cargo,
  npm, the pinned base-image digests, and the GitHub Actions. Digest pins do
  not update themselves; without these pull requests they would freeze on
  vulnerable layers.
- Patch critical dependency advisories within 72 hours, high within 14 days,
  or record a risk acceptance.
- Every change lands by pull request; the sole-maintainer limit is stated in
  [GOVERNANCE.md](../../GOVERNANCE.md). A deployer needing two-person review
  should add it at their fork or deployment pipeline.

### Verify a release before deploying it

A tag `vX.Y.Z` runs `.github/workflows/release.yml`. It waits for the CI workflow to succeed on the tagged
commit, which must be on `main`, and publishes nothing if it does not (CRM-T423). It then pushes
`ghcr.io/<owner>/<repo>/service` and `/ui`, signs each image by digest with
keyless cosign (the workflow's OIDC identity; no key to store), and attaches a
build-provenance attestation and signed CycloneDX SBOMs. Before deploying,
verify the image you will run:

> **Cosign version.** Releases up to v0.1.1 were signed with cosign 2; from v0.1.2 the
> workflow installs cosign 3 (cosign-installer 4). Verify with cosign 3 or later. Checked
> on `v0.1.2-rc.1` (2026-10-20): cosign 3.1.3 verifies both the cosign 3 signatures and the
> older cosign 2 ones (v0.1.1); cosign 2.5.3 does **not** verify the new ones (it reports
> "no signatures found"). Upgrade the verifier before upgrading what you deploy.

```bash
cosign verify ghcr.io/<owner>/<repo>/service:vX.Y.Z \
  --certificate-identity-regexp '^https://github.com/<owner>/<repo>/\.github/workflows/release\.yml@refs/tags/v' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
gh attestation verify oci://ghcr.io/<owner>/<repo>/service:vX.Y.Z --owner <owner>
```

Deploy by digest (`image@sha256:...`), not by tag. Refuse an image that fails
either check.

## 7. Incident response

1. **Detect and contain:** revoke the affected credentials, isolate the
   service, preserve logs and a database snapshot.
2. **Assess:** run `GET /api/audits/verify`; use `GET /api/audits/{pid}` and
   the owner-scoped audit query to determine what was read or changed. A read
   of a contact, lead, ticket or account, of what hangs off one (files, custom
   fields, tags, links, merge history), and each list, search, report,
   dashboard and insight request writes a row (CRM-R104); a list row holds a
   count, not which records were returned. Not audited: a person's own
   notifications, and the six reads CRM-R104 lists as not a record. No row holds the reader's network address;
   take that from the ingress logs.
3. **Notify:** supervisory authority within 72 hours of awareness where
   personal data is at risk (GDPR Art. 33); affected individuals without undue
   delay if high risk (Art. 34); HIPAA breach rule: individuals within 60 days
   (§164.404) and HHS per §164.408; sector rules (NHS DSPT, FedRAMP incident
   reporting) as applicable.
4. **Recover and review:** restore from a verified backup if needed, rotate
   secrets, write a post-incident review, update this runbook.

Reporting a vulnerability in the software itself: [SECURITY.md](../../SECURITY.md).

## 8. Before go-live checklist

- [ ] Authentication on; policy mounted; persona matrix tested (CRM-G1)
- [ ] Send-path review complete against the data-protection and e-marketing law of every jurisdiction this deployment sends to, GDPR and PECR first (CRM-G2); ESP contract signed
- [ ] DPIA complete and signed off
- [ ] Encryption at rest and in transit verified
- [ ] Backup restore tested; audit chain verifies after restore
- [ ] Chain-head anchoring running
- [ ] Penetration test done; findings closed (CRM-T42)
- [ ] Accessibility statement published; manual assistive-technology test done
- [ ] Alerts in place for those listed in section 5, among them `jobs_needs_review`; someone is named to look at `/jobs`
- [ ] Ingress logs kept with the reader's address for as long as the audit trail, since the trail has none
- [ ] Incident contacts and on-call defined
- [ ] The calls and tasks of section 5a are scheduled, and a failed or missing run alerts

## Chaos test before a release

Run `scripts/chaos.sh` (needs podman, python3 and a built service binary). It uses its own
containers, a small TCP proxy (`scripts/chaos-proxy.py`) between the service and PostgreSQL, and
its own database, and removes them afterwards. It breaks, one at a time, and checks that the
service recovers without a restart and that no merge is left half done (CRM-R25, CRM-T65, CRM-T71):

- Redis stopped and frozen; PostgreSQL stopped and frozen.
- The network to PostgreSQL: packets dropped (no answer), connections reset, and slow (100 ms and
  4 s per chunk).
- Eight merges racing for one contact (exactly one wins).
- The service killed with SIGKILL in the middle of a burst of merges.
- The service killed **just after a COMMIT**, before it can answer: the merge is committed once,
  with one audit row and one outbox event; a retry is refused as already merged. The same for a
  create retried with an `Idempotency-Key`: one contact, and the retry creates no second.
- Failover: the primary is killed, a streaming replica is promoted, and the proxy is pointed at
  it. Writes acknowledged after the replica had caught up all survive; writes acknowledged an
  instant before the kill are counted and reported (informational, because replication is
  asynchronous). Merges and the audit chain verify on the promoted database.

Last run 2026-10-20: 71 checks passed.

**What it does not cover:** a full disk, a clock jump, a replica that lags by minutes, a
failover orchestrated by a real tool (Patroni, a managed service) or an ingress, TLS, or more
than one service replica. One finding to know: a create that crashed after committing, retried
with the same `Idempotency-Key` within two minutes, gets `409` (the first attempt looks still
running). The service takes such a key over after two minutes, and a retry then would run
again and could create a duplicate. That window is in the design (`src/idempotency.rs`); the
script does not wait it out.

### Running a built image

`scripts/image-smoke.sh IMAGE` runs an image as a deployment would and uses it: production mode
with a read-only root, no capabilities, non-root, authentication on with real signed tokens (admin,
rep and reader personas), field encryption required, the event outbox, the image's own `db migrate`,
then a workflow (create, merge, unmerge, a link, the audit chain) and a second phase with a mail
server where a campaign run stays queued until a `--worker` container starts. Production refuses
unverified SMTP certificates, so phase 2 runs the same image in development mode. 27 checks. Run it
against a candidate image before tagging. A private ghcr.io package needs a login first
(`gh auth token | podman login ghcr.io -u <user> --password-stdin`).

On 2026-10-20 it ran the released v0.1.3 image: phase 1 passed, and phase 2 found the worker bug
above. It passed 27 of 27 on a local build with the fix. The released image is `linux/amd64` only
(podman warned on an arm64 host and ran it under emulation).
On 2026-10-21 it ran the released v0.1.4 image (`sha256:4cefa8b7…`): 27 of 27 passed.
Releases up to v0.1.4 are `linux/amd64` only. From `v0.1.5-rc.1` the images are multi-arch (amd64 and arm64, each built
on a native runner); the same script passed 27 of 27 on the pulled arm64 image on 2026-10-21 (CRM-T74).
v0.1.5 is the first stable release published that way: both images are indexes with amd64 and arm64, provenance
verified with `gh attestation verify` and with `cosign verify` (cosign 3.1.3), and the script passed 27 of 27 on the pulled
arm64 image (2026-10-21).
On 2026-11-17 (CRM-T256) it passed 31 of 31 on an image built from `0fcd28a` (axa 0.17) with Podman,
including three checks of the image's `health` command, which an image without it skips. The released
v0.1.5 image no longer passes: it predates the move to axa (CRM-T228), reads `DATABASE_URL` rather than
`DB_URL` and serves `/_ping`. v0.2.0 (2026-11-18, CRM-T267) is the first release after the move: it passed 31 of 31 on the pulled arm64 image, with no registry login, and
`gh attestation verify` traced both images to `release.yml` at `v0.2.0` from `f52b522`. Both packages
are public from v0.2.0, so a pull needs no login.
The UI image has its own check, `scripts/ui-image-smoke.sh` (hardened flags, headers, tour off and on); it passed 23 of 23
on the pulled v0.1.5 UI image, and 23 of 23 on the pulled v0.2.0 UI image (arm64, no login).
Those releases predate CRM-T92's safer default; current source keeps the guided tour off unless the
operator explicitly sets `CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR=on` (INSTALL.md).

### Migrating a database that holds data

`scripts/migrate-with-data.sh` seeds a database through the API, rolls it back one
migration, migrates forward with the data in place, then merges 150 pairs and checks the
result. Run it before shipping a migration that touches an existing table. On
2026-10-20 it showed migration 17 changing no existing row and taking about 13 ms at 300
contacts (adding a nullable column is a metadata change in PostgreSQL, so it should not
grow with table size; that is reasoning, not a measurement on a large table).

Migration 54 (CRM users named by `person:`, CRM-D18) **rewrites rows** rather than adding a
column: every owner, assignee, quota and team reference held as `worker:<uuid>`. It updates each
column in one statement, so its time and its locks grow with the tables; it disables the
`updated_at` trigger on seven tables for its own updates and turns it back on. On 2026-10-30
`scripts/migrate-person-refs.sh` ran it up, down and up against 500 deals, contacts and tasks
with all its checks passing; it has not been timed on a large table. Run it in a maintenance
window on a large database.

## OAuth 2.0 in front of the service

The GDS standard says to use OAuth 2.0, never basic authentication, and to
avoid API keys. The service follows that by being a resource server only: it
issues no tokens. On every request it checks the bearer token's signature,
issuer, audience and expiry (`401` otherwise), then the scope and policy.

- **Humans:** the UI signs the person in against the identity provider
  (authorisation code with PKCE) and keeps the token server-side in a session
  cookie; the browser never holds it.
- **Services:** a calling system gets a token from the identity provider by
  client credentials (or token exchange to act for a user) and sends it as
  `Authorization: Bearer`.
- **Which tokens:** Keycloak access tokens (the shipped image is built with the
  `keycloak` feature; set `CONTACT_RELATIONSHIP_MANAGEMENT_KEYCLOAK_*`) or PASETO v4.public tokens
  (`CONTACT_RELATIONSHIP_MANAGEMENT_PASETO_KEYS_URL`). Another OAuth 2.0 provider is not supported unless it
  issues one of those.
- **Lifetime:** the identity provider sets it. Keep access tokens short (minutes)
  and rotate signing keys; the PASETO key set is refreshed from its URL.
- **Not covered here:** the identity provider itself, its client registrations
  and its own hardening. Those belong to the deployer.
