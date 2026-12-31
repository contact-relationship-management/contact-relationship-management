#!/usr/bin/env bash
# Tests for the pre-push gate: real pushes to a throwaway bare repository (CRM-T187). The fixture's
# ci-check.sh fails if a file called FAIL is in the commit, so nothing in the gate is stubbed.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
# Run from inside a hook, git's variables and caller CI overrides would leak into the fixtures.
# shellcheck disable=SC2046 # one variable name per word
unset $(git rev-parse --local-env-vars)
unset CRM_CI_ALLOW_SKIP CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_NO_CACHE CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH

base="$(mktemp -d)"
trap 'rm -rf "${base}"' EXIT
export XDG_CACHE_HOME="${base}/cache"
failures=0

pass() { echo "ok - $1"; }
fail() {
  echo "not ok - $1" >&2
  failures=$((failures + 1))
}
pushes() { if git push -q origin "$@" >/dev/null 2>&1; then return 0; else return 1; fi; }
remote_has() { [[ "$(git rev-parse HEAD)" == "$(git -C ../remote.git rev-parse "$1" 2>/dev/null)" ]]; }

git init -q --bare "${base}/remote.git"
git init -q -b main "${base}/clone"
cd "${base}/clone"
git config user.name test
git config user.email test@example.invalid
git remote add origin ../remote.git
mkdir scripts
cp "${here}/pre-push-gate.sh" "${here}/install-pre-push.sh" scripts/
cat > scripts/ci-check.sh <<'FIXTURE'
#!/usr/bin/env bash
[[ "$1" == pre-push && ! -e FAIL ]]
FIXTURE
chmod +x scripts/*.sh
git add scripts
git commit -qm one

echo '#!/bin/sh' > .git/hooks/pre-push
if scripts/install-pre-push.sh >/dev/null 2>&1; then
  fail "the installer replaces a hook that is not ours"
else
  pass "the installer leaves a hook that is not ours"
fi
rm .git/hooks/pre-push
scripts/install-pre-push.sh >/dev/null
scripts/install-pre-push.sh >/dev/null && pass "the installer can run twice"

if pushes main && remote_has main; then pass "a good commit is pushed"; else fail "a good commit is pushed"; fi

touch FAIL
git commit -q --allow-empty -m two
if pushes main && remote_has main; then
  pass "an uncommitted file does not block a push"
else
  fail "an uncommitted file does not block a push"
fi

git add FAIL
git commit -qm three
rm FAIL
if pushes main || remote_has main; then
  fail "a bad commit is refused even when the working tree is clean of it"
else
  pass "a bad commit is refused even when the working tree is clean of it"
fi
[[ ! -d .git/ci-gate.lock ]] && pass "a refused push releases the lock" || fail "a refused push releases the lock"

if CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH="" git push -q origin main >/dev/null 2>&1; then
  fail "an empty skip variable does not skip"
else
  pass "an empty skip variable does not skip"
fi

if CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH="test reason" git push -q origin main >/dev/null 2>&1 && remote_has main; then
  pass "a skip with a reason pushes"
else
  fail "a skip with a reason pushes"
fi
grep -q "$(git rev-parse HEAD) test reason" .git/ci-gate-skips.log \
  && pass "a skip is recorded with its commit and reason" \
  || fail "a skip is recorded with its commit and reason"

git rm -q FAIL
git commit -qm four
if pushes main && remote_has main; then pass "a fixed commit is pushed"; else fail "a fixed commit is pushed"; fi

git checkout -q --orphan old
git rm -rqf scripts
echo page > index.html
git add index.html
git commit -qm old
if pushes old && remote_has old; then
  pass "a checkout with no gate script pushes"
else
  fail "a checkout with no gate script pushes"
fi

# As `git subtree push` does: from a full checkout, a commit whose tree has only the site.
site="$(git rev-parse HEAD)"
git checkout -q main
if pushes "${site}:refs/heads/site" && [[ "${site}" == "$(git -C ../remote.git rev-parse site)" ]]; then
  pass "a commit with no ci-check.sh is not gated"
else
  fail "a commit with no ci-check.sh is not gated"
fi

if pushes --delete site; then pass "deleting a branch is not gated"; else fail "deleting a branch is not gated"; fi


# 4-mirror deduplication, delta runs, mode invalidation, and failure non-stamping (CRM-T418).
for m in m1 m2 m3 m4; do
  git init -q --bare "${base}/${m}.git"
done
git init -q -b main "${base}/mirror-clone"
cd "${base}/mirror-clone"
git config user.name test
git config user.email test@example.invalid
for m in m1 m2 m3 m4; do
  git remote add "${m}" "../${m}.git"
done
mkdir -p scripts contact-relationship-management-matcher-with-rust/src contact-relationship-management-ui-with-svelte/src
cp "${here}/pre-push-gate.sh" "${here}/install-pre-push.sh" "${here}/ci-changes.sh" scripts/
run_log="${base}/mirror-runs.log"
cat > scripts/ci-check.sh <<FIXTURE
#!/usr/bin/env bash
printf '%s %s\n' "\${CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE:-smoke}" "\${CRM_CI_ONLY:-all}" >>"${run_log}"
[[ "\$1" == pre-push && ! -e FAIL ]]
FIXTURE
chmod +x scripts/*.sh
echo "pub fn a() {}" > contact-relationship-management-matcher-with-rust/src/lib.rs
echo "body {}" > contact-relationship-management-ui-with-svelte/src/app.css
git add .
git commit -qm c0
scripts/install-pre-push.sh >/dev/null

# Seed all 4 mirrors at c0
CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH="seed" git push -q m1 main >/dev/null 2>&1
CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH="seed" git push -q m2 main >/dev/null 2>&1
CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH="seed" git push -q m3 main >/dev/null 2>&1
CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH="seed" git push -q m4 main >/dev/null 2>&1

# c1 changes matcher; push to m1 and m2 only (m3 and m4 stay behind at c0)
echo "pub fn b() {}" > contact-relationship-management-matcher-with-rust/src/lib.rs
git add contact-relationship-management-matcher-with-rust/src/lib.rs
git commit -qm c1
: >"${run_log}"
for m in m1 m2; do
  git push -q "${m}" main >/dev/null 2>&1
done
c1_runs="$(wc -l <"${run_log}" | tr -d ' ')"
if [[ "${c1_runs}" == "1" ]] && grep -q '^smoke matcher docs$' "${run_log}"; then
  pass "2-mirror push of matcher commit runs ci-check once for matcher docs"
else
  fail "2-mirror push of matcher commit ran ${c1_runs} time(s): $(cat "${run_log}")"
fi

# c2 changes UI; push to m1 and m2 (runs once for ui docs), then m3 (delta matcher only), then m4 (skipped via union stamp)
echo "body { color: black; }" > contact-relationship-management-ui-with-svelte/src/app.css
git add contact-relationship-management-ui-with-svelte/src/app.css
git commit -qm c2
: >"${run_log}"
for m in m1 m2; do
  git push -q "${m}" main >/dev/null 2>&1
done
c2_runs="$(wc -l <"${run_log}" | tr -d ' ')"
if [[ "${c2_runs}" == "1" ]] && grep -q '^smoke ui docs$' "${run_log}"; then
  pass "mirror pushes reuse stamp for ui docs without re-running"
else
  fail "mirror pushes for c2 ran ${c2_runs} time(s): $(cat "${run_log}")"
fi

: >"${run_log}"
git push -q m3 main >/dev/null 2>&1
if [[ "$(wc -l <"${run_log}" | tr -d ' ')" == "1" ]] && grep -q '^smoke matcher$' "${run_log}"; then
  pass "behind mirror m3 runs only missing delta slice (matcher)"
else
  fail "behind mirror m3 did not run delta slice: $(cat "${run_log}")"
fi

: >"${run_log}"
git push -q m4 main >/dev/null 2>&1
if [[ "$(wc -l <"${run_log}" | tr -d ' ')" == "0" ]]; then
  pass "behind mirror m4 skips after union stamp covers matcher ui docs"
else
  fail "behind mirror m4 re-ran: $(cat "${run_log}")"
fi

# A rename checks the slice the file left as well as the one it joined (CRM-T423)
seq 1 40 > contact-relationship-management-matcher-with-rust/src/moved.txt
git add contact-relationship-management-matcher-with-rust/src/moved.txt
git commit -qm add-file
git push -q m1 main >/dev/null 2>&1
git mv contact-relationship-management-matcher-with-rust/src/moved.txt contact-relationship-management-ui-with-svelte/src/moved.txt
git commit -qm move-file
: >"${run_log}"
git push -q m1 main >/dev/null 2>&1
git push -q m1 HEAD:refs/heads/new-branch >/dev/null 2>&1
if grep -q '^smoke matcher ui docs$' "${run_log}"; then
  pass "a rename across projects checks both"
else
  fail "a rename across projects checked only: $(cat "${run_log}")"
fi

# Mode change invalidates cache
: >"${run_log}"
CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE=full git push -q m1 HEAD:refs/heads/mode-check >/dev/null 2>&1
if [[ "$(wc -l <"${run_log}" | tr -d ' ')" == "1" ]] && grep -q '^full all$' "${run_log}"; then
  pass "changing PRE_PUSH_MODE to full invalidates smoke stamp"
else
  fail "changing PRE_PUSH_MODE to full did not run: $(cat "${run_log}")"
fi

# NO_CACHE=1 bypasses stamp
: >"${run_log}"
CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_NO_CACHE=1 git push -q m1 HEAD:refs/heads/nocache-check >/dev/null 2>&1
if [[ "$(wc -l <"${run_log}" | tr -d ' ')" == "1" ]]; then
  pass "PRE_PUSH_NO_CACHE=1 bypasses stamp"
else
  fail "PRE_PUSH_NO_CACHE=1 did not bypass stamp"
fi

# An unknown base must cover mobile. A skipped SDK check cannot certify the next push.
: >"${run_log}"
git commit --allow-empty -qm unknown-base
ref_line="refs/heads/main $(git rev-parse HEAD) refs/heads/main ffffffffffffffffffffffffffffffffffffffff"
echo "${ref_line}" | CRM_CI_ALLOW_SKIP=1 scripts/pre-push-gate.sh
echo "${ref_line}" | scripts/pre-push-gate.sh
if [[ "$(grep -c '^smoke .*swift kotlin$' "${run_log}")" == 2 ]]; then
  pass "all smoke slices run after an uncached optional check"
else
  fail "missing mobile coverage or cached optional check: $(cat "${run_log}")"
fi

# Every way past the gate is recorded with the commit (CRM-T571).
skips=.git/ci-gate-skips.log
git commit --allow-empty -qm mode-off
CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE=off git push -q m1 HEAD:refs/heads/off-check >/dev/null 2>&1
if grep -q "$(git rev-parse HEAD) .*MODE=off" "${skips}"; then
  pass "a push with the gate off is recorded"
else
  fail "a push with the gate off left no record: $(cat "${skips}")"
fi
git commit --allow-empty -qm allow-skip
CRM_CI_ALLOW_SKIP=1 git push -q m1 HEAD:refs/heads/allow-skip-check >/dev/null 2>&1
if grep -q "$(git rev-parse HEAD) .*CRM_CI_ALLOW_SKIP=1" "${skips}"; then
  pass "a push that may skip checks is recorded"
else
  fail "a push that may skip checks left no record: $(cat "${skips}")"
fi

# Failed run does NOT stamp
touch FAIL
git add FAIL
git commit -qm c3-fail
: >"${run_log}"
if git push -q m1 main >/dev/null 2>&1; then
  fail "failed commit c3-fail should be refused on m1"
elif git push -q m2 main >/dev/null 2>&1; then
  fail "failed commit c3-fail should be refused on m2"
elif [[ "$(wc -l <"${run_log}" | tr -d ' ')" == "2" ]]; then
  pass "failed run is never stamped and re-runs on next mirror"
else
  fail "failed run stamping behavior unexpected: $(cat "${run_log}")"
fi

((failures == 0)) || exit 1
echo "pre-push gate: all tests passed"
