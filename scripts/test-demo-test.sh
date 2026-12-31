#!/usr/bin/env bash
# Tests for bin/test-demo and `make run-demo` with stand-ins for the programs they start (CRM-T423).
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
base="$(mktemp -d)"
trap 'rm -rf "${base}"' EXIT
failures=0

pass() { echo "ok - $1"; }
fail() {
  echo "not ok - $1" >&2
  failures=$((failures + 1))
}

service=contact-relationship-management-service-with-rust
ui=contact-relationship-management-ui-with-svelte
mkdir -p "${base}/stubs" "${base}/repo/bin" "${base}/repo/${service}/target/release" "${base}/repo/${ui}"
cp "${here}/bin/test-demo" "${base}/repo/bin/"
cp "${here}/Makefile" "${base}/repo/"
echo '{}' >"${base}/repo/${ui}/package.json"
cd "${base}/repo"

stub() { printf '#!/usr/bin/env bash\n%s\n' "$2" >"$1"; chmod +x "$1"; }
# The service and the UI stay up until the demo test stops them; "listening" is a file curl reads.
listening="${base}/listening"
mkdir "${listening}"
export LISTENING="${listening}"
stub "${service}/target/release/contact-relationship-management" 'case "$1 ${2:-}" in
  "db migrate") [[ -z "${MIGRATE_FAILS:-}" ]] || exit 1 ;;
  "task seed") [[ -z "${SEED_FAILS:-}" ]] || exit 1 ;;
  start*) [[ -z "${SERVICE_DIES:-}" ]] || exit 1; : >"${LISTENING}/service"; exec /bin/sleep 5 ;;
esac'
stub "${base}/stubs/cargo" 'exit 0'
stub "${base}/stubs/sleep" 'exec /bin/sleep 0.2'
stub "${base}/stubs/pnpm" '[[ "$1" != "${PNPM_FAILS:-}" ]] || exit 1
[[ "$1" == dev ]] || exit 0
[[ -z "${UI_DOWN:-}" ]] || exit 1
: >"${LISTENING}/ui"
exec /bin/sleep 5'
# shellcheck disable=SC2016 # expanded by the stub
stub "${base}/stubs/curl" 'case "$*" in
  *:5173*) if [[ -e "${LISTENING}/ui" || -n "${UI_TAKEN:-}" ]]; then code=200; else code=000; fi ;;
  *) if [[ -e "${LISTENING}/service" || -n "${SERVICE_TAKEN:-}" ]]; then code=200; else code=000; fi ;;
esac
case "$*" in *http_code*) printf %s "${code}" ;; *) echo CRM ;; esac'
export PATH="${base}/stubs:${PATH}"

run() { rm -f "${listening:?}"/*; bin/test-demo 2>&1; }
if out="$(run)" && grep -q 'All tests passed' <<<"${out}"; then pass "the demo test passes when both start"; else fail "the demo test passes when both start: ${out}"; fi
for how in UI_DOWN=1 PNPM_FAILS=install no-package; do
  [[ "${how}" == no-package ]] && rm "${ui}/package.json"
  if out="$(export "${how/no-package/NONE=1}"; run)" || grep -q 'All tests passed' <<<"${out}"; then
    fail "a UI that does not start fails the demo test (${how})"
  else
    pass "a UI that does not start fails the demo test (${how})"
  fi
done

echo '{}' >"${ui}/package.json"
for how in MIGRATE_FAILS SEED_FAILS SERVICE_DIES SERVICE_TAKEN UI_TAKEN; do
  if out="$(export "${how}=1"; run)" || grep -q 'All tests passed' <<<"${out}"; then
    fail "the demo test passes with ${how}"
  else
    pass "the demo test fails with ${how}"
  fi
done

# The service's target does not return while the service runs, so the UI has to start beside it.
marker="${base}/ui-started"
printf 'demo:\n\t@for i in 1 2 3 4 5 6 7 8 9 10; do [ -e "%s" ] && exit 0; /bin/sleep 0.5; done; exit 1\n' "${marker}" >"${service}/Makefile"
printf 'demo:\n\t@touch "%s"\n' "${marker}" >"${ui}/Makefile"
if make run-demo >/dev/null 2>&1; then
  pass "make run-demo starts the UI while the service runs"
else
  fail "make run-demo starts the UI while the service runs"
fi

((failures == 0)) || { echo "test-demo-test: ${failures} failed" >&2; exit 1; }
echo "test-demo-test: all passed"
