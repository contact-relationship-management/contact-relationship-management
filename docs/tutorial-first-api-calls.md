# Tutorial: first calls to the API

This tutorial starts the demo service and uses `curl` to record a contact, record consent, run a simulated campaign and
check the audit trail. It takes about ten minutes after the first build.

The demo has sign-in turned off and simulates email. Use fictional data only.

## Prerequisites

- [Git](https://git-scm.com/)
- [Podman](https://podman.io/) with `podman compose` (Docker with `docker compose` also works)
- `curl`

Rust, Node.js and the other repositories of the family are not required.

## Step 1: start the demo

```bash
git clone https://github.com/contact-relationship-management/contact-relationship-management.git
cd contact-relationship-management
podman compose up --build
```

The first build compiles the service and takes several minutes. In a second terminal, confirm that the service answers:

```bash
curl http://localhost:1241/_health/live
```

## Step 2: record a contact

A contact holds a reference to a person, in the form `person:<uuid>`. The person's own record belongs to a separate
person service; the demo does not need one.

```bash
curl -s -X POST http://localhost:1241/api/contacts \
  -H 'content-type: application/json' \
  -d '{"person_ref":"person:11111111-1111-4111-8111-111111111111","display_name":"Ada Example"}'
```

The answer is the contact's identifier:

```json
{"pid":"f4bb6496-2a0e-4f06-8844-7c69885eb68b"}
```

Keep it for the next steps. Yours will differ.

```bash
CONTACT=f4bb6496-2a0e-4f06-8844-7c69885eb68b
```

## Step 3: run a campaign before consent is recorded

A campaign goes to a segment. Create a segment that matches every contact, then a campaign, and schedule it.

```bash
curl -s -X POST http://localhost:1241/api/segments \
  -H 'content-type: application/json' \
  -d '{"name":"Everyone","filter":{}}'
```

```bash
SEGMENT=<the pid from the answer>
curl -s -X POST http://localhost:1241/api/campaigns \
  -H 'content-type: application/json' \
  -d '{"name":"Welcome","currency":"EUR","segment_pid":"'$SEGMENT'","subject":"Hello","body":"Hello from the CRM."}'
```

```bash
CAMPAIGN=<the pid from the answer>
curl -s -X POST http://localhost:1241/api/campaigns/$CAMPAIGN/status \
  -H 'content-type: application/json' -d '{"to":"scheduled"}'
curl -s -X POST http://localhost:1241/api/campaigns/$CAMPAIGN/run
```

The run completes with `"recipients":0`. The contact has no recorded consent, so the campaign leaves the contact out.
A campaign that is still a draft answers `422` with `campaign is draft — schedule it first`.

## Step 4: record consent and run a second campaign

```bash
curl -s -X POST http://localhost:1241/api/contacts/$CONTACT/consent \
  -H 'content-type: application/json' \
  -d '{"action":"granted","source":"web form"}'
curl -s http://localhost:1241/api/contacts/$CONTACT/consent
```

The second call lists the consent history: one entry, `granted`, for the purpose `marketing` on the channel `email`.

Create and schedule a second campaign as in step 3, with another name, and run it. This time the answer has
`"recipients":1` and `"delivered":1`. The delivery is simulated: no message leaves the machine.

```bash
curl -s http://localhost:1241/api/campaigns/$CAMPAIGN/deliveries
```

```json
{"campaign_pid":"84fb93b8-1255-4874-a299-2d691b85f5c2","total":1,"remaining":0,"by_state":{"sent":1}}
```

## Step 5: withdraw consent

```bash
curl -s -X POST http://localhost:1241/api/contacts/$CONTACT/consent \
  -H 'content-type: application/json' \
  -d '{"action":"withdrawn","source":"phone call"}'
```

A third campaign, created, scheduled and run in the same way, again completes with `"recipients":0`.

## Step 6: read the audit trail

Each change and each read of a contact is recorded.

```bash
curl -s http://localhost:1241/api/audits/$CONTACT
```

The answer lists the entries for this contact, newest first. Each entry carries the hash of the entry before it, so a
later alteration can be detected:

```bash
curl -s http://localhost:1241/api/audits/verify
```

```json
{"ok":true,"rows":16,"legacy_rows":0,"head":"sha256:b486…","first_break":null}
```

The number of rows depends on the calls made.

## Step 7: browse the API

The service publishes its own description at `http://localhost:1241/api-docs/openapi.json` and a browsable copy at
`http://localhost:1241/swagger-ui`.

## Step 8: stop the demo

Press Ctrl+C in the first terminal, then:

```bash
podman compose down
```

The demo database is held in memory and is discarded.

## What the demo does not show

- **Sign-in.** The demo accepts every caller. A deployment in the `production` environment refuses to start without
  authentication. See [authentication](../spec/auth.md).
- **Real email.** Delivery is simulated until a mail mode is configured. See
  [sending email](../INSTALL.md#sending-email).
- **The web interface.** It runs from its own directory. See [the guided tour](tutorial-first-tour.md).

## Next steps

- [Install and use](../INSTALL.md) describes configuration.
- [Path to production](../locales/en-us/path-to-production/index.md) lists the evidence required before real records
  are used.
- [The family bridges](tutorial-family-bridges.md) describes the optional connections to other systems.
- [The specification](../spec/index.md) defines the system's behaviour.

This is demonstration software. Use synthetic data only.
