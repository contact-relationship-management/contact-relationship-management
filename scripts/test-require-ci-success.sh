#!/usr/bin/env bash
# Tests for scripts/require-ci-success.sh with a stand-in for `gh`, and that the release waits for it (CRM-T423).
set -euo pipefail
cd "$(dirname "$0")/.."

base="$(mktemp -d)"
trap 'rm -rf "${base}"' EXIT
failures=0
sha=0123456789abcdef0123456789abcdef01234567

pass() { echo "ok - $1"; }
fail() {
  echo "not ok - $1" >&2
  failures=$((failures + 1))
}

# Each call prints the next line of the answers file; "ERROR" fails as a refused request does.
cat >"${base}/gh" <<STUB
#!/usr/bin/env bash
echo "\$*" >>"${base}/calls"
answer="\$(head -1 "${base}/answers")"
[[ "\$(wc -l <"${base}/answers")" -gt 1 ]] && sed -i.bak 1d "${base}/answers"
[[ "\${answer}" == ERROR ]] && exit 1
echo "\${answer}"
STUB
chmod +x "${base}/gh"

check() {
  local label="$1" want="$2" got=0
  shift 2
  printf '%s\n' "$@" >"${base}/answers"
  : >"${base}/calls"
  PATH="${base}:${PATH}" REQUIRE_CI_INTERVAL=0 scripts/require-ci-success.sh "${sha}" >/dev/null 2>&1 || got=$?
  if [[ "${got}" == "${want}" ]]; then pass "${label}"; else fail "${label} (exit ${got}, want ${want})"; fi
}

url=https://example.invalid/run/1
check "a commit CI passed is released" 0 "completed success ${url}"
grep -q -- "--commit ${sha}" "${base}/calls" && grep -q -- '--branch main' "${base}/calls" \
  && pass "it asks for that commit's run on main" || fail "it asks for that commit's run on main: $(cat "${base}/calls")"
check "a commit CI failed is refused" 1 "completed failure ${url}"
check "a cancelled run is refused" 1 "completed cancelled ${url}"
check "a run still going is waited for" 0 "queued none ${url}" "in_progress none ${url}" "completed success ${url}"
check "a run that then fails is refused" 1 "in_progress none ${url}" "completed failure ${url}"
check "a run that has not started yet is waited for" 0 "" "" "completed success ${url}"
check "a commit with no run is refused" 1 ""
check "one unanswered question is asked again" 0 ERROR "completed success ${url}"
check "a run that never ends is refused" 1 "in_progress none ${url}"
if PATH="${base}:${PATH}" scripts/require-ci-success.sh main >/dev/null 2>&1; then
  fail "a name that is not a commit SHA is refused"
else
  pass "a name that is not a commit SHA is refused"
fi

# Nothing is built or pushed before that job has passed.
job() { awk -v job="  $1:" '$0 == job { on = 1; next } on && /^  [a-z]/ { exit } on' .github/workflows/release.yml; }
if grep -q 'scripts/require-ci-success.sh' <<<"$(job ci-passed)" && grep -Eq '^    needs: ci-passed$' <<<"$(job images)"; then
  pass "the release builds no image before CI has passed"
else
  fail "the release builds no image before CI has passed"
fi

((failures == 0)) || { echo "test-require-ci-success: ${failures} failed" >&2; exit 1; }
echo "test-require-ci-success: all passed"
