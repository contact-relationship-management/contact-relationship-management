#!/usr/bin/env bash
# Classify changed repository paths into local CI slices or script-test need (CRM-T418).
#
#   scripts/ci-changes.sh --local-projects [--stdin | <path>...]
#   scripts/ci-changes.sh --needs-script-tests [--stdin | <path>...]
#
# Reads newline-separated paths from stdin when no path arguments are given (or with --stdin).
# `--local-projects` prints a space-separated subset of:
#   service matcher ui site swift kotlin docs scripts
# `--needs-script-tests` prints `true` or `false`.
#
# Unknown paths enable every slice so a new top-level file cannot be skipped silently.
set -euo pipefail

mode="local"
force_stdin=0
paths=()

while (($# > 0)); do
  case "$1" in
    --local-projects)
      mode="local"
      ;;
    --needs-script-tests)
      mode="script_tests"
      ;;
    --stdin)
      force_stdin=1
      ;;
    --)
      shift
      while (($# > 0)); do
        paths+=("$1")
        shift
      done
      break
      ;;
    -h | --help)
      echo "usage: $0 [--local-projects | --needs-script-tests] [--stdin | <path>...]"
      exit 0
      ;;
    -*)
      echo "ci-changes: unknown option: $1" >&2
      exit 64
      ;;
    *)
      paths+=("$1")
      ;;
  esac
  shift
done

if ((force_stdin == 1 || ${#paths[@]} == 0)); then
  while IFS= read -r line; do
    [[ -n "${line}" ]] && paths+=("${line}")
  done
fi

l_service=false
l_matcher=false
l_ui=false
l_site=false
l_swift=false
l_kotlin=false
l_docs=false
l_scripts=false
needs_script_tests=false

for path in ${paths[@]+"${paths[@]}"}; do
  path="${path#./}"
  [[ -n "${path}" ]] || continue
  case "${path}" in
    # demo.test.ts compares translations with both domain tables.
    contact-relationship-management-service-with-rust/contact-relationship-management-domain/src/rules/templates.rs | \
    contact-relationship-management-service-with-rust/contact-relationship-management-domain/src/rules/column_names.rs)
      l_service=true
      l_ui=true
      ;;
    # Cross-project reads: UI money.test.ts and the Android app's MoneyTest parse MINOR_UNITS from currency.rs.
    contact-relationship-management-service-with-rust/contact-relationship-management-domain/src/rules/currency.rs)
      l_service=true
      l_ui=true
      l_kotlin=true
      ;;
    # Manifests checked by check-crypto-inventory.py (pins -> scripts slice).
    contact-relationship-management-service-with-rust/Cargo.toml | \
    contact-relationship-management-service-with-rust/contact-relationship-management-domain/Cargo.toml)
      l_service=true
      l_scripts=true
      ;;
    contact-relationship-management-matcher-with-rust/Cargo.toml)
      l_matcher=true
      l_scripts=true
      ;;
    contact-relationship-management-ui-with-svelte/package.json)
      l_ui=true
      l_scripts=true
      ;;
    # Matcher README.md holds calibration tables checked by tests/tuning.rs.
    contact-relationship-management-matcher-with-rust/README.md)
      l_matcher=true
      l_docs=true
      ;;
    contact-relationship-management-service-with-rust/*.md | \
    contact-relationship-management-matcher-with-rust/*.md | \
    contact-relationship-management-mobile-app-with-swift/*.md | \
    contact-relationship-management-mobile-app-with-kotlin/*.md | \
    contact-relationship-management.github.io/*.md)
      l_docs=true
      ;;
    # UI translation register and review records are read by UI unit tests.
    contact-relationship-management-ui-with-svelte/spec/*)
      l_ui=true
      l_docs=true
      ;;
    contact-relationship-management-ui-with-svelte/*.md)
      l_docs=true
      ;;
    contact-relationship-management-service-with-rust/*)
      l_service=true
      ;;
    contact-relationship-management-matcher-with-rust/*)
      l_matcher=true
      ;;
    contact-relationship-management-ui-with-svelte/*)
      l_ui=true
      ;;
    # UI privacy-notice.test.ts scans site source for cookie/storage writes.
    contact-relationship-management.github.io/src/*)
      l_site=true
      l_ui=true
      ;;
    contact-relationship-management.github.io/*)
      l_site=true
      ;;
    contact-relationship-management-mobile-app-with-swift/*)
      l_swift=true
      ;;
    contact-relationship-management-mobile-app-with-kotlin/*)
      l_kotlin=true
      ;;
    lily-design-system.lock)
      l_swift=true
      l_kotlin=true
      ;;
    scripts/fetch-lily.sh)
      l_swift=true
      l_kotlin=true
      l_scripts=true
      l_docs=true
      needs_script_tests=true
      ;;
    rust-toolchain.toml)
      l_service=true
      l_matcher=true
      ;;
    package.json | pnpm-lock.yaml | .syncpackrc.json)
      l_ui=true
      l_site=true
      ;;
    docs/privacy-notice.md | locales/*/privacy/*)
      l_ui=true
      l_site=true
      l_docs=true
      ;;
    locales/* | README.md | COMPARISONS.md | INSTALL.md | \
    docs/tutorial-first-tour.md | docs/tutorial-family-bridges.md | docs/tutorial-first-api-calls.md | \
    docs/faq/index.md | spec/index.md | spec/locale/index.md | docs/compare/*)
      l_site=true
      l_docs=true
      ;;
    spec/compliance/personal-data-inventory.md)
      l_service=true
      l_docs=true
      ;;
    spec/post-quantum-cryptography/inventory.md)
      l_docs=true
      l_scripts=true
      ;;
    scripts/check-checked-arithmetic.py)
      l_service=true
      l_scripts=true
      l_docs=true
      needs_script_tests=true
      ;;
    .github/* | .woodpecker.yml | scripts/* | bin/* | Makefile)
      l_scripts=true
      l_docs=true
      needs_script_tests=true
      ;;
    # The database container's init scripts, mounted by the service's compose.test.yaml.
    ci/*)
      l_service=true
      l_scripts=true
      l_docs=true
      ;;
    # The demo's compose file (its images are checked by `pins`) and the load tests, which no slice runs.
    compose.yaml | tests/*)
      l_scripts=true
      l_docs=true
      ;;
    # gen_sitemap.py writes the site's sitemap.
    tools/*)
      l_site=true
      l_scripts=true
      l_docs=true
      ;;
    _typos.toml | .rumdl.toml | .gitleaksignore | .gitignore | \
    AGENTS.md | CLAUDE.md | CHANGELOG.md | CONTRIBUTING.md | GOVERNANCE.md | \
    SECURITY.md | AI_STATEMENT.md | BENCHMARKS.md | CODE_OF_CONDUCT.md | \
    CODEOWNERS | CITATION.cff | MAINTAINERS.md | NEWS.md | RFC.md | \
    LICENSE.md | LICENSES/* | llms.txt | llms.json | .sota/* | spec/* | docs/* | skills/* | agents/* | *.md)
      l_docs=true
      ;;
    *)
      l_service=true
      l_matcher=true
      l_ui=true
      l_site=true
      l_swift=true
      l_kotlin=true
      l_docs=true
      l_scripts=true
      needs_script_tests=true
      ;;
  esac
done

case "${mode}" in
  local)
    out=""
    [[ "${l_service}" == true ]] && out="${out} service"
    [[ "${l_matcher}" == true ]] && out="${out} matcher"
    [[ "${l_ui}" == true ]] && out="${out} ui"
    [[ "${l_site}" == true ]] && out="${out} site"
    [[ "${l_swift}" == true ]] && out="${out} swift"
    [[ "${l_kotlin}" == true ]] && out="${out} kotlin"
    [[ "${l_docs}" == true ]] && out="${out} docs"
    [[ "${l_scripts}" == true ]] && out="${out} scripts"
    printf '%s\n' "${out# }"
    ;;
  script_tests)
    printf '%s\n' "${needs_script_tests}"
    ;;
esac
