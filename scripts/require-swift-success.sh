#!/usr/bin/env bash
# Fail unless the latest Swift run for the app as it is in a commit succeeded (CRM-T574).
#   scripts/require-swift-success.sh <40-character commit SHA>
# The Swift app's only hosted build and test is codeql-swift.yml, which runs when the app changes, weekly
# and on request, so the commit being released often has no run of its own. A run counts when the app's
# paths are the same in the commit it built as in the commit asked about. The release workflow runs this
# beside scripts/require-ci-success.sh, and it fails closed in the same way.
# Needs a checkout with the history of `main`, `gh` with GH_TOKEN and GH_REPO set, and `actions: read`.
set -euo pipefail

sha="${1:?usage: $0 <commit SHA>}"
if [[ ! "${sha}" =~ ^[0-9a-f]{40}$ ]]; then
  echo "require-swift-success: not a commit SHA: ${sha}" >&2
  exit 2
fi
cd "$(dirname "$0")/.."
git cat-file -e "${sha}^{commit}" || {
  echo "require-swift-success: ${sha} is not in this checkout" >&2
  exit 2
}
# The paths under `push:` in .github/workflows/codeql-swift.yml; a test holds the two lists equal.
paths=(
  contact-relationship-management-mobile-app-with-swift
  lily-design-system.lock
  scripts/fetch-lily.sh
  .github/workflows/codeql-swift.yml
  .github/codeql/codeql-config.yml
)
interval="${REQUIRE_CI_INTERVAL:-30}" # seconds between questions
polls=300
unseen_most=10 # questions with no run, or no answer, before giving up

unseen=0
for ((i = 0; i < polls; i++)); do
  # Newest first: the push, weekly and requested runs on main.
  runs="$(gh run list --workflow codeql-swift.yml --branch main --limit 100 \
    --json headSha,status,conclusion,url \
    --jq '.[] | [.headSha, .status, (if .conclusion == "" then "none" else .conclusion end), .url] | join(" ")')" || runs=""
  status="" conclusion="" url=""
  while read -r head state outcome link; do
    [[ -n "${head}" ]] || continue
    git cat-file -e "${head}^{commit}" 2>/dev/null || continue
    git diff --quiet "${head}" "${sha}" -- "${paths[@]}" || continue
    status="${state}" conclusion="${outcome}" url="${link}"
    break
  done <<<"${runs}"
  if [[ -z "${status}" ]]; then
    unseen=$((unseen + 1))
    if ((unseen >= unseen_most)); then
      echo "require-swift-success: no Swift run on main built the app as it is in ${sha}; start one with" >&2
      echo "'gh workflow run codeql-swift.yml --ref main' and release again once it has passed" >&2
      exit 1
    fi
  elif [[ "${status}" == completed ]]; then
    echo "require-swift-success: Swift run ${conclusion} for the app in ${sha}: ${url}"
    [[ "${conclusion}" == success ]] && exit 0
    exit 1
  fi
  sleep "${interval}"
done
echo "require-swift-success: the Swift run for ${sha} had not finished in time" >&2
exit 1
