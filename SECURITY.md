# Security Policy

This is the security policy of the Contact Relationship Management project: how to report a
vulnerability, what the project does with a report, and when a fix and an advisory are published.
It is kept to by the sole maintainer ([MAINTAINERS.md](MAINTAINERS.md)). The response times below
are targets, not contractual commitments. This policy is not legal advice and has not been reviewed
by a lawyer.

A machine-readable summary is published at
<https://contact-relationship-management.github.io/.well-known/security.txt> (RFC 9116).

## Status of the software

This software is not ready for production ([path to production](locales/en-us/path-to-production/index.md)).
It holds synthetic data only, and it sends no real email unless a real mail mode is configured
(see [INSTALL.md](INSTALL.md#sending-email)). It is not intended for production exposure until the
production gates in [spec/tasks.md](spec/tasks.md) (CRM-G1, authentication activation; CRM-G2,
GDPR/PECR review) are closed. No independent penetration test has been done (CRM-T42); see the
[brief for an independent security tester](locales/en-us/for/independent-security-tester/index.md).

A vulnerability is still worth reporting now: the policy applies to the code as it stands.

## Scope

In scope:

- The Rust service (`contact-relationship-management-service-with-rust`), domain library
  (`contact-relationship-management-service-with-rust/contact-relationship-management-domain`),
  and matcher library (`contact-relationship-management-matcher-with-rust`).
- The Svelte UI (`contact-relationship-management-ui-with-svelte`), including its server-side proxy.
- The iOS Swift app (`contact-relationship-management-mobile-app-with-swift`) and Android Kotlin app
  (`contact-relationship-management-mobile-app-with-kotlin`).
- The project website (`contact-relationship-management.github.io`).
- The container images published from this repository, the release workflow and its signatures and
  provenance, and the other GitHub Actions workflows.
- The default configuration, the demo `compose.yaml`, and the installation instructions, where
  following them as written leaves a deployment exposed.

Out of scope:

- A deployment run by someone else. Report it to whoever runs it.
- A vulnerability in a dependency that this project does not make worse. Report it upstream; a
  report here is still welcome when this project uses the dependency in an exposed way.
- The demo settings (`CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH=0`), which are for synthetic data only and are documented as
  open, unless they can be turned on by accident or reached from a production configuration.
- Volume denial of service, social engineering, physical access, and findings that need a
  compromised maintainer account or machine.
- Missing hardening with no demonstrated effect, such as a header the project has chosen not to
  send, unless it leads to an attack.

## Reporting a vulnerability

Report privately, by email to <joel@joelparkerhenderson.com>, or through GitHub's private
vulnerability reporting: the "Report a vulnerability" form on the repository's Security tab
(<https://github.com/contact-relationship-management/contact-relationship-management/security/advisories/new>), which only the maintainer can read. Do not open a public issue, discussion or pull request for a vulnerability.

Include:

- what the vulnerability is, and what an attacker gains;
- the affected component and the version or commit;
- the steps to reproduce it, with a proof of concept if there is one;
- whether it is known to anyone else, or is being exploited;
- how you would like to be credited, if at all.

Use synthetic data in a report. The project has no encryption key for reports; if the details are
sensitive, say so in a first email without them, and a way to send them will be agreed.

## What happens after a report

| Step | Target |
| --- | --- |
| Acknowledgement of the report | 7 days |
| Triage: confirmed or not, with a severity | 14 days |
| A fix or mitigation for a critical issue | 14 days after triage |
| A fix or mitigation for a high issue | 30 days after triage |
| A fix or mitigation for a medium issue | 90 days after triage |
| A fix for a low issue | the next release |

The reporter is kept informed at each step, and told if a target will be missed and why. A report
that is not accepted is answered with the reason.

### A vulnerability found upstream

The same targets cover a vulnerability in a dependency or a base image, counted from the day a fix
is available upstream, not from a report:

| Severity | Fix, update or mitigation |
| --- | --- |
| Critical | 14 days after a fix is available |
| High | 30 days after a fix is available |
| Medium | 90 days |

While no fix exists, the project records the alert with the reason it does or does not apply (a
feature that is off by default, for example) and looks again at each release. A release note names
every vulnerability the release fixes, upstream ones included, with its identifier. These are targets,
not commitments, like the table above.

## Severity

Severity is rated with the Common Vulnerability Scoring System, version 4.0 (CVSS v4.0), base
score, for the software as documented, with its production settings:

| Rating | CVSS v4.0 base score |
| --- | --- |
| Critical | 9.0 to 10.0 |
| High | 7.0 to 8.9 |
| Medium | 4.0 to 6.9 |
| Low | 0.1 to 3.9 |

A finding that exposes personal data or consent records, defeats authentication or authorization,
breaks the audit chain, or sends mail to a contact without recorded consent is rated at least high,
whatever its score. These are the controls the project's
[risk management](spec/compliance/risk-management.md) depends on.

## Coordinated disclosure

- A vulnerability is disclosed when a fix is released, or 90 days after the report, whichever comes
  first. The date can be moved by agreement with the reporter.
- A vulnerability being exploited is disclosed, with any mitigation, within 7 days of the project
  learning of it.
- Each fixed vulnerability gets a GitHub security advisory on this repository, with a CVE requested
  through GitHub, and an entry in [CHANGELOG.md](CHANGELOG.md) and the component's changelog. The
  advisory names the affected and fixed versions, and credits the reporter if they want it.
- The reporter is asked to keep the details private until the advisory is published.

## Supported versions

Only the latest commit on `main` is supported. A fix lands on `main` first and is released in the
next tag; earlier releases are not patched. The latest release is v0.8.2 (2027-01-02); v0.2.0 was the first on axa; v0.1.5 and earlier differ from
`main` in their configuration and probes.

## Safe harbour

The maintainer will not pursue or support legal action against research done in good faith under
this policy: research that stays in scope, uses only accounts and data of your own or synthetic data,
does not degrade a service for others, stops and reports as soon as it reaches data that is not
yours, and keeps the details private as described above. This applies to the maintainer's own
rights only. It cannot bind anyone else who runs this software, and it does not authorize testing a
deployment you do not run.

## How the project keeps itself secure

- Dependencies are pinned by lockfile (`Cargo.lock`, `pnpm-lock.yaml`), and new releases wait out a
  cooldown before they are taken. The Lily Design System's npm packages (`@lilydesignsystem/*`) are exempt
  (CRM-D30). `scripts/ci-check.sh supply-chain` checks known vulnerabilities,
  licences and sources, and writes the SBOMs to `sbom/`. The two mobile stages write one for each app
  (`scripts/mobile-sbom.py`); those two are not audited and not attached to a release.
- GitHub Actions are pinned to a commit and images to a digest (`scripts/check-actions-pinned.py`),
  workflows pass `zizmor`, and history is scanned for secrets (`.gitleaksignore` holds the reviewed
  findings).
- Release images are built on GitHub's runners, signed, and carry build provenance
  ([operations runbook](spec/compliance/operations-runbook.md)).
- The Rust service and its domain crate forbid `unsafe` code (`#![forbid(unsafe_code)]`), and the
  service has no JWT code, because tokens in this family are PASETO.
- Production refuses to start without authentication.

## Inbound requests that are not signed in

These routes are public even with `CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH` on.

These check a secret of their own:

- `POST /webhooks/email` (`CONTACT_RELATIONSHIP_MANAGEMENT_WEBHOOK_SECRET`; `X-CRM-Timestamp` and `X-CRM-Signature`), and the
  provider callbacks under `/webhooks/email/` (see [INSTALL.md](INSTALL.md#sending-email) for how
  each is checked);
- `POST /webhooks/inbound-email`, a forwarded customer reply, signed as `/webhooks/email` is;
- `POST /api/bridges/wpm/events` (`CONTACT_RELATIONSHIP_MANAGEMENT_WPM_WEBHOOK_SECRET`; `x-wpm-signature`, HMAC-SHA256 over
  `<t>.<body>`, five-minute window), see the [family bridges tutorial](docs/tutorial-family-bridges.md).

The three webhook routes above and the bridge route answer `404` while their secret is unset.

These are for a person or a web page with no account:

- `/unsubscribe/{token}`, `/confirm/{token}` and `/preferences/{token}`: the links sent in mail, each authorised by its
  signed token;
- `/forms/{slug}`: a configured web form, limited to its listed origins and rate limited; `404` for any other slug;
- `/kb/articles`, `/kb/articles/{pid}` and `/kb/articles/{pid}/feedback` (under `/kb/`): published articles only, rate
  limited, and `404` unless `CONTACT_RELATIONSHIP_MANAGEMENT_PUBLIC_KB` is on.

These are for operators, and are public unless `CONTACT_RELATIONSHIP_MANAGEMENT_PROTECT_OPERATIONAL` is on, so keep them
on a private network or turn it on:

- `/api-docs/openapi.json`, `/swagger-ui` and `/metrics.prom`.

The health probes (`/_health/live`, `/_health/ready` and `/_health/startup`) are always public.
