# Test and Local CI Optimization Specification (TO)

**Status:** active specification covering `CRM-D22`, `CRM-T184` through `CRM-T191`, `CRM-T259`, `CRM-T260`, `CRM-T306`, and `CRM-T418` (2026-12-18). This document specifies the normative rules, non-weakening safety invariants, path-classification contracts, execution tiers, build/test profiles, pre-push deduplication, and verification harnesses that keep local verification fast and CPU-frugal without weakening quality, security, or release guarantees.

The key words `MUST`, `MUST NOT`, `REQUIRED`, `SHALL`, `SHALL NOT`, `SHOULD`, `SHOULD NOT`, `RECOMMENDED`, `MAY`, and `OPTIONAL` in this document are to be interpreted as described in RFC 2119 and RFC 8174.

Related specifications: [Specification index](../../index.md), [Testing](../../testing.md), [Local-first CI/CD](../../local-ci-cd.md), [Architecture](../../architecture.md), [Arithmetic](../../arithmetic/index.md), [Design decisions](../../design.md), and [Tasks](../../tasks.md).

---

## 1. Problem & Non-Weakening Safety Invariants

Interactive local loops, pre-push hooks, and mutation runs previously wasted CPU and wall-clock time because: (1) mutation testing rebuilt the entire service crate (`axum`, `axa`, `sqlx`) with debug symbols per mutant (`~140 s` on hosted runners; `CRM-T259`, `CRM-T260`); (2) pure TypeScript UI unit suites booted 39 separate `jsdom` browser environments unnecessarily; (3) the matcher's dependency and test builds ran unoptimized (`opt-level = 0`); (4) every local push or `ci-check` invocation re-ran heavyweight multi-feature Clippy, integration binaries, Playwright, or database stages; (5) compiler cache wrappers (`kache` shims for `RUSTC_WRAPPER`/`CC`) could break builds or force native dependency rebuilds; and (6) pushing across four mirrored remotes repeated identical pre-push checks four times.

Optimizations in this repository are governed by four strict non-weakening invariants:

- **TO-SAFE-1 (No assertion or threshold weakening).** An optimization MUST NOT delete tests, relax assertions, skip failing tests to obtain green runs, lower line-coverage floors (`99%` executable lines in [UI `vite.config.ts`](../../../contact-relationship-management-ui-with-svelte/vite.config.ts) and matcher `coverage`, `97.2%` in service `coverage`), weaken Clippy rules, or silence external-read censuses.
- **TO-SAFE-2 (Arithmetic overflow checking stays enabled).** Every `[profile.test]` and `[profile.release]` configuration in both [matcher `Cargo.toml`](../../../contact-relationship-management-matcher-with-rust/Cargo.toml) and [service `Cargo.toml`](../../../contact-relationship-management-service-with-rust/Cargo.toml) MUST keep `overflow-checks = true` ([spec/arithmetic/index.md](../../arithmetic/index.md)). Raising optimization levels (`opt-level = 1` or `2`) MUST NOT disable runtime overflow or debug assertions in tests.
- **TO-SAFE-3 (No silent skips).** Missing required tooling MUST fail loudly (`exit 2`): `need_nextest` MUST fail when `cargo-nextest` is absent rather than falling back silently to `cargo test`, and missing mobile prerequisites (`swift`/`xcodebuild` or JDK/`ANDROID_HOME`) or a missing `gitleaks` in `smoke` MUST exit `2` unless `CRM_CI_ALLOW_SKIP=1` is explicitly set.
- **TO-SAFE-4 (Deferred checks run upstream before merge/release).** Every check omitted from `smoke` and `changed` (multi-feature `clippy`, `cargo tree` `aws-lc-rs` enforcement, folded integration binaries `tests/main.rs`, doctests, patched local-matcher test, `test-db`, `api-types`, `coverage`, `front-end` coverage/build, `e2e`, `site` Playwright build, `semver`, `supply-chain`, and `mutants`/`mutants-diff`) MUST remain enforced by `pre-push` (`full`), `all`, [`.github/workflows/ci.yml`](../../../.github/workflows/ci.yml), [`.github/workflows/mutants.yml`](../../../.github/workflows/mutants.yml), and [`.woodpecker.yml`](../../../.woodpecker.yml).

---

## 2. Execution Tiers & Gate Ordering

All checks pass through a single entry point, [`scripts/ci-check.sh`](../../../scripts/ci-check.sh), across five execution tiers:

| Tier | Entry point | Scope | Default stop behaviour | When run |
|---|---|---|---|---|
| 0 (`pre-push`, default `smoke`) | [`scripts/pre-push-gate.sh`](../../../scripts/pre-push-gate.sh) | `smoke` (or `full` via `CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE`) for `remote_sha..local_sha` changed slices + `docs`, deduplicated across 4 mirrors | Fail-fast in `smoke` | Every `git push` |
| 1a (`changed`) | `scripts/ci-check.sh changed [base] [--include-untracked]` | Working tree (ignoring untracked `docs/audits/` unless `--include-untracked`), else `HEAD~1..HEAD`, else `<base>..HEAD` + working tree; classifies via [`scripts/ci-changes.sh`](../../../scripts/ci-changes.sh) | Fail-fast | After focused edits |
| 1b (`smoke`) | `scripts/ci-check.sh smoke` | `secrets`, then cheap-first checks across `CRM_CI_ONLY` (default `docs scripts site matcher ui service`; optional `swift kotlin`) | Fail-fast | Fast local verification |
| 1c (`pre-push` `full`) | `CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE=full scripts/ci-check.sh pre-push` | `fmt`, `lint`, `scripts`, `pins`, `secrets`, `clippy`, workspace `--lib` nextest (service + matcher), UI `pnpm run lint`, and `site` `sync-content.mjs --check` | Fail-fast | Thorough pre-push check |
| 1d (`all` & nightly) | `scripts/ci-check.sh all` / [`scripts/nightly.sh`](../../../scripts/nightly.sh) | All 15 non-mutants/non-mobile/non-smoke stages (`ALL_STAGES`), recorded by [`scripts/attest.sh`](../../../scripts/attest.sh); nightly runs `secrets`, `supply-chain`, and 1/7 `mutants` shard | Continue across all 15 stages | Clean-room local attestation & launchd schedule |
| 2 (Hosted CI) | [`.github/workflows/ci.yml`](../../../.github/workflows/ci.yml), [`.github/workflows/mutants.yml`](../../../.github/workflows/mutants.yml), [`.woodpecker.yml`](../../../.woodpecker.yml) | Full hosted matrix stages plus weekly 7-shard mutation run | Independent per job | Every push, PR, and weekly schedule |

- **TO-TIER-1 (Cheap-first ordering in `smoke`).** `scripts/ci-check.sh smoke` MUST first run `secrets` (gitleaks over the whole history, about a second), whichever slices are selected, so that a secret is found before it reaches a public host (CRM-T423), and MUST then execute selected slices in fixed cheap-first order: `docs` (`lint`: `typos`, `zizmor --offline .github`, `rumdl check .`, `check-assurance-pack.py`) -> `scripts` (`scripts` + `pins`) -> `site` (`node scripts/sync-content.mjs --check`) -> `matcher` (`fmt`, `--lib --tests` clippy, `--lib` nextest) -> `ui` (conditional `pnpm install`, `lint`, `check`, `vitest run`) -> `service` (`fmt`, `check-checked-arithmetic.py`, single-pass `--workspace --lib --bins --features keycloak` clippy, `--workspace --features keycloak --lib` nextest) -> `swift` -> `kotlin`.
- **TO-TIER-2 (Fail-fast in `smoke`; full diagnostic sweep in `all`).** `smoke` MUST abort at the first failing slice, whereas `all` MUST execute all 15 stages in `ALL_STAGES` and report every failed stage at the end before refusing attestation.
- **TO-TIER-3 (No-op exit on empty change set).** `scripts/ci-check.sh changed` MUST exit `0` without running compilers or test runners when no files changed in scope (clean working tree with no `HEAD~1`, empty range diff, or `ci-changes.sh --local-projects` returning empty).
- **TO-TIER-4 (`changed` diff scope & `docs/audits/` exclusion).** Without `[base]`, `changed` MUST inspect uncommitted tracked/staged/untracked changes (excluding untracked `docs/audits/` unless `--include-untracked` is passed) and fall back to `HEAD~1..HEAD` when the working tree is clean. With `[base]`, it MUST inspect `<base>..HEAD` plus working-tree changes, rejecting unknown revisions with `exit 2`.
- **TO-TIER-5 (Single-entry-point parity).** [`scripts/check-ci-entry-point.py`](../../../scripts/check-ci-entry-point.py) (`pins` stage) MUST verify that every check command in `.github/workflows/ci.yml`, `.github/workflows/mutants.yml`, and `.woodpecker.yml` calls `scripts/ci-check.sh <stage>` (or a listed tool-install exception), that every non-`LOCAL_ONLY` stage is invoked by a hosted workflow, and that `ALL_STAGES` matches all stages excluding `NOT_IN_ALL` (`all`, `mutants`, `mutants-diff`, `pre-push`, `bench`, `mobile-swift`, `mobile-kotlin`, `smoke`, `changed`).

---

## 3. Path Classification & Cross-Project Census Integrity

All local slice selection (`service`, `matcher`, `ui`, `site`, `swift`, `kotlin`, `docs`, `scripts`) and script-test need (`--needs-script-tests`) MUST have a single source of truth in [`scripts/ci-changes.sh`](../../../scripts/ci-changes.sh).

- **TO-CHG-1 (Conservative catch-all).** Any changed path not matched by an explicit rule in `scripts/ci-changes.sh` MUST enable all eight slices (`service matcher ui site swift kotlin docs scripts`) and set `--needs-script-tests` to `true`, so new root manifests or workflows cannot silently skip verification.
- **TO-CHG-2 (Documentation precedence).** Subproject `*.md` files (other than `contact-relationship-management-matcher-with-rust/README.md`, which `tests/tuning.rs` reads) and repository-root Markdown/config files (`spec/*`, `docs/*`, `CHANGELOG.md`, `AGENTS.md`, `llms.txt`, `llms.json`, `_typos.toml`, `.rumdl.toml`) MUST appear ahead of catch-all rules so documentation edits trigger only `docs` (plus `site` when displayed by the documentation site).
- **TO-CHG-3 (Cross-project read routing).** `scripts/ci-changes.sh` MUST route every cross-project input to all consuming slices:
  - `contact-relationship-management-domain/src/rules/currency.rs` -> `service ui kotlin` (UI `money.test.ts` and the Android app's `MoneyTest` parse `MINOR_UNITS`);
  - `docs/privacy-notice.md` and `locales/*/privacy/*` -> `ui site docs`;
  - `contact-relationship-management.github.io/src/*` -> `ui site` (`privacy-notice.test.ts` scans site source);
  - `spec/compliance/personal-data-inventory.md` -> `service docs`;
  - `contact-relationship-management-matcher-with-rust/README.md` -> `matcher docs`;
  - `contact-relationship-management-ui-with-svelte/spec/*` -> `ui docs` (read by translation-register tests);
  - `Cargo.toml` manifests, `package.json`, and `spec/post-quantum-cryptography/inventory.md` -> their project slice plus `scripts` (`pins` runs `check-crypto-inventory.py`);
  - `sync-content.mjs` sources (`README.md`, `COMPARISONS.md`, `INSTALL.md`, `docs/tutorial-*.md`, `docs/compare/*`, `spec/index.md`, `spec/locale/index.md`, `locales/*`) -> `site docs`.
- **TO-CHG-5 (Every tracked path is mapped; renames count twice).** No tracked path may reach the catch-all of TO-CHG-1, so that a change to `compose.yaml`, `ci/`, `tests/` or `tools/` does not ask for Xcode and the Android SDK. Callers MUST list changes with `--no-renames`, so a moved file selects the slice it left as well as the one it joined, and with `core.quotePath=false`, so a name that is not ASCII is matched as it is (CRM-T423).
- **TO-CHG-4 (Automated external-file-read census).** [`scripts/test-ci-changes.sh`](../../../scripts/test-ci-changes.sh) (`scripts` stage) MUST statically scan Rust `src/`/`tests/` (`include_str!`, `read_to_string`, `File::open`), UI `tests/`, [`sync-content.mjs`](../../../contact-relationship-management.github.io/scripts/sync-content.mjs) `DOCS`, and Python governance scripts, and MUST fail if any discovered external read is not routed to its consuming slice.

---

## 4. Rust, Cargo, Clippy, Nextest & Mutation Testing Rules

- **TO-RUST-1 (`kache` sanitization without invalidating `cc-rs`).** Inside `smoke` and `changed`, `sanitize_kache()` MUST strip `kache/shims` from `PATH` and unset `RUSTC_WRAPPER`, `CARGO_BUILD_RUSTC_WRAPPER`, and `CC_KNOWN_WRAPPER_CUSTOM` by default (unless `CONTACT_RELATIONSHIP_MANAGEMENT_KEEP_CACHE=1`). It MUST unset `CC`, `CXX`, `HOST_CC`, `HOST_CXX`, and `CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER` **only** when their existing values contain `kache`, avoiding `cc-rs` environment invalidation when plain compiler variables are unset.
- **TO-RUST-2 (Single-pass service Clippy and `--lib` nextest in `smoke`).** The `service` slice in `smoke` MUST run `cargo fmt --all --check`, `python3 scripts/check-checked-arithmetic.py`, a single `cargo clippy --workspace --lib --bins --features keycloak -- -D warnings`, and `cargo nextest run --workspace --features keycloak --lib`. The remaining checks (Keycloak-only `--no-default-features --features keycloak` Clippy, standalone domain Clippy without `postgres`, `cargo tree` `aws-lc-rs` check, `tests/main.rs` integration binaries, doctests, and the patched local-matcher library test) stay in `clippy`, `test`, `pre-push` (`full`), and CI.
- **TO-RUST-3 (`need_nextest` & `cargo test` boundary; `CRM-T306`).** `test`, `smoke`, and `pre-push` (`full`) MUST execute unit suites through `cargo-nextest` (enforced by `need_nextest()`). `need_nextest()` clears any `CARGO_TARGET_*_RUNNER` variable naming `kache` before `cargo-nextest` runs so `kache test-runner`'s daemon spawn cannot trigger false `LEAK` reports. `test-db` and `coverage` MUST stay on `cargo test -- --ignored --test-threads=1` so `#[serial]` PostgreSQL tests and multi-step `cargo llvm-cov` merges keep deterministic ordering.
- **TO-RUST-4 (Domain crate boundary; `CRM-T260`).** Pure business rules (`rules/`) and time types (`time.rs`) live in `contact-relationship-management-domain` ([`Cargo.toml`](../../../contact-relationship-management-service-with-rust/contact-relationship-management-domain/Cargo.toml)) with no Axum or `axa` dependencies and with `sqlx` optional behind `postgres`, letting rule unit tests and mutation runs build without linking the HTTP service.
- **TO-RUST-5 (Folded integration test binary; `CRM-T263`).** Both service and matcher workspaces MUST set `autotests = false` and declare one `[[test]] name = "main"` target so integration suites link once per workspace rather than once per test file.
- **TO-RUST-6 (Selective test profiles & mutation testing; `CRM-T259`, `CRM-T418`).**
  - [`contact-relationship-management-matcher-with-rust/Cargo.toml`](../../../contact-relationship-management-matcher-with-rust/Cargo.toml) sets `[profile.dev.package."*"] opt-level = 2, debug = false`, `[profile.test] opt-level = 1, overflow-checks = true`, `[profile.release] overflow-checks = true`, and `[profile.mutants] inherits = "test", debug = "none", incremental = false`.
  - [`contact-relationship-management-service-with-rust/Cargo.toml`](../../../contact-relationship-management-service-with-rust/Cargo.toml) keeps `[profile.dev] debug = "line-tables-only", split-debuginfo = "unpacked"`, `[profile.release] overflow-checks = true`, and `[profile.mutants] inherits = "test", debug = "none", incremental = false`, intentionally omitting global `[profile.test] opt-level = 1` over the larger service dependency graph.
  - Both crates configure `.cargo/mutants.toml` ([service](../../../contact-relationship-management-service-with-rust/.cargo/mutants.toml), [matcher](../../../contact-relationship-management-matcher-with-rust/.cargo/mutants.toml)) with `profile = "mutants"` and documented equivalent-mutant exclusions; `mutants-diff` computes diffs relative to each crate root (`matcher` and `service`, targeting `domain/src`) so path matching never silently drops changed lines.

---

## 5. Front-End (Vitest, SvelteKit & Site) Optimization Rules

- **TO-UI-1 (`// @vitest-environment node` for non-DOM unit suites; `CRM-T418`).** Pure TypeScript unit test files under `contact-relationship-management-ui-with-svelte/tests/unit/` that do not touch browser DOM globals or Svelte mounting MUST declare `// @vitest-environment node` at line 1 (32 newly opted-in suites plus [`lint.test.ts`](../../../contact-relationship-management-ui-with-svelte/tests/unit/lint.test.ts), 33 of 40 unit test files). The 7 suites requiring `jsdom` (`components.test.ts`, `kept-choice.test.ts`, `reader-calendar.test.ts`, `resource.svelte.test.ts`, [`signin-sso.test.ts`](../../../contact-relationship-management-ui-with-svelte/tests/unit/signin-sso.test.ts), `theme.test.ts`, and [`verify.test.ts`](../../../contact-relationship-management-ui-with-svelte/tests/unit/verify.test.ts)) MUST remain on `jsdom` to preserve Svelte component mounting and SvelteKit redirect/load assertions.
- **TO-UI-2 (Conditional `pnpm install`, uninstrumented `smoke`, and deferred build/e2e).** The `ui` slice in `smoke` MUST skip `pnpm install` when `node_modules` exists and is newer than `pnpm-lock.yaml` (otherwise running `pnpm install --frozen-lockfile --offline` with online fallback) and run `pnpm run lint`, `pnpm run check`, and `pnpm exec vitest run` without `--coverage`, deferring `v8` coverage (`>= 99%` line floor), `pnpm run build`, `syncpack lint`, `api-types`, and Playwright `e2e` to `front-end`, `api-types`, `e2e`, and CI.
- **TO-UI-3 (Site prebuilt Playwright & load waits; `CRM-T306`, `CRM-T418`).** `smoke` checks site freshness via `node scripts/sync-content.mjs --check` in `~0.26 s`; the full `site` stage passes `PW_PREBUILT=1` so Playwright serves the single freshly built static output without rebuilding twice, while `site.spec.ts` waits for `load`.

---

## 6. Mobile & Container Rules

- **TO-MOB-1 (Mobile unit-test smoke & strict prerequisite checks).** `smoke` supports `swift` (`swift test`) and `kotlin` (`./gradlew --no-daemon :core:test :app:testDebugUnitTest`) slices. Each fetches Lily first with [`scripts/fetch-lily.sh`](../../../scripts/fetch-lily.sh), which does nothing when `vendor/lily-design-system` holds the pinned commit, so the pre-push gate's own checkout can run them (CRM-T423). When Xcode/`swift` or JDK/`ANDROID_HOME` are missing, `smoke` MUST fail with `exit 2` unless `CRM_CI_ALLOW_SKIP=1` is set. Full `xcodebuild`, `:app:lintDebug` and `:app:assembleDebug` stay in `mobile-swift` and `mobile-kotlin`.
- **TO-CONT-1 (Local container helper).** [`scripts/ci-services.sh`](../../../scripts/ci-services.sh) starts pinned PostgreSQL 19 and Redis 8 containers (`compose.test.yaml`) on free ports for `test-db` and `coverage` and removes them on exit.

---

## 7. Pre-Push Hook & 4-Mirror Deduplication

[`scripts/pre-push-gate.sh`](../../../scripts/pre-push-gate.sh) enforces local verification against the pushed commit without blocking on uncommitted local edits:

- **TO-HOOK-1 (External worktree outside `/.git/`).** The pre-push checkout MUST live outside `.git/` at `CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_WORKTREE` (default `${XDG_CACHE_HOME:-${HOME}/.cache}/crm-ci-gate/${repo_key}`), preserving `target/` and `node_modules` across pushes while allowing Vite/Vitest to resolve Svelte component tests (which fail inside `/.git/`). `scripts/ci-check.sh all` MUST likewise refuse to run inside `/.git/`.
- **TO-HOOK-2 (Mode selection, git env isolation, and skip logging).** `pre-push-gate.sh` MUST default `CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE` to `smoke` (supporting `full`/`all` and `off`), unset `$(git rev-parse --local-env-vars)` before running inside the checkout, and log any explicit `CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH="<reason>"` override with UTC timestamp and commit SHA to `<git common dir>/ci-gate-skips.log`.
- **TO-HOOK-3 (4-mirror `ci-gate.stamp` deduplication).** `<git common dir>/ci-gate.stamp` stores `(mode, commit, verified_slices)`:
  - When pushing to multiple mirrored remotes, consecutive mirrors whose required slices (`ci-changes.sh --local-projects` over `remote_sha..local_sha`, or `merge-base <commit> origin/main` on a new branch, plus `docs`) are already stamped MUST skip immediately;
  - If a lagging mirror has an older `remote_sha` requiring extra slices under the same `(mode, commit)`, `pre-push-gate.sh` MUST execute **only** the missing delta slices and write the union back to `ci-gate.stamp`;
  - Failing runs MUST never stamp, mode changes (`smoke` <-> `full`) MUST invalidate the cache, and `CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_NO_CACHE=1` MUST bypass the stamp.

---

## 8. Measured Evidence

All timings below were measured on macOS (`arm64`, 16 CPUs) under `CRM-T259`, `CRM-T260`, `CRM-T306`, and `CRM-T418` (warm caches unless noted):

### 8.1 Component CPU & Wall-Time Reductions

| Target / Gate | Before | After | Reduction |
|---|---|---|---|
| Domain crate mutation build (`CRM-T260`, `CRM-T259`) | `~140 s`/mutant hosted (`30–57 s` in service crate) | `~5 s`/mutant (`1,609` mutants in `47 min` at `-j 4`) | ~10x faster local mutant builds |
| Matcher `cargo test --locked` (warm, `CRM-T418`) | `0.70 s` real / `0.43 s` user | `0.59 s` real / `0.25 s` user | ~42% user CPU (~16% wall) |
| Matcher `cargo nextest run --lib` (warm, `CRM-T418`) | `0.75 s` real | `0.52 s` real | ~31% wall time |
| UI `vitest run --coverage` (40 files, 419 tests, 99.8% lines) | `9.54 s` real / `31.62 s` user / `4.83 s` sys (`jsdom` `33%`) | `9.80 s` real / `20.66 s` user / `2.01 s` sys (`jsdom` `14%`) | ~35% user CPU (~38% total CPU; `jsdom` `33% -> 14%`) |
| `site.spec.ts` 12-case local sample (`CRM-T306`) | `7.98 s` real | `4.71 s` real | ~41% wall time |

### 8.2 `smoke` and `changed` Slice Timings (`CRM-T418`)

| Invocation | Scope | Wall time |
|---|---|---|
| `CRM_CI_ONLY=site scripts/ci-check.sh smoke` | `site` (`sync-content.mjs --check`) | `0.26 s` |
| `CRM_CI_ONLY=docs scripts/ci-check.sh smoke` | `docs` (`typos`, `zizmor`, `rumdl`, `check-assurance-pack.py`) | `0.43 s` |
| `CRM_CI_ONLY=matcher scripts/ci-check.sh smoke` | `matcher` (`fmt`, `clippy --lib --tests`, `nextest --lib`) | `3.82 s` |
| `CRM_CI_ONLY=service scripts/ci-check.sh smoke` | `service` (`fmt`, arithmetic check, single-pass `clippy --lib --bins`, `nextest --lib`) | `11.00 s` |
| `CRM_CI_ONLY=ui scripts/ci-check.sh smoke` | `ui` (`lint`, `check`, `vitest run`) | `12.91 s` |
| `CRM_CI_ONLY=scripts scripts/ci-check.sh smoke` | `scripts` (`shellcheck`, script harnesses, `pins`) | `13.32 s` |
| `scripts/ci-check.sh changed` | Classified diff -> `smoke` | `12.17 s` (`11.14 s` recorded in `CRM-T418`) |
| `scripts/ci-check.sh smoke` | All 6 default slices (`docs scripts site matcher ui service`) | `35.21 s` (`32.49 s` recorded in `CRM-T418`) |

---

## 9. Verification Harness & Regression Censuses

- **TO-VER-1 (Classifier & external-read census).** [`scripts/test-ci-changes.sh`](../../../scripts/test-ci-changes.sh) verifies path classifications, `--local-projects`, `--needs-script-tests`, and the automated 15-path external-file-read census across Rust crates, UI tests, `sync-content.mjs`, and Python checks.
- **TO-VER-2 (`smoke` and `changed` harness).** [`scripts/test-ci-check-smoke.sh`](../../../scripts/test-ci-check-smoke.sh) tests `HEAD~1..HEAD` fallback, default exclusion of untracked `docs/audits/` vs `--include-untracked`, `kache` shim/variable sanitization vs `CONTACT_RELATIONSHIP_MANAGEMENT_KEEP_CACHE=1`, missing mobile prerequisite `exit 2` vs `CRM_CI_ALLOW_SKIP=1`, and unknown base revision errors.
- **TO-VER-3 (4-mirror deduplication harness).** [`scripts/test-pre-push.sh`](../../../scripts/test-pre-push.sh) verifies real pushes to throwaway bare repositories, including 4-mirror single execution, lagging-mirror delta execution, union stamp skips, mode invalidation (`smoke` -> `full`), `CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_NO_CACHE=1`, failure non-stamping, and `ci-gate-skips.log` auditing.
- **TO-VER-5 (Scheduled jobs, release and demo harnesses).** [`scripts/test-nightly.sh`](../../../scripts/test-nightly.sh), [`scripts/test-require-ci-success.sh`](../../../scripts/test-require-ci-success.sh), [`scripts/test-demo-test.sh`](../../../scripts/test-demo-test.sh) and [`scripts/test_check_actions_pinned.py`](../../../scripts/test_check_actions_pinned.py) test those scripts with stand-ins for the programs they start (CRM-T423).
- **TO-VER-4 (Entry-point parity).** [`scripts/test_check_ci_entry_point.py`](../../../scripts/test_check_ci_entry_point.py) tests [`scripts/check-ci-entry-point.py`](../../../scripts/check-ci-entry-point.py) against `.github/workflows/ci.yml`, `.github/workflows/mutants.yml`, `.woodpecker.yml`, `NOT_IN_ALL`, and `LOCAL_ONLY`.

---

## 10. Deferred Work & Open Limits

- **TO-OPEN-1 (`CRM-T188` / `CRM-T306`): Parallel / template-database `test-db` suites.** Over 220 database request tests share one binary and mutate process-wide settings under `#[serial]` (`scoped_auth`), so `test-db` and `coverage` remain serial under `cargo test`.
- **TO-OPEN-2 (`CRM-T189` / `CRM-T190`): Signed local attestation & narrowed hosted CI.** `scripts/attest.sh` writes local `refs/notes/ci`, while posting `local-ci` commit statuses and narrowing `.github/workflows/ci.yml` await a dedicated status-only token.
- **TO-OPEN-3 (`CRM-T418`, `CRM-T423`): Mobile smoke in a real push.** On 2026-12-22 the `swift` and `kotlin` smoke slices fetched Lily into a checkout without it and passed with Xcode and the Android SDK. They have not run from the pre-push hook in a real push; the hook needs `ANDROID_HOME` in the environment of `git push`.
- **TO-OPEN-4: Live 4-mirror push & remaining `jsdom` suites.** Multi-mirror stamp deduplication is verified in local bare repositories (`test-pre-push.sh`) rather than live remote mirrors; the 7 browser/DOM/SvelteKit-redirect UI suites (`signin-sso.test.ts`, `verify.test.ts`, etc.) stay on `jsdom` intentionally.
