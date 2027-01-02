#!/usr/bin/env bash
# One entry point for every CI check, so GitHub Actions and Woodpecker run
# byte-identical commands.   Usage: scripts/ci-check.sh <stage>
#   fmt | clippy | test | test-db | front-end | e2e | site | scripts | lint | pins | secrets | mutants | mutants-diff | bench | supply-chain | semver | api-types | coverage | mobile-swift | mobile-kotlin | smoke | changed | all | pre-push
# scripts/check-ci-entry-point.py fails the build if a CI step checks anything outside this file.
set -euo pipefail
cd "$(dirname "$0")/.."

SVC=contact-relationship-management-service-with-rust
FE=contact-relationship-management-ui-with-svelte
MATCHER=contact-relationship-management-matcher-with-rust
# The domain rules (CRM-T260), a crate in the service's workspace.
DOMAIN="${SVC}/contact-relationship-management-domain"
SITE=contact-relationship-management.github.io
# The mobile apps (CRM-R111, spec/mobile-apps). Not in `all`: one needs macOS with Xcode, the other the Android SDK.
IOS=contact-relationship-management-mobile-app-with-swift
ANDROID=contact-relationship-management-mobile-app-with-kotlin
# `keycloak` gates the optional Keycloak bearer path and the `test-idp`
# dev-dependency feature; without it CI never compiles that code.
FEATURES=(--features keycloak)

# What `all` runs, cheapest first. `mutants` is left out: it takes hours (spec/local-ci-cd.md);
# `bench` too, as a reading of the machine rather than a check.
ALL_STAGES=(fmt lint scripts pins secrets semver clippy test api-types coverage front-end e2e site supply-chain test-db)

# The `test`, `pre-push` and mutation stages run their tests under cargo-nextest (CRM-T306). A missing tool is a
# failure, never a quiet fall-back to `cargo test`: the two do not run the same way.
need_nextest() {
  command -v cargo-nextest >/dev/null 2>&1 || {
    echo "ci-check: cargo-nextest is not installed: cargo install --locked cargo-nextest" >&2
    exit 2
  }
  # kache's target runner spawns its daemon inside the first test's process group, which
  # cargo-nextest flags as a leaky test; clear it while leaving compiler wrappers alone.
  local var
  while IFS='=' read -r var _; do
    if [[ "${var}" == CARGO_TARGET_*_RUNNER && "${!var:-}" == *kache* ]]; then
      unset "${var}"
    fi
  done < <(env)
}

# Strip kache shims and wrapper variables unless CONTACT_RELATIONSHIP_MANAGEMENT_KEEP_CACHE=1 (CRM-T418).
sanitize_kache() {
  if [[ "${CONTACT_RELATIONSHIP_MANAGEMENT_KEEP_CACHE:-}" == "1" ]]; then
    return 0
  fi
  local -a entries=() kept=()
  local entry joined var
  IFS=: read -ra entries <<<"${PATH}"
  for entry in "${entries[@]}"; do
    [[ "${entry}" == *kache/shims* ]] || kept+=("${entry}")
  done
  joined="$(IFS=:; echo "${kept[*]}")"
  export PATH="${joined}"
  unset RUSTC_WRAPPER CARGO_BUILD_RUSTC_WRAPPER CC_KNOWN_WRAPPER_CUSTOM
  for var in CC CXX HOST_CC HOST_CXX CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER; do
    case "${!var:-}" in
      *kache*) unset "${var}" ;;
    esac
  done
}

stage="${1:?usage: $0 <fmt|clippy|test|test-db|front-end|e2e|site|scripts|lint|pins|secrets|mutants|mutants-diff|bench|supply-chain|semver|api-types|coverage|mobile-swift|mobile-kotlin|smoke|changed|all|pre-push>}"

case "${stage}" in
  fmt)
    (cd "${SVC}" && cargo fmt --all --check)
    (cd "${MATCHER}" && cargo fmt --check)
    ;;
  clippy)
    # `smtp-live` too, so the live mail test is linted though no gate runs it (CRM-T577).
    (cd "${SVC}" && cargo clippy --workspace --all-targets "${FEATURES[@]}" --features smtp-live -- -D warnings)
    # The Keycloak-only build (no PASETO) the manifest documents.
    (cd "${SVC}" && cargo clippy --all-targets --no-default-features --features keycloak -- -D warnings)
    # The domain crate without its `postgres` feature, as its own tests and benchmarks build it.
    (cd "${DOMAIN}" && cargo clippy --all-targets -- -D warnings)
    (cd "${MATCHER}" && cargo clippy --all-targets -- -D warnings)
    # RCA-ENF-5: no saturating, wrapping or clamp, and no unwrapped checked_* result, in production code.
    python3 scripts/check-checked-arithmetic.py
    # CRM-R112: sqlx uses ring while any crate asks it to, and the database then loses the hybrid.
    features="$(cd "${SVC}" && cargo tree --target all --all-features -e features -i sqlx-core)"
    if ! grep -q '_tls-rustls-aws-lc-rs' <<<"${features}" || grep -q '_tls-rustls-ring' <<<"${features}"; then
      echo "sqlx is not on aws-lc-rs: see cargo tree -e features -i sqlx-core" >&2
      exit 1
    fi
    ;;
  test)
    # CRM-T306: cargo-nextest runs the tests (each in its own process); it does not run doctests, so
    # `cargo test --doc` does. Together they are the tests `cargo test --workspace` ran.
    need_nextest
    (cd "${SVC}" && cargo nextest run --workspace "${FEATURES[@]}" \
      && cargo test --workspace --doc "${FEATURES[@]}")
    # The service depends on the published matcher (the image builds from the
    # service directory alone), so also test it against the matcher in this
    # repository: a matcher change that breaks the service fails here, before
    # the matcher is published. The patch rewrites Cargo.lock, so it is put
    # back afterwards.
    # CRM-T344: cargo only warns when the patch is not used (the local version
    # no longer satisfies the requirement), so fail on that warning instead of
    # silently testing the published crate.
    (cd "${SVC}" && cp Cargo.lock Cargo.lock.ci-keep \
      && trap 'mv Cargo.lock.ci-keep Cargo.lock' EXIT \
      && cargo update --offline -p contact-relationship-management-matcher \
        --config "patch.crates-io.contact-relationship-management-matcher.path=\"../${MATCHER}\"" \
      && if grep -q "was not used in the crate graph" <<<"$(cargo metadata --format-version 1 \
        --config "patch.crates-io.contact-relationship-management-matcher.path=\"../${MATCHER}\"" \
        2>&1 >/dev/null)"; then
        echo "local matcher patch was not used: bump the service requirement or the matcher version" >&2; exit 1
      fi \
      && cargo test "${FEATURES[@]}" --lib \
        --config "patch.crates-io.contact-relationship-management-matcher.path=\"../${MATCHER}\"")
    (cd "${MATCHER}" && cargo nextest run && cargo test --doc)
    ;;
  test-db)
    # Needs a Postgres reachable with the PG_* settings (defaults match
    # the service's compose.test.yaml: podman compose -f compose.test.yaml
    # up -d --wait), and a Redis at REDIS_HOST:REDIS_PORT.
    : "${PG_HOST:=localhost}" "${PG_PORT:=5432}" "${PG_USER:=postgres}" "${PG_PASSWORD:=postgres}"
    db=ci_contact_relationship_management
    export PGPASSWORD="${PG_PASSWORD}"
    dropdb --if-exists -h "${PG_HOST}" -p "${PG_PORT}" -U "${PG_USER}" "${db}"
    createdb -h "${PG_HOST}" -p "${PG_PORT}" -U "${PG_USER}" "${db}"
    psql -h "${PG_HOST}" -p "${PG_PORT}" -U "${PG_USER}" -d "${db}" -q -c \
      'CREATE EXTENSION IF NOT EXISTS "uuid-ossp";
       CREATE EXTENSION IF NOT EXISTS citext;
       CREATE EXTENSION IF NOT EXISTS unaccent;' || true
    # axa (0.11) reads the database from `DB_URL`; sqlx's query macros and `cargo sqlx` read
    # `DATABASE_URL`. Both name the one database this stage created.
    url="postgres://${PG_USER}:${PG_PASSWORD}@${PG_HOST}:${PG_PORT}/${db}"
    # The query cache a build reads must match the migrated schema and the queries (CRM-D24). A
    # compiler cache such as kache answers without running the macros, so nothing is compared and
    # the check passes: clear it, and treat sqlx's warning about unseen queries as that failure.
    (cd "${SVC}" \
      && DB_URL="${url}" DATABASE_URL="${url}" \
         cargo run "${FEATURES[@]}" -- db migrate)
    prepared="$(cd "${SVC}" \
      && DB_URL="${url}" DATABASE_URL="${url}" \
         RUSTC_WRAPPER='' CARGO_BUILD_RUSTC_WRAPPER='' \
         cargo sqlx prepare --check -- "${FEATURES[@]}" 2>&1)" || { echo "${prepared}"; exit 1; }
    if grep -q 'potentially unused queries' <<<"${prepared}"; then
      echo "${prepared}"
      echo "test-db: the query macros did not run, so the cache was not compared" >&2
      exit 1
    fi
    # CRM-T343: with `strict`, a change under /api that succeeds without an audit row, on a route
    # not listed as making none, is answered 500, so the request that made it fails its test.
    (cd "${SVC}" \
      && DB_URL="${url}" DATABASE_URL="${url}" \
         CONTACT_RELATIONSHIP_MANAGEMENT_WRITE_AUDIT=strict \
         cargo test "${FEATURES[@]}" -- --ignored --test-threads=1)
    # The Redis tests skip silently when CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL is unset, so run them
    # on their own, against a real Redis. Not set for the run above: the rate
    # limiter would then share counters across the whole suite.
    : "${REDIS_HOST:=localhost}" "${REDIS_PORT:=6379}"
    (cd "${SVC}" \
      && CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL="redis://${REDIS_HOST}:${REDIS_PORT}" \
         cargo test "${FEATURES[@]}" redis_store -- --ignored --test-threads=1)
    ;;
  front-end)
    # CRM-T234: a dependency both front-end projects use is on one range in both
    # (`.syncpackrc.json`; the root package.json holds only syncpack).
    pnpm install --frozen-lockfile
    pnpm exec syncpack lint
    cd "${FE}"
    pnpm install --frozen-lockfile
    pnpm run check
    # CRM-T274, CRM-T424: Vitest enforces the line floors in coverage-floor.ts.
    pnpm exec vitest run --coverage --coverage.reporter=text-summary
    pnpm run build
    pnpm run lint
    ;;
  api-types)
    # The UI's generated API types (src/lib/api/schema.d.ts) must be what the service's
    # OpenAPI document says today; regenerate with `OPENAPI=... pnpm api:types`.
    doc="$(mktemp)"
    trap 'rm -f "${doc}"' EXIT
    (cd "${SVC}" && cargo run -q --example openapi) > "${doc}"
    cd "${FE}"
    pnpm install --frozen-lockfile
    pnpm exec openapi-typescript "${doc}" -o src/lib/api/schema.d.ts
    git diff --exit-code -- src/lib/api/schema.d.ts \
      || { echo "schema.d.ts is out of date: run pnpm api:types" >&2; exit 1; }
    pnpm run check
    ;;
  coverage)
    # CRM-T273: the independently versioned matcher has its own complete line census.
    # Its own target directory: with a shared CARGO_TARGET_DIR (this machine's ~/.cargo/config.toml) the matcher's test binary
    # `main` and the service's `main` land in one directory, and the service's report then counts the matcher's source as
    # unexecuted. Each crate's own `target/` already keeps them apart in CI.
    (cd "${MATCHER}" \
      && export RUSTC_WRAPPER='' CARGO_BUILD_RUSTC_WRAPPER='' \
      && export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-${PWD}/target}/matcher" \
      && export CARGO_LLVM_COV_TARGET_DIR="${CARGO_TARGET_DIR}" \
      && cargo fetch --locked \
      && cargo llvm-cov clean --workspace \
      && cargo llvm-cov --offline --workspace --all-targets \
        --summary-only --fail-under-lines 99)
    # CRM-T275: one clean profile merges DB-free service-workspace tests, the normal integration
    # tests, PostgreSQL request tests and the Redis adapter tests before enforcing the executable-
    # line floor. This part therefore needs the same services as test-db.
    : "${PG_HOST:=localhost}" "${PG_PORT:=5432}" "${PG_USER:=postgres}" "${PG_PASSWORD:=postgres}"
    db=ci_contact_relationship_management_coverage
    export PGPASSWORD="${PG_PASSWORD}"
    dropdb --if-exists -h "${PG_HOST}" -p "${PG_PORT}" -U "${PG_USER}" "${db}"
    createdb -h "${PG_HOST}" -p "${PG_PORT}" -U "${PG_USER}" "${db}"
    psql -h "${PG_HOST}" -p "${PG_PORT}" -U "${PG_USER}" -d "${db}" -q -c \
      'CREATE EXTENSION IF NOT EXISTS "uuid-ossp";
       CREATE EXTENSION IF NOT EXISTS citext;
       CREATE EXTENSION IF NOT EXISTS unaccent;' || true
    url="postgres://${PG_USER}:${PG_PASSWORD}@${PG_HOST}:${PG_PORT}/${db}"
    (cd "${SVC}" && DB_URL="${url}" DATABASE_URL="${url}" cargo run "${FEATURES[@]}" -- db migrate)
    : "${REDIS_HOST:=localhost}" "${REDIS_PORT:=6379}"
    if [[ -n "${REDIS_PASSWORD:-}" ]]; then
      redis_url="redis://:${REDIS_PASSWORD}@${REDIS_HOST}:${REDIS_PORT}"
    else
      redis_url="redis://${REDIS_HOST}:${REDIS_PORT}"
    fi
    (cd "${SVC}" \
      && export RUSTC_WRAPPER='' CARGO_BUILD_RUSTC_WRAPPER='' \
      && cargo fetch --locked \
      && cargo llvm-cov clean --workspace \
      && cargo llvm-cov --offline --workspace --lib "${FEATURES[@]}" --summary-only \
      && cargo llvm-cov --no-clean --offline --test main "${FEATURES[@]}" --summary-only \
      && DB_URL="${url}" DATABASE_URL="${url}" \
         cargo llvm-cov --no-clean --offline --test main "${FEATURES[@]}" --summary-only -- \
         --ignored --test-threads=1 \
      && CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL="${redis_url}" \
         cargo llvm-cov --no-clean --offline --workspace --lib "${FEATURES[@]}" \
           --summary-only --fail-under-lines 97.2 -- \
           redis_store --ignored --test-threads=1)
    ;;
  e2e)
    # The Playwright suites (demo-data tour, accessibility, smoke): they build
    # and serve the UI themselves and need no service.
    cd "${FE}"
    pnpm install --frozen-lockfile
    pnpm exec playwright install --with-deps chromium
    pnpm exec playwright test
    ;;
  site)
    # The GitHub Pages site (spec/github-pages-site.md): its copy of the documents is current, then
    # svelte-check, the static build (every page prerendered; a broken link or anchor fails it), and
    # Playwright with axe over the built pages (light and dark, right to left, the locale switch).
    cd "${SITE}"
    node scripts/sync-content.mjs --check
    pnpm install --frozen-lockfile
    pnpm run check
    pnpm run build
    pnpm exec playwright install --with-deps chromium
    CI=true PW_PREBUILT=1 pnpm exec playwright test
    ;;
  scripts)
    # Warnings and errors only; the style and info notes are not gated.
    shellcheck -S warning scripts/*.sh bin/*
    scripts/test-pre-push.sh
    scripts/test-machine-idle.sh
    scripts/test-attest.sh
    scripts/test-ci-changes.sh
    scripts/test-ci-check-smoke.sh
    scripts/test-nightly.sh
    scripts/test-require-ci-success.sh
    scripts/test-demo-test.sh
    # The load tests' verdict logic; the load run itself needs a service and is not a gate (CRM-T577).
    node --test tests/load/thresholds.test.mjs
    ;;
  lint)
    # Spelling (`_typos.toml` lists what is not a typo and leaves the translations out), and the
    # security audit of the GitHub workflows: template injection, credentials left in the
    # workspace, caches in jobs that publish. Offline, so it needs no token.
    typos
    zizmor --offline .github
    # Markdown (`.rumdl.toml`: line length and the links to sibling projects are not checked).
    rumdl check .
    # The supplier assurance pack's matrix names real requirements and control-mapping rows (CRM-T276).
    python3 scripts/check-assurance-pack.py
    # Figures, commands and schedules the documents state, against what decides them (CRM-T578).
    python3 scripts/check-document-claims.py
    ;;
  pins)
    # Every action and image is pinned, and every CI step goes through this file.
    python3 scripts/check-actions-pinned.py
    python3 scripts/test_check_actions_pinned.py
    python3 scripts/check-ci-entry-point.py
    python3 scripts/test_check_ci_entry_point.py
    # CRM-R114: every runtime dependency is in the cryptography inventory or classed as none.
    python3 scripts/check-crypto-inventory.py
    python3 scripts/test_check_crypto_inventory.py
    # CRM-T404: the reader of Gradle's dependency tree behind the mobile bills of materials.
    python3 scripts/test_mobile_sbom.py
    ;;
  secrets)
    # Reviewed findings, with reasons, are in `.gitleaksignore`. Needs the whole history.
    gitleaks detect --source . --redact --no-banner
    ;;
  mutants)
    # CRM-T94: change each pure rule a little and check that a unit test notices. A mutant that
    # survives is a rule no test pins. Scheduled weekly, not on every push: it takes a while.
    # The rules are the domain crate (CRM-T260), whose unit tests need nothing of the service.
    # CRM-T259: the matcher too, whole: it takes minutes, so a sharded run takes it in shard 0 only.
    # A finding in the matcher must not leave the domain rules untested, so both run (CRM-T423).
    # Both crates' .cargo/mutants.toml run the tests with cargo-nextest.
    need_nextest
    status=0 code=0
    if [[ -z "${CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_SHARD:-}" || "${CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_SHARD}" == 0/* ]]; then
      (cd "${MATCHER}" && cargo mutants -j "${CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_JOBS:-2}" --no-shuffle --output "${PWD}/mutants-out") || status=$?
    fi
    (cd "${DOMAIN}" && cargo mutants -j "${CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_JOBS:-2}" --no-shuffle --output "${PWD}/mutants-out" ${CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_SHARD:+--shard "${CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_SHARD}"} "${@:2}") || code=$?
    # cargo-mutants exits 2 for a missed mutant and 3 for a timeout; any other failure is a broken run,
    # and is the one to report.
    if ((status == 0 || (code != 0 && (status == 2 || status == 3)))); then status="${code}"; fi
    exit "${status}"
    ;;
  bench)
    # CRM-T266: the criterion benchmarks, the matcher's and the domain rules'. A reading of this
    # machine for BENCHMARKS.md, not a gate, so no hosted runner's noisy neighbours run it.
    # CONTACT_RELATIONSHIP_MANAGEMENT_BENCH_SAVE=<name> saves the run as a named baseline (in each crate's target/criterion);
    # CONTACT_RELATIONSHIP_MANAGEMENT_BENCH_BASELINE=<name> compares with one saved earlier, and criterion prints each change.
    # Further arguments go to criterion, such as a filter: scripts/ci-check.sh bench '^calendar/'.
    bench_args=()
    if [[ -n "${CONTACT_RELATIONSHIP_MANAGEMENT_BENCH_SAVE:-}" ]]; then bench_args+=(--save-baseline "${CONTACT_RELATIONSHIP_MANAGEMENT_BENCH_SAVE}"); fi
    if [[ -n "${CONTACT_RELATIONSHIP_MANAGEMENT_BENCH_BASELINE:-}" ]]; then bench_args+=(--baseline-lenient "${CONTACT_RELATIONSHIP_MANAGEMENT_BENCH_BASELINE}"); fi
    bench_args+=("${@:2}")
    (cd "${MATCHER}" && cargo bench --bench matching -- ${bench_args[@]+"${bench_args[@]}"})
    (cd "${DOMAIN}" && cargo bench --bench rules -- ${bench_args[@]+"${bench_args[@]}"})
    ;;
  mutants-diff)
    # CRM-T259: only the mutants in lines changed since a base commit (CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_BASE, or the
    # argument, default origin/main), in the matcher and the domain rules, so a rule that no
    # test pins fails the change that adds it rather than the weekly run.
    base="${2:-${CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_BASE:-origin/main}}"
    # A base that is not here, as after a force-push, leaves the change untested: an error, not a pass
    # (CRM-T573).
    if [[ "${base}" =~ ^0+$ ]] || ! git rev-parse --verify --quiet "${base}^{commit}" >/dev/null; then
      echo "mutants-diff: no base commit (${base}) to compare with; nothing was tested. Name one with" >&2
      echo "CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_BASE or as the argument." >&2
      exit 2
    fi
    need_nextest
    # cargo-mutants reads the diff's paths from the workspace root, so each crate's diff is relative
    # to its own root: the matcher is one, and the domain crate's is the service's directory. A diff
    # relative to the wrong directory matches no file and passes having tested nothing.
    status=0
    for each in "${MATCHER}:${MATCHER}" "${SVC}:${DOMAIN}"; do
      root="${each%%:*}" crate="${each#*:}"
      diff="$(mktemp)"
      git diff --relative="${root}/" "${base}" -- "${crate}/src" >"${diff}"
      if [[ -s "${diff}" ]]; then
        (cd "${crate}" && cargo mutants -j "${CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_JOBS:-2}" --no-shuffle --in-diff "${diff}" --output "${PWD}/mutants-diff-out") || status=$?
      else
        echo "mutants-diff: ${crate}/src is unchanged since ${base}"
      fi
      rm -f "${diff}"
    done
    exit "${status}"
    ;;
  supply-chain)
    # CRM-T34: known-vulnerability, licence, and source gates, plus SBOMs
    # (CycloneDX) written to sbom/ for the release record.
    mkdir -p sbom
    (cd "${SVC}" && cargo audit && cargo deny check advisories bans licenses sources)
    # CRM-T361: RUSTSEC-2026-0620 is ignored for curve25519-dalek 4.x only (stable builds leave its
    # faulty backend out). The ignore is by id, so refuse an unfixed 5.0 here.
    if grep -q '^version = "5\.0\.' <<<"$(grep -A1 '^name = "curve25519-dalek"$' "${SVC}/Cargo.lock")"; then
      echo "supply-chain: curve25519-dalek 5.0 has RUSTSEC-2026-0620; use 5.1.0 or later" >&2
      exit 1
    fi
    # The matcher is published on its own, so it has its own gate.
    (cd "${MATCHER}" && cargo audit && cargo deny check advisories bans licenses sources)
    # CRM-T404: the matcher is published and the site is served, so each has its own bill of materials.
    (cd "${MATCHER}" && cargo cyclonedx --format json --spec-version 1.5 --override-filename matcher.cdx \
      && mv matcher.cdx.json ../sbom/matcher.cdx.json)
    # cargo cyclonedx writes one per workspace member; the domain crate's dependencies are in the
    # service's, the one the release signs, so its own copy is removed rather than left in the tree.
    (cd "${SVC}" && cargo cyclonedx --format json --spec-version 1.5 --override-filename service.cdx \
      && mv service.cdx.json ../sbom/service.cdx.json \
      && rm -f contact-relationship-management-domain/service.cdx.json)
    (cd "${FE}" && pnpm install --frozen-lockfile && pnpm audit --prod \
      && pnpm sbom --sbom-format cyclonedx --prod > ../sbom/ui.cdx.json)
    (cd "${SITE}" && pnpm install --frozen-lockfile && pnpm audit --prod \
      && pnpm sbom --sbom-format cyclonedx --prod > ../sbom/site.cdx.json)
    ;;
  semver)
    # The matcher is published to crates.io, so a breaking change to its public
    # API must come with a new version. Compares against the last published
    # release; run it before publishing. Needs cargo-semver-checks 0.51 or
    # later to read Rust 1.99's rustdoc output.
    (cd "${MATCHER}" && cargo semver-checks)
    ;;
  mobile-swift)
    # CRM-T304: the iOS app's rules and API client (swift test), then a build for the iOS Simulator. Lily for Swift is
    # fetched at the commit in lily-design-system.lock (CRM-D28).
    scripts/fetch-lily.sh
    # CRM-T404: the app's bill of materials. Lily at its pinned commit is the whole list, and the script
    # refuses a manifest or project that names any other package.
    mkdir -p sbom
    python3 scripts/mobile-sbom.py ios "${IOS}/Package.swift" "${IOS}/App/CRMMobile.xcodeproj/project.pbxproj" \
      vendor/lily-design-system/lily-design-system-swift/Package.swift > sbom/ios.cdx.json
    (cd "${IOS}" && swift test)
    (cd "${IOS}/App" && xcodebuild -project CRMMobile.xcodeproj -scheme CRMMobile \
      -destination 'generic/platform=iOS Simulator' -derivedDataPath ../.build/xcode CODE_SIGNING_ALLOWED=NO build)
    ;;
  mobile-kotlin)
    # CRM-T304: the Android app's rules and API client on the JVM, its unit tests, lint for APIs newer
    # than minSdk (CRM-T423), and a debug build. Needs the
    # Android SDK (ANDROID_HOME). Lily for Kotlin is fetched at the commit in lily-design-system.lock (CRM-D28).
    scripts/fetch-lily.sh
    (cd "${ANDROID}" && ./gradlew --no-daemon :core:test :app:testDebugUnitTest :app:lintDebug :app:assembleDebug)
    # CRM-T404: the app's bill of materials, from the versions Gradle resolved for the release build.
    mkdir -p sbom
    (cd "${ANDROID}" && ./gradlew --no-daemon -q :app:dependencies --configuration releaseRuntimeClasspath) \
      > sbom/android-dependencies.txt
    python3 scripts/mobile-sbom.py android < sbom/android-dependencies.txt > sbom/android.cdx.json
    rm sbom/android-dependencies.txt
    ;;
  smoke)
    # Cheap-first, fail-fast local smoke stage (CRM-T418). Respects CRM_CI_ONLY (space-separated
    # subset of: docs scripts site matcher ui service swift kotlin).
    sanitize_kache
    slices="${CRM_CI_ONLY:-docs scripts site matcher ui service}"
    for slice in ${slices}; do
      case "${slice}" in
        docs | scripts | site | matcher | ui | service | swift | kotlin) ;;
        *)
          echo "smoke: unknown slice '${slice}' in CRM_CI_ONLY" >&2
          exit 2
          ;;
      esac
    done
    # A secret can be in any slice, so this runs whichever are chosen (CRM-T423).
    if command -v gitleaks >/dev/null 2>&1; then
      "${PWD}/scripts/ci-check.sh" secrets
    elif [[ "${CRM_CI_ALLOW_SKIP:-}" == "1" ]]; then
      echo "smoke: secrets skipped (missing gitleaks)"
    else
      echo "smoke: cannot scan for secrets (missing gitleaks; install it or set CRM_CI_ALLOW_SKIP=1)" >&2
      exit 2
    fi
    for slice in docs scripts site matcher ui service swift kotlin; do
      [[ " ${slices} " == *" ${slice} "* ]] || continue
      case "${slice}" in
        docs)
          "${PWD}/scripts/ci-check.sh" lint
          ;;
        scripts)
          "${PWD}/scripts/ci-check.sh" scripts
          "${PWD}/scripts/ci-check.sh" pins
          ;;
        site)
          (cd "${SITE}" && node scripts/sync-content.mjs --check)
          ;;
        matcher)
          (cd "${MATCHER}" && cargo fmt --check && cargo clippy --lib --tests -- -D warnings)
          need_nextest
          (cd "${MATCHER}" && cargo nextest run --lib)
          ;;
        ui)
          (cd "${FE}"             && { [[ -d node_modules && ! pnpm-lock.yaml -nt node_modules ]] || { { pnpm install --frozen-lockfile --offline || pnpm install --frozen-lockfile; } && touch node_modules; }; }             && pnpm run lint             && pnpm run check             && pnpm exec vitest run)
          ;;
        service)
          (cd "${SVC}" && cargo fmt --all --check)
          python3 scripts/check-checked-arithmetic.py
          (cd "${SVC}" && cargo clippy --workspace --lib --bins "${FEATURES[@]}" -- -D warnings)
          need_nextest
          (cd "${SVC}" && cargo nextest run --workspace "${FEATURES[@]}" --lib)
          ;;
        swift)
          # fetch-lily.sh does nothing when vendor/ already holds the pinned commit (CRM-T423).
          if command -v swift >/dev/null 2>&1 && xcodebuild -version >/dev/null 2>&1; then
            scripts/fetch-lily.sh
            (cd "${IOS}" && swift test)
          elif [[ "${CRM_CI_ALLOW_SKIP:-}" == "1" ]]; then
            echo "smoke: swift skipped (missing Xcode or swift)"
          else
            echo "smoke: swift cannot run (missing Xcode or swift; install them or set CRM_CI_ALLOW_SKIP=1)" >&2
            exit 2
          fi
          ;;
        kotlin)
          if command -v java >/dev/null 2>&1 && [[ -n "${ANDROID_HOME:-}" && -d "${ANDROID_HOME}" ]]; then
            scripts/fetch-lily.sh
            (cd "${ANDROID}" && ./gradlew --no-daemon :core:test :app:testDebugUnitTest)
          elif [[ "${CRM_CI_ALLOW_SKIP:-}" == "1" ]]; then
            echo "smoke: kotlin skipped (missing JDK or ANDROID_HOME)"
          else
            echo "smoke: kotlin cannot run (missing JDK or ANDROID_HOME; install them or set CRM_CI_ALLOW_SKIP=1)" >&2
            exit 2
          fi
          ;;
      esac
    done
    ;;
  changed)
    # Classify changed files and run `smoke` only for affected local slices (CRM-T418).
    sanitize_kache
    include_untracked=0
    base_rev=""
    shift
    while (($# > 0)); do
      case "$1" in
        --include-untracked)
          include_untracked=1
          ;;
        -*)
          echo "changed: unknown option: $1" >&2
          exit 2
          ;;
        *)
          if [[ -n "${base_rev}" ]]; then
            echo "usage: $0 changed [base] [--include-untracked]" >&2
            exit 2
          fi
          base_rev="$1"
          ;;
      esac
      shift
    done
    changed_wt="$({
      git -c core.quotePath=false diff --no-renames --name-only HEAD 2>/dev/null || true
      git -c core.quotePath=false diff --cached --no-renames --name-only 2>/dev/null || true
      if ((include_untracked == 1)); then
        git -c core.quotePath=false ls-files --others --exclude-standard 2>/dev/null || true
      else
        git -c core.quotePath=false ls-files --others --exclude-standard 2>/dev/null | grep -v '^docs/audits/' || true
      fi
    } | awk 'NF && !seen[$0]++')"
    if [[ -n "${base_rev}" ]]; then
      git rev-parse --verify --quiet "${base_rev}^{commit}" >/dev/null || {
        echo "changed: unknown base revision '${base_rev}'" >&2
        exit 2
      }
      changed_files="$({
        git -c core.quotePath=false diff --no-renames --name-only "${base_rev}" HEAD 2>/dev/null || true
        printf '%s
' "${changed_wt}"
      } | awk 'NF && !seen[$0]++')"
      changed_scope="${base_rev}..HEAD + working tree"
    elif [[ -n "${changed_wt}" ]]; then
      changed_files="${changed_wt}"
      changed_scope="working tree"
    elif git rev-parse --verify --quiet HEAD~1 >/dev/null; then
      changed_files="$(git -c core.quotePath=false diff --no-renames --name-only HEAD~1 HEAD | awk 'NF && !seen[$0]++')"
      changed_scope="HEAD~1..HEAD"
    else
      echo "changed: clean working tree and no parent commit (HEAD~1); nothing to run"
      exit 0
    fi
    if [[ -z "${changed_files}" ]]; then
      echo "changed (${changed_scope}): no changed files; nothing to run"
      exit 0
    fi
    projects="$(printf '%s
' "${changed_files}" | "${PWD}/scripts/ci-changes.sh" --local-projects)"
    if [[ -z "${projects}" ]]; then
      echo "changed (${changed_scope}): no local CI projects affected; nothing to run"
      exit 0
    fi
    echo "changed (${changed_scope}): running smoke for ${projects}"
    CRM_CI_ONLY="${projects}" "${PWD}/scripts/ci-check.sh" smoke
    ;;
  pre-push)
    # What scripts/pre-push-gate.sh runs on the commit being pushed (CRM-T187, CRM-T418).
    # Defaults to `smoke` (respecting CRM_CI_ONLY); set CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE=full
    # for the full pre-push sequence.
    mode="${CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE:-smoke}"
    case "${mode}" in
      smoke)
        if [[ -n "${CRM_CI_ONLY:-}" ]]; then
          CRM_CI_ONLY="${CRM_CI_ONLY}" "${PWD}/scripts/ci-check.sh" smoke
        else
          "${PWD}/scripts/ci-check.sh" smoke
        fi
        ;;
      full | all)
        for each in fmt lint scripts pins secrets clippy; do
          "${PWD}/scripts/ci-check.sh" "${each}"
        done
        need_nextest
        (cd "${SVC}" && cargo nextest run --workspace "${FEATURES[@]}" --lib)
        (cd "${MATCHER}" && cargo nextest run --lib)
        (cd "${FE}" && pnpm install --frozen-lockfile && pnpm run lint)
        # The site's copy of the documents: a spec edit without a sync failed `site` in CI (CRM-T354).
        (cd "${SITE}" && node scripts/sync-content.mjs --check)
        ;;
      *)
        echo "pre-push: unknown CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE '${mode}' (use smoke or full)" >&2
        exit 2
        ;;
    esac
    ;;
  all)
    # Every stage, in one process each, on after a failure so one run shows every problem. test-db
    # needs PostgreSQL and Redis: see its comment above. A pass on a clean tree is recorded by
    # scripts/attest.sh; a dirty tree or a failed stage records nothing.
    # Vite will not load test files from under .git, so `front-end` would fail after minutes of work.
    if [[ "${PWD}/" == */.git/* ]]; then
      echo "ci-check: run all from a checkout outside .git, not ${PWD}" >&2
      exit 2
    fi
    failed=()
    attest_commit="$("${PWD}/scripts/attest.sh" start)"
    attest_stages="$(mktemp)"
    trap 'rm -f "${attest_stages}"' EXIT
    for each in "${ALL_STAGES[@]}"; do
      started="${SECONDS}"
      code=0
      "${PWD}/scripts/ci-check.sh" "${each}" || code=$?
      if ((code == 0)); then outcome=passed; else outcome=FAILED; failed+=("${each}"); fi
      echo "ci-check: ${each} ${outcome} in $((SECONDS - started))s"
      echo "${each} ${code} $((SECONDS - started))" >>"${attest_stages}"
    done
    if ((${#failed[@]} > 0)); then
      echo "ci-check: failed: ${failed[*]}" >&2
      exit 1
    fi
    echo "ci-check: all ${#ALL_STAGES[@]} stages passed"
    if [[ -n "${attest_commit}" ]]; then
      "${PWD}/scripts/attest.sh" write "${attest_commit}" "${attest_stages}"
    fi
    ;;
  *)
    echo "unknown stage: ${stage}" >&2
    exit 2
    ;;
esac
