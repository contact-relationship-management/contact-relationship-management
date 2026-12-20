---
name: contact-relationship-management-maintainer-skill
description: Use when changing, reviewing, testing, releasing or managing the Contact Relationship Management repository: spec-first workflow, the ci-check.sh gates, dependency updates, the shared-checkout rules, versioning, crates.io, tags, GHCR and the documentation site.
---

# Contact Relationship Management: maintainer guide

Read `AGENTS.md` at the root first; each project has its own `AGENTS.md`. This skill is the working order, not a replacement.

## Rules that are easy to break

1. **Spec first.** `spec/` is the source of truth; `spec/tasks.md` is the live queue (`CRM-T*`, traced to `CRM-D*`/`CRM-R*`).
   A behavioural change is one commit with a spec edit, a code edit and a test edit.
2. **Stage named files**, never `git add -A`. Look at CI after a push.
3. **Say plainly what is not built or not tested**, in the task's "Not done / not verified" note. Do not weaken a guard or
   a census test to get green; fix the cause or record why.
4. **Security gates are part of the change.** Actions pinned to a commit SHA, images to a digest
   (`python3 scripts/check-actions-pinned.py`); secrets scan; `zizmor`. Never add to `.gitleaksignore` without reading the
   finding. An advisory ignore needs a reason and a drop condition in both `.cargo/audit.toml` and `deny.toml`.
5. **Works on its own.** Nothing may require the portfolio or workforce repositories.
6. Translations are machine-written; never claim review. Use Podman in instructions and scripts.
7. No fixed pauses in tests: use `tests/support/wait.rs` (`wait::until`) or `#[tokio::test(start_paused = true)]`
   (`tests/no_fixed_pause.rs` enforces it). Checked arithmetic: an invalid input is an error, never clamped.
8. Commits end with the attribution line the session gives. Keep the user's email and project details out of external requests.

## Shared checkout

Other sessions leave unpushed commits and uncommitted edits in the main checkout. Do not push, merge or reset them.

```bash
git worktree add --detach .git/wt-<name> origin/main      # work and commit here
RUSTC_WRAPPER= git push origin HEAD:main                   # your own commits only; rebase if refused
```

The kache wrapper can fail clippy under load, so push with `RUSTC_WRAPPER` unset. Remove the worktree when clean.

## Gates

`scripts/ci-check.sh <stage>` is the single entry point (GitHub Actions and Woodpecker run the same commands).
Stages: `fmt clippy test test-db front-end e2e site scripts lint pins secrets mutants mutants-diff bench supply-chain
semver api-types coverage mobile-swift mobile-kotlin smoke changed`. `all` skips `mutants`, `mutants-diff`, `bench`,
`smoke`, `changed` and the mobile stages; `pre-push` defaults to `smoke` (set
`CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE=smoke|full` and deduplicates verified slices per commit in
`<git common dir>/ci-gate.stamp`). A CI step that checks anything outside the script fails `pins`.

```bash
scripts/ci-check.sh fmt && scripts/ci-check.sh clippy && scripts/ci-check.sh test
scripts/ci-services.sh run test-db      # PostgreSQL 19 + Redis 8 on free ports, stopped afterwards
scripts/ci-services.sh run coverage     # needs the same services
```

- Tests are one integration binary (`tests/main.rs`); DB tests are `#[ignore]` and run under `test-db`. Run `--lib` after
  any new SQL (census tests). Coverage floors: matcher 95%, service lines 97.2%.
- Gradle needs `JAVA_HOME=$HOME/.sdkman/candidates/java/current` and `ANDROID_HOME=$HOME/Library/Android/sdk`.
- Podman VM clock can drift; check before blaming time-of-day test failures.
- Run `node scripts/sync-content.mjs` in the site folder and lint (`scripts/ci-check.sh lint`, rumdl) before committing spec
  changes, or the `site` stage fails.

## Dependencies

Update, then run the gates. The cargo cooldown (publish age) blocks very new crates: override per upgrade with
`CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow`, and never for the whole tree. MSRV-aware resolution can downgrade
packages; `CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=allow` avoids it. sqlx 0.9 needs `sqlx::AssertSqlSafe` for dynamic SQL.
Triage `cargo audit` and `cargo deny` findings; update first, ignore only with a reviewed reason.

## Release

Versions: the service and domain crates share one version; the UI `package.json` follows; the matcher is versioned and
published on its own. Update `CHANGELOG.md` at the root, in the service and in the UI.

1. Bump versions and changelogs; commit; hosted CI green on that commit.
2. `cargo publish --workspace --dry-run`, then publish (domain crate first, then the service).
3. Annotated tag `v<version>`; it triggers `release.yml` (images for service and ui, amd64 and arm64, manifests, SBOM).
4. Both GHCR packages must be public. Check anonymously with an empty auth file:
   `REGISTRY_AUTH_FILE=<file containing {}> podman manifest inspect ghcr.io/<repo>/service:v<version>`.
5. Publish the site with `bin/publish-github-pages`; check the live site, not only the preview. If the export's history is
   not linear the push is rejected: make a merge commit and push it as a fast-forward, never force.
6. If a login is missing or a step fails, stop and report. Ask which steps ("crates", "tag", "site") when told only "publish".
7. Run `semver` for the matcher before publishing it.

## Slow checks

`mutants` (about 35 minutes for the matcher and domain), `bench` (a reading, not a gate), `e2e` (Playwright), `coverage`,
`semver`, and the two mobile stages are not in `pre-push`. `scripts/nightly.sh` runs the slow jobs on `origin/main`.
Free build space with `cargo sweep --installed` and `cargo sweep --time <days>` (dry run with `-d` first).

## Reporting

End each change by stating what was verified, what was not (for example, mobile apps built but not run on a device) and
what remains open. Record it in `spec/tasks.md`.
