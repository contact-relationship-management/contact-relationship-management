# AGENTS.md — Contact Relationship Management

Entry point for AI coding agents at the repository root. Five projects live here; each has its own, longer
`AGENTS.md`. [`llms.txt`](llms.txt) and [`llms.json`](llms.json) list every document.

| Project | Directory | Guide |
| --- | --- | --- |
| Service (Axum and axa REST API, PostgreSQL) | `contact-relationship-management-service-with-rust` | [AGENTS.md](contact-relationship-management-service-with-rust/AGENTS.md) |
| Domain rules (pure Rust library, in the service's workspace) | `contact-relationship-management-service-with-rust/contact-relationship-management-domain` | [README.md](contact-relationship-management-service-with-rust/contact-relationship-management-domain/README.md) |
| Matcher (pure Rust library) | `contact-relationship-management-matcher-with-rust` | [README.md](contact-relationship-management-matcher-with-rust/README.md) |
| Client UI (SvelteKit, Svelte 5) | `contact-relationship-management-ui-with-svelte` | [AGENTS.md](contact-relationship-management-ui-with-svelte/AGENTS.md) |
| iOS app (Swift, SwiftUI, Lily for Swift) | `contact-relationship-management-mobile-app-with-swift` | [AGENTS.md](contact-relationship-management-mobile-app-with-swift/AGENTS.md) |
| Android app (Kotlin, Jetpack Compose, Lily for Kotlin) | `contact-relationship-management-mobile-app-with-kotlin` | [AGENTS.md](contact-relationship-management-mobile-app-with-kotlin/AGENTS.md) |

Rust 1.100.1 (pinned in `rust-toolchain.toml`; the crates declare `rust-version = "1.99"`, two releases behind stable 1.101), Node 26, pnpm,
Podman. The mobile apps need Xcode 16 or later (Swift 6) or a JDK 17+ with the Android SDK; Lily for Swift and Kotlin is fetched
at a pinned commit by `scripts/fetch-lily.sh` ([spec/mobile-apps](spec/mobile-apps/index.md), CRM-D28).

## Works on its own

This repository must build, run and be tested **without** the project-portfolio or workforce-planning repositories.
Nothing may depend on their code or paths. A bridge to them is opt-in, configured by URL, off while unset, and carries
references and counts, never a record ([`docs/tutorial-family-bridges.md`](docs/tutorial-family-bridges.md)). A change
that makes a sibling required is a bug.

## How work is done here

1. **Spec first.** [`spec/`](spec/index.md) is the source of truth; the live task queue is
   [`spec/tasks.md`](spec/tasks.md) (`CRM-T*`, traced to `CRM-D*` and `CRM-R*`). A behavioural change is one commit with
   a spec edit, a code edit and a test edit.
2. **Stage named files**, never `git add -A`, and look at CI after a push.
3. **Say plainly what is not built or not tested.** Every change records what was not done or not verified. Do not
   weaken a guard or a census test to get green; fix the cause or record why.
4. **Security gates are part of the change.** Actions are pinned to a commit SHA and images to a digest
   (`python3 scripts/check-actions-pinned.py`), history is secret-scanned (reviewed findings, with reasons, in
   `.gitleaksignore`), and workflows pass `zizmor`. Do not add a finding to `.gitleaksignore` without reading it.
5. Strings in other languages are machine-written until a speaker reviews them. Never claim a translation is reviewed.

## Gates

`scripts/ci-check.sh <stage>` is the one entry point for every CI check, so GitHub Actions and Woodpecker run the same
commands. The stages are `fmt`, `clippy`, `test`, `test-db`, `front-end`, `e2e`, `site`, `scripts`, `lint`, `pins`,
`secrets`, `mutants`, `mutants-diff`, `bench`, `supply-chain`, `semver`, `api-types`, `coverage`, `mobile-swift` and `mobile-kotlin`; `smoke` runs cheap-first local checks (respecting `CRM_CI_ONLY` over `docs scripts site matcher ui service swift kotlin`), `changed` classifies the diff via `scripts/ci-changes.sh --local-projects` and runs `smoke` for affected slices, `all` runs every
stage but `mutants`, `mutants-diff`, `bench`, `smoke`, `changed` and the two mobile stages, and
`pre-push` runs `smoke` by default (set `CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE=full` for the full pre-push set). A pass of `all` on a clean tree is recorded by `scripts/attest.sh`. A CI step that checks anything outside the script fails `pins`
(`scripts/check-ci-entry-point.py`). `scripts/install-pre-push.sh` installs a hook that runs `pre-push` on the commit
being pushed and deduplicates verified slices across mirrored remotes via `<git common dir>/ci-gate.stamp`; `CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH="why" git push` skips it and records the reason. `scripts/nightly.sh` runs the slow jobs on
`origin/main`, and `scripts/install-nightly.sh` schedules them with launchd.

```bash
scripts/ci-check.sh fmt && scripts/ci-check.sh clippy && scripts/ci-check.sh test
scripts/ci-check.sh lint            # typos, zizmor, rumdl
python3 scripts/check-actions-pinned.py
# database tests need PostgreSQL 19 and Redis 8; this starts them on free ports and stops them afterwards
scripts/ci-services.sh run test-db
```

A one-command demo (sign-in off, synthetic data only) is `podman compose up --build` ([`compose.yaml`](compose.yaml)).

## Things that are easy to get wrong

- A contact is a person-service record: store the `person:<uuid>` reference, never a copy of a name or address. See
  the scope boundary in [`spec/scope.md`](spec/scope.md).
- Consent comes first: nothing is sent to a contact without recorded consent, and a bridge never grants it.
- Production refuses to start without authentication. Demo settings (`CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH=0`) are for synthetic data only.
  `CONTACT_RELATIONSHIP_MANAGEMENT_ALLOW_INSECURE=1` overrides the refusal; never set it for a deployment that holds real or
  health-related data.
- Use Podman in instructions and scripts; CI still builds with Docker.
