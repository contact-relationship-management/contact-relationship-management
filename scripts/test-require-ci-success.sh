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

# The Swift app has its own workflow, which a release waits for too (CRM-T574).
app=contact-relationship-management-mobile-app-with-swift
repo="${base}/repo"
mkdir -p "${repo}/scripts" "${repo}/${app}"
cp scripts/require-swift-success.sh "${repo}/scripts/" 2>/dev/null || true
(
  unset "${!GIT_@}"
  cd "${repo}"
  git init -q -b main
  git config user.name test
  git config user.email test@example.invalid
  commit() { git add -A . && git commit -qm "$1" && git rev-parse HEAD >"${base}/sha-$1"; }
  echo one >"${app}/App.swift"
  commit old
  echo two >"${app}/App.swift"
  commit changed
  echo doc >README.md
  commit tagged
  echo more >>README.md
  commit later
)
old="$(cat "${base}/sha-old")" changed="$(cat "${base}/sha-changed")"
tagged="$(cat "${base}/sha-tagged")" later="$(cat "${base}/sha-later")"
swift() {
  local label="$1" want="$2" got=0
  shift 2
  printf '%s\n' "$@" >"${base}/answers"
  # One answer is one whole list of runs, newest first, with ";" between them.
  : >"${base}/calls"
  (unset "${!GIT_@}"; PATH="${base}/swift-gh:${PATH}" REQUIRE_CI_INTERVAL=0 "${repo}/scripts/require-swift-success.sh" "${tagged}") \
    >/dev/null 2>&1 || got=$?
  if [[ "${got}" == "${want}" ]]; then pass "${label}"; else fail "${label} (exit ${got}, want ${want})"; fi
}
mkdir "${base}/swift-gh"
sed 's/^echo "\${answer}"$/tr ";" "\\n" <<<"${answer}"/' "${base}/gh" >"${base}/swift-gh/gh"
chmod +x "${base}/swift-gh/gh"

swift "a passing Swift run of the app's last change releases it" 0 "${changed} completed success ${url}"
grep -q -- '--workflow codeql-swift.yml --branch main' "${base}/calls" \
  && pass "it asks for the Swift runs on main" || fail "it asks for the Swift runs on main: $(cat "${base}/calls")"
swift "a run on a later commit with the same app counts" 0 "${later} completed success ${url}"
swift "a failed Swift run is refused" 1 "${changed} completed failure ${url}"
swift "a newer failure outranks an older pass" 1 "${later} completed cancelled ${url};${changed} completed success ${url}"
swift "a pass of an older app is refused" 1 "${old} completed success ${url}"
swift "a run of an older app does not hide the right one" 0 "${old} completed failure ${url};${tagged} completed success ${url}"
swift "a run still going is waited for" 0 "${changed} in_progress none ${url}" "${changed} completed success ${url}"
swift "an app with no Swift run is refused" 1 ""

# The paths that decide which runs count are the ones that start the workflow.
listed="$(awk '/^  push:/ { on = 1; next } on && /^  [a-z]/ { exit } on && /^      - / { sub(/^      - /, ""); sub(/\/\*\*$/, ""); print }' .github/workflows/codeql-swift.yml)"
checked="$(sed -n '/^paths=(/,/^)/p' scripts/require-swift-success.sh 2>/dev/null | sed '1d;$d' | tr -d ' ')"
if [[ -n "${listed}" && "${listed}" == "${checked}" ]]; then
  pass "the release checks the paths the Swift workflow runs on"
else
  fail "the release checks other paths than the Swift workflow runs on"
fi
if grep -q 'scripts/require-swift-success.sh' <<<"$(job ci-passed)" && grep -q 'fetch-depth: 0' <<<"$(job ci-passed)"; then
  pass "the release waits for the Swift run, with the history it needs"
else
  fail "the release does not wait for the Swift run"
fi

((failures == 0)) || { echo "test-require-ci-success: ${failures} failed" >&2; exit 1; }
echo "test-require-ci-success: all passed"
