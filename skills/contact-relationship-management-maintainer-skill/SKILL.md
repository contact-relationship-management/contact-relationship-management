---
name: contact-relationship-management-maintainer-skill
description: Expert maintainer workflow for the Contact Relationship Management repository (Rust Axum/axa service with a pure domain crate, matcher library, SvelteKit client, Swift and Kotlin apps, GitHub Pages site, specs in spec/, CRM-T task queue, scripts/ci-check.sh stages, signed multi-arch releases). Use when changing code, specs, tasks, CI, security gates or translations, reviewing a change, preparing a release, or choosing the next task. For running or using the product see contact-relationship-management-skill.
---

# Maintaining Contact Relationship Management

Read the root `AGENTS.md` and the `AGENTS.md` of the project you touch
(`contact-relationship-management-service-with-rust/AGENTS.md`, `...-ui-with-svelte/AGENTS.md`, mobile apps). If this skill
disagrees with a file, the file wins and this skill needs fixing. The user skill is `contact-relationship-management-skill`.

## Map

| Where | What |
|---|---|
| `contact-relationship-management-service-with-rust/` | Axum/axa API; workspace includes `contact-relationship-management-domain/` (pure rules); migrations; `compose.test.yaml` |
| `contact-relationship-management-matcher-with-rust/` | matching library |
| `contact-relationship-management-ui-with-svelte/` | SvelteKit 3 client |
| `...-mobile-app-with-swift/`, `...-with-kotlin/` | apps; Lily fetched at a pinned commit by `scripts/fetch-lily.sh` (`spec/mobile-apps`, CRM-D28) |
| `contact-relationship-management.github.io/` | static docs site, built by `scripts/ci-check.sh site` and exported to the read-only site repo |
| `spec/` | the cross-cutting spec, **single source of truth**; `spec/tasks.md` is the live queue (`CRM-T*`, traced to `CRM-D*` design and `CRM-R*` requirement ids); `spec/lessons/` |
| `locales/`, `docs/`, `sbom/`, `sitemaps/`, `tools/` | role briefs in 16 locales, tutorials, SBOMs, sitemap generator |

## Rules

1. **Spec first**: spec edit + code + tests in one change. A silence in the spec is for the maintainer; record the ruling.
2. **Works on its own**: the repo must build, run and test without the project-portfolio or workforce-planning
   repositories. Bridges are opt-in by URL, off while unset, carry references and counts, never a record. A change making
   a sibling required is a bug.
3. **Contacts are references** (`person:<uuid>`), never copies of identity data. **Consent first**: a bridge never grants it.
4. Stage named files, never `git add -A`; look at CI after pushing. Say plainly what is not built or tested; do not weaken a
   guard or census test to get green.
5. **Security gates are part of the change**: actions pinned to a commit SHA and images to a digest
   (`python3 scripts/check-actions-pinned.py`), history secret-scanned (`.gitleaksignore` entries need a reason and a
   read), workflows pass `zizmor`. A CI step doing a check outside `scripts/ci-check.sh` fails the `pins` stage
   (`scripts/check-ci-entry-point.py`).
6. Never set `CONTACT_RELATIONSHIP_MANAGEMENT_ALLOW_INSECURE=1` anywhere real data lives. Translations are machine-written
   until reviewed; never claim otherwise.
7. Use Podman in instructions and scripts (CI still builds with Docker). Checked arithmetic is a rule
   (`spec/rust-checked-arithmetic`, `scripts/check-checked-arithmetic.py`).

## Gates

`scripts/ci-check.sh <stage>` is the one entry point for every CI check, so GitHub Actions and Woodpecker run identical
commands. Stages: `fmt`, `clippy`, `test`, `test-db`, `front-end`, `e2e`, `site`, `scripts`, `lint`, `pins`, `secrets`,
`mutants`, `bench`, `supply-chain`, `semver`, `api-types`, `coverage`, `mobile-swift`, `mobile-kotlin`; `all` runs all but
`mutants`, `bench` and the two mobile stages; `pre-push` runs the fast ones.

```bash
scripts/ci-check.sh fmt && scripts/ci-check.sh clippy && scripts/ci-check.sh test
scripts/ci-check.sh lint                  # typos, zizmor, rumdl
python3 scripts/check-actions-pinned.py
scripts/ci-services.sh run test-db        # starts PostgreSQL 18 and Redis 8 on free ports, stops them afterwards
scripts/install-pre-push.sh               # hook; CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH="why" git push skips and records why
scripts/attest.sh                         # records a pass of `all` on a clean tree
scripts/install-nightly.sh                # schedules scripts/nightly.sh (slow jobs on origin/main) with launchd
```

Coverage uses cargo-llvm-cov (`make test-coverage` / the `coverage` stage). Do not edit a tree while its gate runs.

## CI and releasing

Workflows in `.github/workflows/`: `ci.yml`, `codeql.yml`, `codeql-swift.yml`, `load-test.yml`, `mutants.yml`,
`release.yml`. A release is a tag `v*`: the workflow builds service and UI images for amd64 and arm64 on native runners,
joins them into multi-arch images, pushes to GHCR and signs them keylessly with cosign, attaching provenance and
CycloneDX SBOMs (verification commands in `spec/compliance/operations-runbook.md`). `scripts/release-version.sh
<service|ui> <tag>` checks the tag equals the manifest version (`Cargo.toml` / `package.json`), so bump those first and
put the entry in the matching `CHANGELOG.md`. The latest tag is `v0.4.0` (the service was 0.3.0 in `Cargo.toml` at
last read: check before tagging). Tag and publish only when the maintainer asks.

## Managing the work

Pick from `spec/tasks.md` (`[x]` done, `[~]` in progress, `[ ]` not started); roadmap `spec/roadmap.md`, plan
`spec/plan.md`, compliance `spec/compliance/`, regulatory `spec/regulatory.md`. Security reports: `SECURITY.md`; license
choice: `LICENSE.md`. Before saying "done", state which stages you ran, which you did not (CI, `test-db`, `e2e`, mobile),
and what the change cannot show.
