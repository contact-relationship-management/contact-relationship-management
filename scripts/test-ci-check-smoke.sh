#!/usr/bin/env bash
# Tests for `scripts/ci-check.sh smoke` and `changed` in a throwaway git repository (CRM-T418).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck disable=SC2046 # one variable name per word
unset $(git rev-parse --local-env-vars) 2>/dev/null || true
unset CRM_CI_ALLOW_SKIP CRM_CI_ONLY CONTACT_RELATIONSHIP_MANAGEMENT_KEEP_CACHE

base="$(mktemp -d)"
trap 'rm -rf "${base}"' EXIT
failures=0

pass() { echo "ok - $1"; }
fail() {
  echo "not ok - $1" >&2
  failures=$((failures + 1))
}

repo="${base}/repo"
mkdir -p "${repo}/scripts" "${repo}/docs" "${repo}/.github/workflows" \
  "${repo}/contact-relationship-management-service-with-rust/src" \
  "${repo}/contact-relationship-management-matcher-with-rust/src" \
  "${repo}/contact-relationship-management-ui-with-svelte/node_modules" \
  "${repo}/contact-relationship-management.github.io" \
  "${repo}/contact-relationship-management-mobile-app-with-swift" \
  "${repo}/contact-relationship-management-mobile-app-with-kotlin"

cp "${here}/ci-check.sh" "${here}/ci-changes.sh" "${repo}/scripts/"
chmod +x "${repo}/scripts/"*.sh

stubs="${base}/stubs"
kache_shims="${base}/kache/shims"
mkdir -p "${stubs}" "${kache_shims}"
log="${base}/calls.log"
: >"${log}"

for tool in typos zizmor rumdl gitleaks cargo cargo-nextest pnpm node; do
  cat >"${stubs}/${tool}" <<STUB
#!/usr/bin/env bash
printf '%s %s\n' "${tool}" "\$*" >>"${log}"
exit 0
STUB
  chmod +x "${stubs}/${tool}"
done
cat >"${stubs}/python3" <<STUB
#!/usr/bin/env bash
printf 'python3 %s\n' "\$*" >>"${log}"
exit 0
STUB
chmod +x "${stubs}/python3"
cat >"${kache_shims}/cc" <<'STUB'
#!/usr/bin/env bash
exit 99
STUB
chmod +x "${kache_shims}/cc"

git -C "${repo}" init -q -b main
git -C "${repo}" config user.name test
git -C "${repo}" config user.email test@example.invalid
echo "# CRM" >"${repo}/docs/note.md"
git -C "${repo}" add .
git -C "${repo}" commit -qm init

echo "update" >>"${repo}/docs/note.md"
git -C "${repo}" add docs/note.md
git -C "${repo}" commit -qm docs-only

# 1. Clean working tree falls back to HEAD~1..HEAD (docs-only -> typos/zizmor/rumdl, no cargo/pnpm)
: >"${log}"
if PATH="${kache_shims}:${stubs}:${PATH}" \
   RUSTC_WRAPPER=kache CARGO_BUILD_RUSTC_WRAPPER=kache CC_KNOWN_WRAPPER_CUSTOM=kache \
   CC="${kache_shims}/cc" CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER="kache test-runner" \
   "${repo}/scripts/ci-check.sh" changed >/dev/null 2>&1; then
  if grep -q '^typos ' "${log}" && ! grep -q '^cargo ' "${log}" && ! grep -q '^pnpm ' "${log}"; then
    pass "changed on HEAD~1 docs commit runs docs smoke only"
  else
    fail "changed on HEAD~1 docs commit ran wrong tools: $(cat "${log}")"
  fi
else
  fail "changed on HEAD~1 docs commit exited non-zero"
fi

# 2. Untracked docs/audits/ does not trigger dirty worktree by default, while --include-untracked does
mkdir -p "${repo}/docs/audits"
echo "audit" >"${repo}/docs/audits/report.md"
echo "pub fn f() {}" >"${repo}/contact-relationship-management-matcher-with-rust/src/lib.rs"
git -C "${repo}" add contact-relationship-management-matcher-with-rust/src/lib.rs
git -C "${repo}" commit -qm matcher-only

: >"${log}"
if PATH="${stubs}:${PATH}" "${repo}/scripts/ci-check.sh" changed >/dev/null 2>&1; then
  if grep -q '^cargo nextest run --lib' "${log}" && ! grep -q '^typos ' "${log}"; then
    pass "untracked docs/audits is ignored by default in changed"
  else
    fail "untracked docs/audits triggered docs or missed matcher: $(cat "${log}")"
  fi
else
  fail "changed with untracked docs/audits failed"
fi

: >"${log}"
if PATH="${stubs}:${PATH}" "${repo}/scripts/ci-check.sh" changed HEAD~1 --include-untracked >/dev/null 2>&1; then
  if grep -q '^typos ' "${log}" && grep -q '^cargo nextest run --lib' "${log}"; then
    pass "changed --include-untracked includes untracked docs/audits"
  else
    fail "changed --include-untracked missed docs or matcher: $(cat "${log}")"
  fi
else
  fail "changed --include-untracked failed"
fi
rm -rf "${repo}/docs/audits"

# 3. Kache sanitization strips kache/shims and unsets kache vars inside smoke unless KEEP_CACHE=1
cat >"${stubs}/python3" <<'STUB'
#!/usr/bin/env bash
printf 'PATH=%s\nRUSTC_WRAPPER=%s\nCC=%s\nRUNNER=%s\n' \
  "${PATH}" "${RUSTC_WRAPPER:-}" "${CC:-}" "${CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER:-}"
STUB
chmod +x "${stubs}/python3"
sanitized="$(
  PATH="${kache_shims}:${stubs}:${PATH}" \
  RUSTC_WRAPPER=kache CARGO_BUILD_RUSTC_WRAPPER=kache CC_KNOWN_WRAPPER_CUSTOM=kache \
  CC="${kache_shims}/cc" CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER="kache test-runner" \
  CRM_CI_ONLY=docs "${repo}/scripts/ci-check.sh" smoke 2>&1
)"
if [[ "${sanitized}" != *"kache/shims"* ]] \
   && grep -q '^RUSTC_WRAPPER=$' <<<"${sanitized}" \
   && grep -q '^CC=$' <<<"${sanitized}" \
   && grep -q '^RUNNER=$' <<<"${sanitized}"; then
  pass "smoke sanitizes kache shims and wrapper variables by default"
else
  fail "smoke did not sanitize kache: ${sanitized}"
fi

kept="$(
  CONTACT_RELATIONSHIP_MANAGEMENT_KEEP_CACHE=1 \
  PATH="${kache_shims}:${stubs}:${PATH}" \
  RUSTC_WRAPPER=kache CC="${kache_shims}/cc" \
  CRM_CI_ONLY=docs "${repo}/scripts/ci-check.sh" smoke 2>&1
)"
if grep -q '^RUSTC_WRAPPER=kache$' <<<"${kept}"; then
  pass "CONTACT_RELATIONSHIP_MANAGEMENT_KEEP_CACHE=1 keeps compiler cache"
else
  fail "KEEP_CACHE=1 did not keep RUSTC_WRAPPER: ${kept}"
fi

# 4. Missing mobile prerequisites fail with exit 2 unless CRM_CI_ALLOW_SKIP=1
if PATH="${stubs}:${PATH}" CRM_CI_ONLY=kotlin ANDROID_HOME="${base}/missing-sdk" \
   "${repo}/scripts/ci-check.sh" smoke >/dev/null 2>&1; then
  fail "smoke kotlin fails when Android SDK/Lily missing"
else
  pass "smoke kotlin fails when Android SDK/Lily missing"
fi
if grep -q 'skipped' <<<"$(PATH="${stubs}:${PATH}" CRM_CI_ONLY=kotlin CRM_CI_ALLOW_SKIP=1 ANDROID_HOME="${base}/missing-sdk" \
   "${repo}/scripts/ci-check.sh" smoke 2>&1)"; then
  pass "smoke kotlin skips cleanly with CRM_CI_ALLOW_SKIP=1"
else
  fail "smoke kotlin skips cleanly with CRM_CI_ALLOW_SKIP=1"
fi

# 5. Unknown base revision fails changed
if PATH="${stubs}:${PATH}" "${repo}/scripts/ci-check.sh" changed nonexistent-rev >/dev/null 2>&1; then
  fail "changed rejects unknown base revision"
else
  pass "changed rejects unknown base revision"
fi

# 6. A rename selects the slice the file left as well as the one it joined (CRM-T423)
matcher_src=contact-relationship-management-matcher-with-rust/src
seq 1 40 >"${repo}/${matcher_src}/moved.rs"
git -C "${repo}" add "${matcher_src}/moved.rs"
git -C "${repo}" commit -qm add-file
git -C "${repo}" mv "${matcher_src}/moved.rs" docs/moved.md
for how in "working tree" "last commit" "named base"; do
  args=()
  [[ "${how}" == "named base" ]] && args=(HEAD~1)
  : >"${log}"
  if PATH="${stubs}:${PATH}" "${repo}/scripts/ci-check.sh" changed ${args[@]+"${args[@]}"} >/dev/null 2>&1 \
     && grep -q '^cargo nextest run --lib' "${log}" && grep -q '^typos ' "${log}"; then
    pass "a rename out of the matcher still tests the matcher (${how})"
  else
    fail "a rename out of the matcher skipped a slice (${how}): $(cat "${log}")"
  fi
  [[ "${how}" == "working tree" ]] && git -C "${repo}" commit -qm moved
done

# git quotes a path that is not ASCII unless told not to, and the quote matched no rule, so every slice ran.
echo "précis" >"${repo}/docs/précis.md"
git -C "${repo}" add "docs/précis.md"
git -C "${repo}" commit -qm not-ascii
: >"${log}"
if PATH="${stubs}:${PATH}" "${repo}/scripts/ci-check.sh" changed >/dev/null 2>&1 \
   && grep -q '^typos ' "${log}" && ! grep -q '^cargo ' "${log}"; then
  pass "a document whose name is not ASCII runs docs smoke only"
else
  fail "a document whose name is not ASCII ran: $(cat "${log}")"
fi

# 7. Smoke scans for secrets whatever the slice, and does not pass quietly without the scanner (CRM-T423)
: >"${log}"
if PATH="${stubs}:${PATH}" CRM_CI_ONLY=matcher "${repo}/scripts/ci-check.sh" smoke >/dev/null 2>&1 \
   && grep -q '^gitleaks detect ' "${log}"; then
  pass "smoke scans for secrets"
else
  fail "smoke did not scan for secrets: $(cat "${log}")"
fi
bare="${base}/bare"
mkdir -p "${bare}"
for tool in "${stubs}"/*; do
  [[ "${tool}" == */gitleaks ]] || ln -s "${tool}" "${bare}/"
done
if PATH="${bare}:/usr/bin:/bin" CRM_CI_ONLY=matcher "${repo}/scripts/ci-check.sh" smoke >/dev/null 2>&1; then
  fail "smoke without gitleaks passes"
else
  pass "smoke without gitleaks fails"
fi

# 8. The mobile slices fetch Lily themselves, so a fresh checkout such as the pre-push gate's can run them (CRM-T423)
cat >"${repo}/scripts/fetch-lily.sh" <<STUB
#!/usr/bin/env bash
echo fetch-lily >>"${log}"
STUB
cat >"${repo}/contact-relationship-management-mobile-app-with-kotlin/gradlew" <<STUB
#!/usr/bin/env bash
echo "gradlew \$*" >>"${log}"
STUB
chmod +x "${repo}/scripts/fetch-lily.sh" "${repo}/contact-relationship-management-mobile-app-with-kotlin/gradlew"
for tool in java swift xcodebuild; do
  printf '#!/usr/bin/env bash\necho "%s $*" >>"%s"\n' "${tool}" "${log}" >"${stubs}/${tool}"
  chmod +x "${stubs}/${tool}"
done
mkdir -p "${base}/sdk"
: >"${log}"
if PATH="${stubs}:${PATH}" CRM_CI_ONLY="swift kotlin" ANDROID_HOME="${base}/sdk" \
   "${repo}/scripts/ci-check.sh" smoke >/dev/null 2>&1 \
   && [[ "$(grep -c '^fetch-lily$' "${log}")" == 2 ]] \
   && grep -q '^swift test' "${log}" && grep -q '^gradlew .*:core:test' "${log}"; then
  pass "smoke fetches Lily for the mobile slices"
else
  fail "smoke did not fetch Lily and test both apps: $(cat "${log}")"
fi

# 9. A missed matcher mutant does not stop the domain rules' mutants, and the stage still fails (CRM-T423)
domain="${repo}/contact-relationship-management-service-with-rust/contact-relationship-management-domain"
mkdir -p "${domain}"
cat >"${stubs}/cargo" <<STUB
#!/usr/bin/env bash
echo "\$(basename "\${PWD}") \$*" >>"${log}"
case "\${PWD}" in *matcher*) exit "\${MATCHER_EXIT}" ;; *) exit "\${DOMAIN_EXIT}" ;; esac
STUB
for codes in "2 0 2" "0 3 3" "4 2 4" "2 4 4" "0 0 0"; do
  read -r matcher_exit domain_exit want <<<"${codes}"
  : >"${log}"
  got=0
  MATCHER_EXIT="${matcher_exit}" DOMAIN_EXIT="${domain_exit}" PATH="${stubs}:${PATH}" \
    "${repo}/scripts/ci-check.sh" mutants >/dev/null 2>&1 || got=$?
  if [[ "${got}" == "${want}" ]] && grep -q '^contact-relationship-management-domain mutants' "${log}"; then
    pass "mutants: matcher ${matcher_exit}, domain ${domain_exit} exits ${want} with both run"
  else
    fail "mutants: matcher ${matcher_exit}, domain ${domain_exit} exited ${got}, want ${want}: $(cat "${log}")"
  fi
done

# A base that cannot be read, as after a force-push, is not a change that needs no testing (CRM-T573).
for base_rev in 0123456789abcdef0123456789abcdef01234567 0000000000000000000000000000000000000000 nonexistent-rev; do
  : >"${log}"
  got=0
  MATCHER_EXIT=0 DOMAIN_EXIT=0 PATH="${stubs}:${PATH}" CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_BASE="${base_rev}" \
    "${repo}/scripts/ci-check.sh" mutants-diff >/dev/null 2>&1 || got=$?
  if [[ "${got}" == 2 ]]; then
    pass "mutants-diff fails on the base ${base_rev:0:12}, which it cannot compare with"
  else
    fail "mutants-diff exited ${got} on the base ${base_rev:0:12}, want 2"
  fi
done

# 10. need_nextest strips kache test-runner from CARGO_TARGET_*_RUNNER while keeping custom runners
mkdir -p "${repo}/contact-relationship-management-service-with-rust" "${repo}/contact-relationship-management-matcher-with-rust"
: >"${repo}/contact-relationship-management-service-with-rust/Cargo.lock"
cat >"${stubs}/cargo-nextest" <<'STUB'
#!/usr/bin/env bash
exit 0
STUB
chmod +x "${stubs}/cargo-nextest"
cat >"${stubs}/cargo" <<STUB
#!/usr/bin/env bash
printf '%s | RUNNER=%s\n' "\$*" "\${CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER:-}" >>"${log}"
STUB
chmod +x "${stubs}/cargo"
: >"${log}"
if PATH="${stubs}:${PATH}" CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER="kache test-runner" \
   "${repo}/scripts/ci-check.sh" test >/dev/null 2>&1 \
   && grep -q '^nextest run .* | RUNNER=$' "${log}"; then
  pass "test clears kache CARGO_TARGET_*_RUNNER before invoking nextest"
else
  fail "test did not clear kache CARGO_TARGET_*_RUNNER: $(cat "${log}")"
fi
: >"${log}"
if PATH="${stubs}:${PATH}" CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER="custom-runner" \
   "${repo}/scripts/ci-check.sh" test >/dev/null 2>&1 \
   && grep -q '^nextest run .* | RUNNER=custom-runner$' "${log}"; then
  pass "test preserves non-kache CARGO_TARGET_*_RUNNER"
else
  fail "test did not preserve custom CARGO_TARGET_*_RUNNER: $(cat "${log}")"
fi

if ((failures > 0)); then
  echo "test-ci-check-smoke: ${failures} failed" >&2
  exit 1
fi
echo "test-ci-check-smoke: all passed"
