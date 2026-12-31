#!/usr/bin/env bash
# The pre-push gate (CRM-T187, CRM-T418): `scripts/ci-check.sh pre-push` on the commit being pushed.
# Run by the hook that scripts/install-pre-push.sh installs; git passes the refs on stdin.
#
# It checks the commit, not the working tree, so uncommitted work neither blocks a push nor passes
# for what was pushed. The checkout lives outside `.git/` (so Vite/Vitest can load Svelte tests)
# and keeps its build output and node_modules.
#
#   CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE=smoke|full|off   default: smoke
#   CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_NO_CACHE=1            bypass <git dir>/ci-gate.stamp
#   CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH="why" git push   skip it; the reason goes in <git dir>/ci-gate-skips.log
# Mode off and CRM_CI_ALLOW_SKIP=1 go in the same log.
set -euo pipefail

common="$(cd "$(git rev-parse --git-common-dir)" && pwd)"
repo_key="$(printf '%s' "${common}" | shasum -a 256 2>/dev/null | awk '{print substr($1,1,12)}' || printf '%s' "${common}" | cksum | awk '{print $1}')"
checkout="${CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_WORKTREE:-${XDG_CACHE_HOME:-${HOME}/.cache}/crm-ci-gate/${repo_key}}"
lock="${common}/ci-gate.lock"
stamp="${common}/ci-gate.stamp"
none=0000000000000000000000000000000000000000

commits=()
remotes=()
while read -r _ local_sha _ remote_sha; do
  [[ -z "${local_sha}" || "${local_sha}" == "${none}" ]] && continue
  # A branch deleted above; here, a tree with no gate: `make publish-github-pages` pushes only the site.
  git cat-file -e "${local_sha}:scripts/ci-check.sh" 2>/dev/null || continue
  commits+=("${local_sha}")
  remotes+=("${remote_sha:-${none}}")
done

((${#commits[@]} > 0)) || exit 0

# Every way past a check is recorded, with each commit and why (CRM-T571).
record_bypass() {
  local commit
  for commit in "${commits[@]}"; do
    printf '%s %s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "${commit}" "$1" >> "${common}/ci-gate-skips.log"
  done
}

if [[ -n "${CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH:-}" ]]; then
  record_bypass "${CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH}"
  echo "pre-push gate skipped: ${CONTACT_RELATIONSHIP_MANAGEMENT_SKIP_PRE_PUSH}" >&2
  exit 0
fi

mode="${CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE:-smoke}"
case "${mode}" in
  off)
    record_bypass "CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE=off"
    echo "pre-push gate skipped: CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE=off" >&2
    exit 0
    ;;
  smoke | full | all) ;;
  *)
    echo "pre-push gate: unknown CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE '${mode}' (use smoke, full, or off)" >&2
    exit 2
    ;;
esac

if [[ "${CRM_CI_ALLOW_SKIP:-}" == 1 ]]; then
  record_bypass "CRM_CI_ALLOW_SKIP=1: a check whose tool is missing may be skipped"
fi

if ! mkdir "${lock}" 2>/dev/null; then
  echo "pre-push gate: another push is being checked; if none is, remove ${lock}" >&2
  exit 1
fi
trap 'rmdir "${lock}"' EXIT

# Git sets these for a hook; a command inside the checkout must see its own repository.
# shellcheck disable=SC2046 # one variable name per word
unset $(git rev-parse --local-env-vars)

read_stamp() {
  local target_mode="$1" target_commit="$2"
  [[ "${CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_NO_CACHE:-}" == "1" ]] && return 0
  [[ -f "${stamp}" ]] || return 0
  awk -v m="${target_mode}" -v c="${target_commit}" '
    $1 == m && $2 == c {
      out = ""
      for (i = 3; i <= NF; i++) out = (out == "" ? $i : out " " $i)
      print out
      exit
    }
  ' "${stamp}"
}

write_stamp() {
  local target_mode="$1" target_commit="$2" verified="$3" tmp
  tmp="${stamp}.tmp.$$"
  if [[ -f "${stamp}" ]]; then
    awk -v m="${target_mode}" -v c="${target_commit}" '!($1 == m && $2 == c)' "${stamp}" >"${tmp}"
  else
    : >"${tmp}"
  fi
  printf '%s %s %s\n' "${target_mode}" "${target_commit}" "${verified}" >>"${tmp}"
  mv "${tmp}" "${stamp}"
}

git --git-dir="${common}" worktree prune
for ((i = 0; i < ${#commits[@]}; i++)); do
  commit="${commits[i]}"
  remote_sha="${remotes[i]}"
  stamped="$(read_stamp "${mode}" "${commit}")"

  # An older blanket smoke stamp omitted the mobile slices.
  if [[ "${mode}" == smoke && "${stamped}" == all ]]; then stamped=""; fi
  if [[ "${stamped}" == "all" ]]; then
    echo "pre-push gate: ${commit:0:9} already verified (all); skipping duplicate mirror push" >&2
    continue
  fi

  if [[ -d "${checkout}" ]]; then
    git -C "${checkout}" checkout --quiet --force --detach "${commit}"
    git -C "${checkout}" clean -fdq
  else
    mkdir -p "$(dirname "${checkout}")"
    git --git-dir="${common}" worktree add --quiet --detach "${checkout}" "${commit}"
  fi

  needed=""
  if [[ "${mode}" == "smoke" && -x "${checkout}/scripts/ci-changes.sh" ]]; then
    base=""
    if [[ "${remote_sha}" =~ ^0+$ ]]; then
      base="$(git --git-dir="${common}" merge-base "${commit}" origin/main 2>/dev/null || true)"
      if [[ -n "${base}" ]]; then
        if [[ "${base}" == "${commit}" ]]; then
          changed_files=""
        else
          changed_files="$(git --git-dir="${common}" -c core.quotePath=false diff --no-renames --name-only "${base}" "${commit}")"
        fi
        classified="$(printf '%s\n' "${changed_files}" | "${checkout}/scripts/ci-changes.sh" --local-projects)"
        needed="$(printf '%s\n' "${classified} docs" | tr ' ' '\n' | awk 'NF && !seen[$0]++' | paste -sd' ' -)"
      else
        needed="all"
      fi
    elif git --git-dir="${common}" cat-file -e "${remote_sha}^{commit}" 2>/dev/null; then
      changed_files="$(git --git-dir="${common}" -c core.quotePath=false diff --no-renames --name-only "${remote_sha}" "${commit}")"
      classified="$(printf '%s\n' "${changed_files}" | "${checkout}/scripts/ci-changes.sh" --local-projects)"
      needed="$(printf '%s\n' "${classified} docs" | tr ' ' '\n' | awk 'NF && !seen[$0]++' | paste -sd' ' -)"
    else
      needed="all"
    fi
  else
    needed="all"
  fi

  if [[ "${mode}" == smoke && "${needed}" == all ]]; then
    needed="docs scripts site matcher ui service swift kotlin"
  fi
  run_projects=""
  merged=""
  if [[ "${needed}" == "all" ]]; then
    run_projects="all"
    merged="all"
  else
    missing=""
    for p in ${needed}; do
      case " ${stamped} " in
        *" ${p} "*) ;;
        *) missing="${missing:+${missing} }${p}" ;;
      esac
    done
    if [[ -z "${missing}" ]]; then
      echo "pre-push gate: ${commit:0:9} already verified (${needed}); skipping duplicate mirror push" >&2
      continue
    fi
    run_projects="${missing}"
    merged="$(printf '%s\n' "${stamped} ${missing}" | tr ' ' '\n' | awk 'NF && !seen[$0]++' | paste -sd' ' -)"
  fi

  if [[ "${run_projects}" == "all" ]]; then
    echo "pre-push gate: checking ${commit:0:9}" >&2
    (cd "${checkout}" && env -u CRM_CI_ONLY CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE="${mode}" scripts/ci-check.sh pre-push </dev/null) >&2
  else
    echo "pre-push gate: checking ${commit:0:9} (${run_projects})" >&2
    (cd "${checkout}" && CRM_CI_ONLY="${run_projects}" CONTACT_RELATIONSHIP_MANAGEMENT_PRE_PUSH_MODE="${mode}" scripts/ci-check.sh pre-push </dev/null) >&2
  fi

  if [[ "${CRM_CI_ALLOW_SKIP:-}" != 1 ]]; then
    write_stamp "${mode}" "${commit}" "${merged}"
  fi
done
