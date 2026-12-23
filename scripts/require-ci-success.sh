#!/usr/bin/env bash
# Wait for the CI workflow's run on a commit of `main`, and fail unless it succeeded (CRM-T423).
#   scripts/require-ci-success.sh <40-character commit SHA>
# The release workflow runs it before it builds, so a tag cannot publish what CI has not passed. It
# fails closed: no run, a run that was cancelled or failed, or one that does not end in time.
# Needs `gh` with GH_TOKEN and GH_REPO set, and `actions: read`.
set -euo pipefail

sha="${1:?usage: $0 <commit SHA>}"
if [[ ! "${sha}" =~ ^[0-9a-f]{40}$ ]]; then
  echo "require-ci-success: not a commit SHA: ${sha}" >&2
  exit 2
fi
interval="${REQUIRE_CI_INTERVAL:-30}" # seconds between questions
polls=300                             # two and a half hours; the longest CI job may take two
unseen_most=10                        # questions with no run, or no answer, before giving up

unseen=0
for ((i = 0; i < polls; i++)); do
  # Only a push to main counts: a pull request's run may have tested another merge.
  run="$(gh run list --workflow ci.yml --branch main --event push --commit "${sha}" --limit 1 \
    --json status,conclusion,url \
    --jq '.[] | [.status, (if .conclusion == "" then "none" else .conclusion end), .url] | join(" ")')" || run=""
  read -r status conclusion url <<<"${run}"
  if [[ -z "${status}" ]]; then
    unseen=$((unseen + 1))
    if ((unseen >= unseen_most)); then
      echo "require-ci-success: no CI run on main for ${sha}; push the commit to main before tagging it" >&2
      exit 1
    fi
  elif [[ "${status}" == completed ]]; then
    echo "require-ci-success: CI ${conclusion} for ${sha}: ${url}"
    [[ "${conclusion}" == success ]] && exit 0
    exit 1
  fi
  sleep "${interval}"
done
echo "require-ci-success: CI had not finished for ${sha} in time" >&2
exit 1
