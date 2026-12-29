#!/usr/bin/env bash
# Tests for scripts/ci-changes.sh and an external-file-read census across tests and scripts (CRM-T418).
set -euo pipefail

cd "$(dirname "$0")/.."
failures=0

pass() { echo "ok - $1"; }
fail() {
  echo "not ok - $1" >&2
  failures=$((failures + 1))
}

assert_projects() {
  local label="$1" expected="$2"
  shift 2
  local got
  got="$(printf '%s\n' "$@" | scripts/ci-changes.sh --local-projects)"
  if [[ "${got}" == "${expected}" ]]; then
    pass "${label}"
  else
    fail "${label} (expected '${expected}', got '${got}')"
  fi
}

assert_script_tests() {
  local label="$1" expected="$2"
  shift 2
  local got
  got="$(printf '%s\n' "$@" | scripts/ci-changes.sh --needs-script-tests)"
  if [[ "${got}" == "${expected}" ]]; then
    pass "${label}"
  else
    fail "${label} (expected '${expected}', got '${got}')"
  fi
}

# Fixed slice routing cases
assert_projects "empty input yields empty" ""
assert_projects "service source routes to service" "service" "contact-relationship-management-service-with-rust/src/lib.rs"
assert_projects "matcher source routes to matcher" "matcher" "contact-relationship-management-matcher-with-rust/src/matcher.rs"
assert_projects "ui source routes to ui" "ui" "contact-relationship-management-ui-with-svelte/src/routes/+page.svelte"
assert_projects "site config routes to site" "site" "contact-relationship-management.github.io/svelte.config.js"
assert_projects "swift source routes to swift" "swift" "contact-relationship-management-mobile-app-with-swift/Sources/CRMCore/Client.swift"
assert_projects "kotlin source routes to kotlin" "kotlin" "contact-relationship-management-mobile-app-with-kotlin/core/src/main/kotlin/Client.kt"
assert_projects "pure spec doc routes to docs" "docs" "spec/purpose.md"
assert_projects "agents guides route to docs" "docs" "agents/podman-disk-space/index.md"
assert_projects "subproject changelog routes to docs only" "docs" "contact-relationship-management-service-with-rust/CHANGELOG.md"
assert_projects "scripts route to docs and scripts" "docs scripts" "scripts/ci-check.sh"

# Cross-project and test-read doc routing
for input in templates.rs column_names.rs; do
  assert_projects "demo reads ${input}" "service ui" \
    "contact-relationship-management-service-with-rust/contact-relationship-management-domain/src/rules/${input}"
done
assert_projects "currency.rs routes to service, ui and kotlin" "service ui kotlin" \
  "contact-relationship-management-service-with-rust/contact-relationship-management-domain/src/rules/currency.rs"
assert_projects "privacy-notice.md routes to ui, site, docs" "ui site docs" "docs/privacy-notice.md"
assert_projects "site src routes to ui and site" "ui site" "contact-relationship-management.github.io/src/routes/+layout.svelte"
assert_projects "personal-data-inventory.md routes to service and docs" "service docs" "spec/compliance/personal-data-inventory.md"
assert_projects "matcher README routes to matcher and docs" "matcher docs" "contact-relationship-management-matcher-with-rust/README.md"
assert_projects "UI translation register routes to ui and docs" "ui docs" "contact-relationship-management-ui-with-svelte/spec/translation-register.md"
assert_projects "README.md routes to site and docs" "site docs" "README.md"
assert_projects "locales privacy routes to ui, site, docs" "ui site docs" "locales/ar-001/privacy/index.md"
assert_projects "unknown top-level file routes to all slices" "service matcher ui site swift kotlin docs scripts" "unknown-top-level.xyz"

# Paths no mobile app reads must not ask for Xcode or the Android SDK (CRM-T423).
assert_projects "compose.yaml routes to docs and scripts" "docs scripts" "compose.yaml"
assert_projects "tests/load routes to docs and scripts" "docs scripts" "tests/load/scripts/contacts.test.js"
assert_projects "tests/long-running routes to docs and scripts" "docs scripts" "tests/long-running/Makefile"
assert_projects "tools route to site, docs and scripts" "site docs scripts" "tools/gen_sitemap.py"
assert_projects "the database container's init script routes to service, docs and scripts" "service docs scripts" "ci/postgres-init/10-extensions.sh"
unmapped=""
while IFS= read -r tracked; do
  [[ "$(scripts/ci-changes.sh --local-projects "${tracked}")" == "service matcher ui site swift kotlin docs scripts" ]] \
    && unmapped="${unmapped} ${tracked}"
done < <(git -c core.quotePath=false ls-files | sed -E 's,^([^/]+/[^/]+/).*,\1x,' | sort -u)
if [[ -z "${unmapped}" ]]; then
  pass "no tracked path is unmapped"
else
  fail "tracked paths that select every slice:${unmapped}"
fi

# Positional args and --stdin
got_args="$(scripts/ci-changes.sh --local-projects spec/purpose.md contact-relationship-management-matcher-with-rust/src/lib.rs)"
if [[ "${got_args}" == "matcher docs" ]]; then
  pass "positional path arguments work"
else
  fail "positional path arguments work (got '${got_args}')"
fi

# --needs-script-tests
assert_script_tests "scripts/ci-check.sh needs script tests" "true" "scripts/ci-check.sh"
assert_script_tests "workflow edit needs script tests" "true" ".github/workflows/ci.yml"
assert_script_tests "spec/purpose.md does not need script tests" "false" "spec/purpose.md"

# External-file-read census: scan tests and sync-content.mjs for cross-project/doc reads
# and assert ci-changes.sh includes the consuming slice for every discovered path.
if python3 - <<'PY'
import re
import subprocess
import sys
from pathlib import Path

root = Path(".")
checks = []  # (consumer_slice, repo_relative_path, source_file)

# 1. Rust tests/src reading outside their crate (../spec, ../docs, ../README.md, etc.)
for crate, slice_name in [
    ("contact-relationship-management-matcher-with-rust", "matcher"),
    ("contact-relationship-management-service-with-rust", "service"),
]:
    crate_dir = root / crate
    for sub in ("src", "tests"):
        for rs in sorted((crate_dir / sub).rglob("*.rs")):
            text = rs.read_text(encoding="utf-8", errors="ignore")
            for m in re.finditer(r'(?:"|\.\./)([A-Za-z0-9_./-]+\.(?:md|json|txt|csv|toml|sql))', text):
                idx = m.start()
                ctx = text[max(0, idx - 80):idx + len(m.group(0)) + 20]
                if ".." not in ctx or ("include_str!" not in ctx and "read_to_string" not in ctx and "File::open" not in ctx):
                    continue
                rel = m.group(1)
                if (crate_dir / rel).exists() and not (root / rel).exists():
                    continue
                if (root / rel).exists():
                    checks.append((slice_name, rel, str(rs)))

# 2. UI unit tests reading docs/, locales/, site src/, or service files
ui_dir = root / "contact-relationship-management-ui-with-svelte"
for ts in sorted((ui_dir / "tests").rglob("*.ts")):
    text = ts.read_text(encoding="utf-8", errors="ignore")
    for m in re.finditer(r'["\']([^"\']*(?:docs/privacy-notice\.md|spec/translation-register\.md|contact-relationship-management-service-with-rust/[^"\']+|contact-relationship-management\.github\.io/src[^"\']*))["\']', text):
        rel = m.group(1).lstrip("./")
        while rel.startswith("../"):
            rel = rel[3:]
        if rel == "spec/translation-register.md":
            rel = "contact-relationship-management-ui-with-svelte/spec/translation-register.md"
        if rel == "contact-relationship-management.github.io/src":
            rel = "contact-relationship-management.github.io/src/routes/+layout.svelte"
        if (root / rel).exists():
            checks.append(("ui", rel, str(ts)))

# 3. Site sync-content.mjs DOCS list
sync_text = (root / "contact-relationship-management.github.io/scripts/sync-content.mjs").read_text(encoding="utf-8")
docs_block = re.search(r"const DOCS = \[(.*?)\];", sync_text, re.S)
if docs_block:
    for m in re.finditer(r'"([^"]+)"', docs_block.group(1)):
        rel = m.group(1)
        if (root / rel).exists():
            checks.append(("site", rel, "sync-content.mjs"))

# 4. Python governance checks
checks.append(("scripts", "spec/post-quantum-cryptography/inventory.md", "check-crypto-inventory.py"))
checks.append(("docs", "spec/compliance/supplier-assurance/shared-responsibility.md", "check-assurance-pack.py"))

if not checks:
    print("census found no external reads", file=sys.stderr)
    sys.exit(1)

bad = 0
for expected_slice, rel, src in checks:
    out = subprocess.check_output(
        ["scripts/ci-changes.sh", "--local-projects", rel],
        text=True,
    ).strip().split()
    if expected_slice not in out:
        print(f"census mismatch: {src} reads {rel} -> got {out}, expected {expected_slice}", file=sys.stderr)
        bad += 1
if bad:
    sys.exit(1)
print(f"census verified {len(checks)} external file read(s)")
PY
then
  pass "external-file-read census routes every cross-project/doc input"
else
  fail "external-file-read census routes every cross-project/doc input"
fi

if ((failures > 0)); then
  echo "test-ci-changes: ${failures} failed" >&2
  exit 1
fi
echo "test-ci-changes: all passed"
