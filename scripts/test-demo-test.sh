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
stub "${service}/target/release/contact-relationship-management" 'exit 0'
stub "${base}/stubs/cargo" 'exit 0'
stub "${base}/stubs/sleep" 'exit 0'
stub "${base}/stubs/pnpm" '[[ "$1" != "${PNPM_FAILS:-}" ]]'
# shellcheck disable=SC2016 # expanded by the stub
stub "${base}/stubs/curl" 'case "$*" in
  *:5173*) if [[ -n "${UI_DOWN:-}" ]]; then code=000; else code=200; fi ;;
  *) code=200 ;;
esac
case "$*" in *http_code*) printf %s "${code}" ;; *) echo CRM ;; esac'
export PATH="${base}/stubs:${PATH}"

run() { bin/test-demo 2>&1; }
if out="$(run)" && grep -q 'All tests passed' <<<"${out}"; then pass "the demo test passes when both start"; else fail "the demo test passes when both start: ${out}"; fi
for how in UI_DOWN=1 PNPM_FAILS=install no-package; do
  [[ "${how}" == no-package ]] && rm "${ui}/package.json"
  if out="$(export "${how/no-package/NONE=1}"; run)" || grep -q 'All tests passed' <<<"${out}"; then
    fail "a UI that does not start fails the demo test (${how})"
  else
    pass "a UI that does not start fails the demo test (${how})"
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
