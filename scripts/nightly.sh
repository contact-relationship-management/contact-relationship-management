#!/usr/bin/env bash
# The scheduled local jobs (CRM-T191), on the latest origin/main in a checkout of their own, so
# uncommitted work is never tested. Installed by scripts/install-nightly.sh.
#
#   scripts/nightly.sh nightly   # gitleaks, advisories and licences, one seventh of the mutants
#   scripts/nightly.sh weekly    # both images, built from the checkout and smoked; needs Podman
#   CONTACT_RELATIONSHIP_MANAGEMENT_NIGHTLY_REF=HEAD scripts/nightly.sh nightly   # a commit not yet pushed
#
# A job that fails does not stop the next. The result of each is written to
# <git dir>/ci-<kind>-last-run.md, with its log in <git dir>/ci-nightly-logs. A mutant lost to a
# kache daemon failure is reported as lost: cargo-mutants calls it unviable, and it was never tested.
# Exits 1 if a job failed. Missed mutants are a finding, not a failure, and do not change that.
#
# Nothing starts unless scripts/machine-idle.sh agrees: on wall power, load average low. A skip is
# not a failure, unless the last run that started failed: then the page still shows that run and the
# skip exits 1, until a run passes (CRM-T570). It is written to the page and kept in ci-nightly-logs/skips.log, so a job that
# never runs can be seen. A skipped night's seventh of the mutants waits a week for its turn.
# After 3 days without a nightly run, or 15 without a weekly one, a skip is a failure and the page
# says OVERDUE (CRM-T423).
set -uo pipefail

kind="${1:-}"
[[ "${kind}" == nightly || "${kind}" == weekly ]] || {
  echo "usage: $0 <nightly|weekly>" >&2
  exit 2
}

cd "$(dirname "$0")/.." || exit 1
common="$(cd "$(git rev-parse --git-common-dir)" && pwd)"
checkout="${common}/ci-nightly"
lock="${common}/ci-nightly.lock"
logs="${common}/ci-nightly-logs"
page="${common}/ci-${kind}-last-run.md"
service=contact-relationship-management-service-with-rust

if ! mkdir "${lock}" 2>/dev/null; then
  echo "nightly: another run holds ${lock}" >&2
  exit 1
fi
trap 'rmdir "${lock}"' EXIT
mkdir -p "${logs}"

skip_run() {
  local why="$1"
  now="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "${now} ${kind}: ${why}" >>"${logs}/skips.log"
  # With no run on record the time counts from the first skip, kept in <kind>-waiting.
  since="${logs}/${kind}-ran" what="last ran"
  if [[ ! -f "${since}" ]]; then
    since="${logs}/${kind}-waiting" what="no run on record, first skipped"
    [[ -f "${since}" ]] || date +%s >"${since}"
  fi
  days="$((($(date +%s) - $(cat "${since}")) / 86400))"
  most=3
  [[ "${kind}" == weekly ]] && most=15
  overdue=0
  ((days > most)) && overdue=1
  # A skip says nothing about the last run that started: if that one failed, it stays on the page and
  # the skip is not a pass (CRM-T570).
  status="${overdue}"
  [[ -f "${logs}/${kind}-failed" ]] && status=1
  {
    echo "# Last ${kind} run"
    echo
    echo "${now}: skipped, nothing ran: ${why}."
    echo
    echo "$( ((overdue)) && echo "OVERDUE: ")${what} ${days} days ago."
    if [[ -f "${logs}/${kind}-failed" ]]; then
      echo
      echo "The last run that started FAILED:"
      echo
      cat "${logs}/${kind}-failed"
    fi
  } >"${page}"
  cat "${page}"
  exit "${status}"
}

if ! why="$(scripts/machine-idle.sh)"; then
  skip_run "${why}"
fi
if [[ "${kind}" == weekly ]] && ! podman info >/dev/null 2>&1; then
  skip_run "Podman does not answer"
fi

rows=()
failed=0

# record <job> <outcome> <seconds> <log name>
record() { rows+=("| $1 | $2 | $3 | \`$4\` |"); }

# run_job <job>: run scripts/ci-check.sh <job> and any arguments in the checkout.
run_job() {
  local job="$1" log="${kind}-$1.log" started="${SECONDS}" status=0
  shift
  (cd "${checkout}" && scripts/ci-check.sh "${job}" "$@") >"${logs}/${log}" 2>&1 || status=$?
  outcome=passed
  if ((status != 0)); then
    outcome="FAILED (exit ${status})"
    failed=1
  fi
}

git fetch --quiet origin main || {
  echo "nightly: could not fetch origin main" >&2
  exit 1
}
commit="$(git rev-parse --verify --end-of-options "${CONTACT_RELATIONSHIP_MANAGEMENT_NIGHTLY_REF:-FETCH_HEAD}^{commit}")" || exit 1
git worktree prune || exit 1
if [[ -d "${checkout}" ]]; then
  git -C "${checkout}" checkout --quiet --force --detach "${commit}" || exit 1
  git -C "${checkout}" clean -fdq || exit 1
else
  git worktree add --quiet --detach "${checkout}" "${commit}" || exit 1
fi

if [[ "${kind}" == nightly ]]; then
  for job in secrets supply-chain; do
    started="${SECONDS}"
    run_job "${job}"
    record "${job}" "${outcome}" "$((SECONDS - started))" "${kind}-${job}.log"
  done

  # A different seventh each night, so every rule's mutants are tried once a week. The checkout
  # keeps its build output, so a mutants-out directory from last night has to go first.
  shard="$(($(date +%u) % 7))"
  # Without kache, by every route it has, ~/.cargo/config.toml's [env] included. A mutated build is
  # thrown away, so a cache gains nothing, and under load kache's daemon fails the C build of
  # aws-lc-sys (os error 35), which cargo-mutants reports as unviable: a mutant never tested.
  PATH="$(printf %s "${PATH}" | tr ':' '\n' | grep -v '/kache' | paste -sd: -)"
  export RUSTC_WRAPPER='' CARGO_BUILD_RUSTC_WRAPPER='' CC_KNOWN_WRAPPER_CUSTOM=''
  export HOST_CC=cc HOST_CXX=c++ CC_aarch64_apple_darwin=cc CXX_aarch64_apple_darwin=c++
  unset CC CXX CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER
  # The rules are the domain crate in the service's workspace (CRM-T260); the matcher's results
  # land in its own directory, on the night that takes shard 0.
  rm -rf "${checkout:?}/${service}/contact-relationship-management-domain/mutants-out" "${checkout:?}/contact-relationship-management-matcher-with-rust/mutants-out"
  started="${SECONDS}"
  export CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_JOBS="${CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_JOBS:-8}"
  export CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_SHARD="${shard}/7"
  run_job mutants
  mutants_dirs=("${checkout}/${service}/contact-relationship-management-domain/mutants-out/mutants.out"
    "${checkout}/contact-relationship-management-matcher-with-rust/mutants-out/mutants.out")
  # gather <missed|timeout|caught|unviable>: keep both crates' list in the logs, and print how many it names.
  gather() {
    local list="${logs}/${kind}-mutants-$1.txt" dir
    : >"${list}"
    for dir in "${mutants_dirs[@]}"; do
      [[ -f "${dir}/$1.txt" ]] && cat "${dir}/$1.txt" >>"${list}"
    done
    wc -l <"${list}" | tr -d ' '
  }
  missed="$(gather missed)" timeouts="$(gather timeout)"
  caught="$(gather caught)" unviable="$(gather unviable)"
  # cargo-mutants exits 2 for a missed mutant and 3 for a timeout: findings, not a broken run.
  case "${outcome}" in
    "FAILED (exit 2)" | "FAILED (exit 3)")
      outcome="ran, ${missed} missed, ${timeouts} timed out"
      failed=0
      for row in "${rows[@]}"; do
        [[ "${row}" == *FAILED* ]] && failed=1
      done
      ;;
    passed) outcome="passed, ${missed} missed, ${timeouts} timed out" ;;
  esac
  outcome="${outcome}, ${caught} caught, ${unviable} unviable"
  lost="$(grep -rl 'daemon compilation did not complete' "${mutants_dirs[@]/%//log}" 2>/dev/null | wc -l | tr -d ' ')"
  if ((lost > 0)); then
    outcome="${outcome}, ${lost} lost to kache and not tested"
  fi
  record "mutants shard ${shard}/7 at -j ${CONTACT_RELATIONSHIP_MANAGEMENT_MUTANTS_JOBS}" "${outcome}" "$((SECONDS - started))" "${kind}-mutants.log"
else
  # The image is built from the checkout, so what is smoked is what the next release would hold, not a
  # release named here once and overtaken since (CRM-T423).
  for each in "image-smoke service ${service}" "ui-image-smoke ui contact-relationship-management-ui-with-svelte"; do
    read -r smoke name context <<<"${each}"
    image="localhost/crm-${name}:weekly"
    started="${SECONDS}"
    outcome=passed
    if ! (cd "${checkout}" \
      && podman build --build-arg VERSION=0.0.0-weekly --build-arg "REVISION=${commit}" --file "${context}/Containerfile" --tag "${image}" "${context}" \
      && "scripts/${smoke}.sh" "${image}") >"${logs}/${kind}-${smoke}.log" 2>&1; then
      outcome=FAILED
      failed=1
    fi
    record "${smoke}" "${outcome}" "$((SECONDS - started))" "${kind}-${smoke}.log"
  done
fi

date +%s >"${logs}/${kind}-ran"
{
  echo "# Last ${kind} run"
  echo
  echo "$(date -u +%Y-%m-%dT%H:%M:%SZ) on commit \`${commit:0:9}\`."
  echo
  echo "| Job | Result | Seconds | Log |"
  echo "|---|---|---|---|"
  printf '%s\n' "${rows[@]}"
} >"${page}"
# Kept beside the logs until a run passes, so that a later skip cannot take a failure off the page.
if ((failed)); then
  tail -n +3 "${page}" >"${logs}/${kind}-failed"
else
  rm -f "${logs}/${kind}-failed"
fi
cat "${page}"
exit "${failed}"
