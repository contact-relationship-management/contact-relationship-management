#!/usr/bin/env bash
# Tests for scripts/nightly.sh in a throwaway repository: what its page says of mutants, images and skips (CRM-T423).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck disable=SC2046 # one variable name per word
unset $(git rev-parse --local-env-vars) 2>/dev/null || true

base="$(mktemp -d)"
trap 'rm -rf "${base}"' EXIT
export CALLS="${base}/calls.log" BUSY="${base}/busy"
: >"${CALLS}"
failures=0

pass() { echo "ok - $1"; }
fail() {
  echo "not ok - $1" >&2
  failures=$((failures + 1))
}

mkdir "${base}/stubs"
cat >"${base}/stubs/podman" <<'STUB'
#!/usr/bin/env bash
echo "podman $*" >>"${CALLS}"
[[ "$1" != info || ! -e "${BUSY}.no-info" ]] || exit 1
[[ "$1" != build || ! -e "${BUSY}.no-build" ]]
STUB
chmod +x "${base}/stubs/podman"
export PATH="${base}/stubs:${PATH}"

git init -q --bare "${base}/remote.git"
git init -q -b main "${base}/clone"
cd "${base}/clone"
git config user.name test
git config user.email test@example.invalid
git remote add origin ../remote.git
mkdir scripts
cp "${here}/nightly.sh" scripts/
cat >scripts/machine-idle.sh <<'STUB'
#!/usr/bin/env bash
[[ ! -e "${BUSY}" ]] || { echo "busy"; exit 1; }
STUB
cat >scripts/ci-check.sh <<'STUB'
#!/usr/bin/env bash
[[ "$1" != secrets || ! -e "${BUSY}.fail" ]] || exit 1
[[ "$1" == mutants ]] || exit 0
matcher=contact-relationship-management-matcher-with-rust/mutants-out/mutants.out
domain=contact-relationship-management-service-with-rust/contact-relationship-management-domain/mutants-out/mutants.out
mkdir -p "${matcher}" "${domain}"
echo "matcher missed" >"${matcher}/missed.txt"
echo "matcher timeout" >"${matcher}/timeout.txt"
printf 'domain missed 1\ndomain missed 2\n' >"${domain}/missed.txt"
: >"${domain}/timeout.txt"
echo "domain caught" >"${domain}/caught.txt"
echo "matcher unviable" >"${matcher}/unviable.txt"
exit 2
STUB
for smoke in image-smoke ui-image-smoke; do
  printf '#!/usr/bin/env bash\necho "%s $*" >>"${CALLS}"\n' "${smoke}" >"scripts/${smoke}.sh"
done
chmod +x scripts/*.sh
for project in contact-relationship-management-service-with-rust contact-relationship-management-ui-with-svelte; do
  mkdir "${project}"
  echo "FROM scratch" >"${project}/Containerfile"
done
git add .
git commit -qm one
git push -q origin main
logs=.git/ci-nightly-logs

scripts/nightly.sh nightly >/dev/null 2>&1 || true
if grep -q 'ran, 3 missed, 1 timed out, 1 caught, 1 unviable' .git/ci-nightly-last-run.md; then
  pass "missed and timed-out mutants of both crates are counted"
else
  fail "missed and timed-out mutants of both crates are counted: $(cat .git/ci-nightly-last-run.md)"
fi
if grep -q 'matcher missed' "${logs}/nightly-mutants-missed.txt" && grep -q 'domain missed 2' "${logs}/nightly-mutants-missed.txt" \
   && grep -q 'matcher timeout' "${logs}/nightly-mutants-timeout.txt"; then
  pass "the missed and timed-out mutants are kept by name"
else
  fail "the missed and timed-out mutants are kept by name"
fi

: >"${CALLS}"
scripts/nightly.sh weekly >/dev/null 2>&1 || true
for each in "service image-smoke" "ui ui-image-smoke"; do
  read -r name smoke <<<"${each}"
  image="$(sed -n "s/^${smoke} //p" "${CALLS}")"
  if [[ -n "${image}" ]] && grep -q -- "^podman build .*${image}.*contact-relationship-management-${name}-with" "${CALLS}"; then
    pass "the weekly job smokes the ${name} image it built from the checkout"
  else
    fail "the weekly job did not build and smoke the ${name} image: $(cat "${CALLS}")"
  fi
done

echo 0 >"${logs}/weekly-ran"
touch "${BUSY}.no-info"
if scripts/nightly.sh weekly >/dev/null 2>&1 || [[ "$(cat "${logs}/weekly-ran")" != 0 ]] || ! grep -q OVERDUE .git/ci-weekly-last-run.md; then
  fail "missing Podman hid an overdue run"
else
  pass "missing Podman preserves the overdue run"
fi
rm "${BUSY}.no-info"
: >"${CALLS}"
if CONTACT_RELATIONSHIP_MANAGEMENT_NIGHTLY_REF=missing-revision scripts/nightly.sh weekly >/dev/null 2>&1 || grep -q 'podman build' "${CALLS}"; then
  fail "a missing revision ran the previous checkout"
else
  pass "a missing revision stops the run"
fi
touch "${BUSY}.no-build"
: >"${CALLS}"
if scripts/nightly.sh weekly >/dev/null 2>&1; then
  fail "an image that does not build fails the weekly job"
elif grep -q '^image-smoke' "${CALLS}"; then
  fail "an image that does not build is not smoked"
else
  pass "an image that does not build fails the weekly job"
fi
rm "${BUSY}.no-build"
scripts/nightly.sh weekly >/dev/null 2>&1 || fail "a weekly run passes once the image builds again"

touch "${BUSY}"
if scripts/nightly.sh weekly >/dev/null 2>&1 && ! grep -q OVERDUE .git/ci-weekly-last-run.md; then
  pass "a skip soon after a run is not a failure"
else
  fail "a skip soon after a run is not a failure: $(cat .git/ci-weekly-last-run.md)"
fi
echo 0 >"${logs}/weekly-ran"
if scripts/nightly.sh weekly >/dev/null 2>&1; then
  fail "a job that has not run for weeks is a failure"
elif grep -q OVERDUE .git/ci-weekly-last-run.md; then
  pass "a job that has not run for weeks is a failure, and the page says so"
else
  fail "the page does not say the job is overdue: $(cat .git/ci-weekly-last-run.md)"
fi

# A skip after a failed run does not take the failure off the page, or turn it into a pass.
rm "${BUSY}"
touch "${BUSY}.fail"
scripts/nightly.sh nightly >/dev/null 2>&1 && fail "a failed stage fails the nightly job"
rm "${BUSY}.fail"
touch "${BUSY}"
for skip in first second; do
  if scripts/nightly.sh nightly >/dev/null 2>&1; then
    fail "the ${skip} skip after a failed run exits 0"
  elif grep -q 'skipped, nothing ran' .git/ci-nightly-last-run.md && grep -q 'secrets | FAILED' .git/ci-nightly-last-run.md \
    && [[ "$(grep -c 'secrets | FAILED' .git/ci-nightly-last-run.md)" == 1 ]]; then
    pass "the ${skip} skip after a failed run keeps the failure on the page and exits nonzero"
  else
    fail "the ${skip} skip lost the failure: $(cat .git/ci-nightly-last-run.md)"
  fi
done
rm "${BUSY}"
scripts/nightly.sh nightly >/dev/null 2>&1 || true
touch "${BUSY}"
if scripts/nightly.sh nightly >/dev/null 2>&1 && ! grep -q 'FAILED' .git/ci-nightly-last-run.md; then
  pass "a passing run clears the failure"
else
  fail "a passing run clears the failure: $(cat .git/ci-nightly-last-run.md)"
fi

# With no run on record, the time counts from the first skip.
rm -f "${logs}"/nightly-ran
if scripts/nightly.sh nightly >/dev/null 2>&1; then
  pass "a first skip with no run on record is not yet a failure"
else
  fail "a first skip with no run on record is not yet a failure"
fi
echo 0 >"${logs}/nightly-waiting"
if scripts/nightly.sh nightly >/dev/null 2>&1; then
  fail "a job that only ever skips becomes a failure"
else
  pass "a job that only ever skips becomes a failure"
fi

((failures == 0)) || { echo "test-nightly: ${failures} failed" >&2; exit 1; }
echo "test-nightly: all passed"
