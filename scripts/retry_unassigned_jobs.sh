#!/usr/bin/env bash
# Re-run the workflow jobs that GitHub cancelled because no runner picked them up.
# Skip run-level cancellations (concurrency / superseded) and treat HTTP
# 404/403/422 as "this run can no longer be retried" so the retry check on
# main stays green. Transient GitHub API 5xx and network errors are retried,
# then skipped, so a short API blip does not fail the same check.

set -euo pipefail

if [[ -z "${REPO:-}" || -z "${RUN_ID:-}" ]]; then
  echo "usage: REPO=<owner/repo> RUN_ID=<run-id> $0" >&2
  exit 2
fi

GH_API_ERROR=""
GH_API_DIR="$(mktemp -d)"
trap 'rm -rf "$GH_API_DIR"' EXIT
NO_RUNNER='was not acquired by Runner'
RUN_CANCELLED='Canceling since a higher priority waiting request'
# Extra attempts after the first failure, and the base backoff in seconds.
GH_API_RETRIES="${GH_API_RETRIES:-3}"
GH_API_RETRY_SLEEP="${GH_API_RETRY_SLEEP:-1}"

# GitHub returns these when a run or job is gone, forbidden, or no longer
# retryable. The retry workflow must log and exit 0 in those cases.
nonretryable_api_error() {
  grep -Eq 'HTTP (404|403|422)' <<<"$GH_API_ERROR"
}

# Server errors and dropped connections are temporary. Retry them, then skip.
transient_api_error() {
  grep -Eiq 'HTTP (500|502|503|504)|EOF|timeout|connection reset|TLS handshake timeout|bad gateway|service unavailable' <<<"$GH_API_ERROR"
}

skip() {
  echo "$1"
  exit 0
}

fail_api() {
  if transient_api_error; then
    skip "GitHub API is temporarily unavailable (${GH_API_ERROR%%$'\n'*}); skip retry."
  fi
  printf '%s\n' "$GH_API_ERROR" >&2
  exit 1
}

# Call gh api and keep stdout/stderr in this shell. Command substitution would
# hide HTTP 404/403/422 from the caller, and those must not fail the retry job.
# Transient 5xx and network errors are retried with a short backoff.
gh_api() {
  local attempt=0
  local delay
  GH_API_ERROR=""
  while true; do
    if gh api "$@" >"$GH_API_DIR/body" 2>"$GH_API_DIR/err"; then
      return 0
    fi
    GH_API_ERROR="$(cat "$GH_API_DIR/err")"
    if ! transient_api_error || (( attempt >= GH_API_RETRIES )); then
      return 1
    fi
    attempt=$((attempt + 1))
    delay=$((GH_API_RETRY_SLEEP * attempt))
    echo "GitHub API transient error (${GH_API_ERROR%%$'\n'*}); retry $attempt/$GH_API_RETRIES after ${delay}s." >&2
    if (( delay > 0 )); then
      sleep "$delay"
    fi
  done
}

gh_api_body() {
  cat "$GH_API_DIR/body"
}

# Load the triggering run. workflow_run can fire after GitHub has already
# discarded a cancelled run's API objects.
load_run() {
  if ! gh_api "repos/$REPO/actions/runs/$RUN_ID"; then
    if nonretryable_api_error; then
      skip "Run $RUN_ID is not available (${GH_API_ERROR%%$'\n'*}); skip retry."
    fi
    fail_api
  fi
  run_json="$(gh_api_body)"
}

run_field() {
  jq -r "$1" <<<"$run_json"
}

# Jobs for the attempt that just finished. Fall back to the run jobs list if
# the attempt endpoint is unavailable.
load_jobs() {
  local attempt="$1"
  if gh_api --paginate "repos/$REPO/actions/runs/$RUN_ID/attempts/$attempt/jobs?per_page=100"; then
    jobs_json="$(gh_api_body)"
    return 0
  fi
  if nonretryable_api_error; then
    if gh_api --paginate "repos/$REPO/actions/runs/$RUN_ID/jobs?per_page=100"; then
      jobs_json="$(gh_api_body)"
      return 0
    fi
  fi
  if nonretryable_api_error; then
    skip "Run $RUN_ID jobs are not available (${GH_API_ERROR%%$'\n'*}); skip retry."
  fi
  fail_api
}

# --paginate prints one JSON object per page. Merge job arrays into one list.
normalize_jobs() {
  jq -s '[.[].jobs[]?]' <<<"$jobs_json"
}

job_annotations() {
  local check_id="$1"
  gh_api "repos/$REPO/check-runs/$check_id/annotations?per_page=100" || return 1
  annotations_json="$(gh_api_body)"
}

annotation_messages() {
  jq -r '.[].message // empty' <<<"$1"
}

# A newer pull_request run on the same branch means this run was superseded.
# Re-running it would join the same concurrency group and cancel the newer run.
newer_pr_run_exists() {
  local workflow_id="$1" branch="$2" event="$3" newest
  [[ "$event" == "pull_request" || "$event" == "pull_request_target" ]] || return 1
  [[ -n "$branch" && "$branch" != "null" ]] || return 1
  local newest_json
  if ! gh_api "repos/$REPO/actions/workflows/$workflow_id/runs?branch=$branch&event=$event&per_page=1"; then
    if nonretryable_api_error; then
      return 1
    fi
    fail_api
  fi
  newest_json="$(gh_api_body)"
  newest="$(jq -r '.workflow_runs[0].id // empty' <<<"$newest_json")"
  [[ -n "$newest" && "$newest" != "$RUN_ID" ]]
}

load_run

status="$(run_field '.status // ""')"
conclusion="$(run_field '.conclusion // ""')"
attempt="$(run_field '.run_attempt // 0')"
event="$(run_field '.event // ""')"
head_branch="$(run_field '.head_branch // ""')"
workflow_id="$(run_field '.workflow_id // ""')"

if [[ "$status" != "completed" ]]; then
  skip "Run $RUN_ID status is '$status', not completed; skip retry."
fi
if [[ "$conclusion" != "failure" && "$conclusion" != "cancelled" ]]; then
  skip "Run $RUN_ID concluded '$conclusion'; skip retry."
fi
if [[ -n "${RUN_ATTEMPT:-}" && "$RUN_ATTEMPT" != "$attempt" ]]; then
  skip "Run $RUN_ID is on attempt $attempt, not event attempt $RUN_ATTEMPT; skip retry."
fi
if [[ "$attempt" -ge 5 ]]; then
  skip "Run $RUN_ID already reached attempt $attempt; skip retry."
fi

load_jobs "$attempt"
jobs="$(normalize_jobs)"

# Concurrency cancel stops jobs that already got a runner and ran steps.
# A hosted-runner miss cancels one queued job and leaves the others alone.
if jq -e 'any(.[]; .conclusion == "cancelled" and (((.steps // []) | length) > 0))' <<<"$jobs" >/dev/null; then
  skip "Run $RUN_ID was cancelled at the run level; skip retry."
fi

if newer_pr_run_exists "$workflow_id" "$head_branch" "$event"; then
  skip "Run $RUN_ID was replaced by a newer $event run on $head_branch; skip retry."
fi

candidates="$(jq -r '
  .[]
  | select(.conclusion == "cancelled")
  | select(((.steps // []) | length) == 0)
  | select((.runner_id // 0) == 0)
  | [
      .id,
      ((.check_run_url // "") | sub(".*/"; "")),
      (.name // "")
    ]
  | @tsv
' <<<"$jobs")"

if [[ -z "$candidates" ]]; then
  skip "Every job got a runner."
fi

unassigned=()
while IFS=$'\t' read -r job_id check_id job_name; do
  [[ -n "$job_id" ]] || continue
  [[ -n "$check_id" ]] || check_id="$job_id"

  if ! job_annotations "$check_id"; then
    if nonretryable_api_error; then
      echo "Job $job_id annotations are not available (${GH_API_ERROR%%$'\n'*}); skip job."
      continue
    fi
    fail_api
  fi

  messages="$(annotation_messages "$annotations_json")"
  if grep -Fq "$RUN_CANCELLED" <<<"$messages"; then
    echo "Job $job_id ($job_name) was cancelled with the run; skip job."
    continue
  fi
  if grep -Fq "$NO_RUNNER" <<<"$messages"; then
    unassigned+=("$job_id")
  fi
done <<<"$candidates"

if [[ "${#unassigned[@]}" -eq 0 ]]; then
  skip "Every job got a runner."
fi

unfinished="$(jq '[.[] | select(.conclusion != "success" and .conclusion != "skipped" and .conclusion != "neutral")] | length' <<<"$jobs")"

if [[ "${#unassigned[@]}" -gt 1 && "${#unassigned[@]}" -eq "$unfinished" ]]; then
  target="runs/$RUN_ID/rerun-failed-jobs"
  started="Started jobs ${unassigned[*]} again."
else
  target="jobs/${unassigned[0]}/rerun"
  started="Started job ${unassigned[0]} again."
fi

if ! gh_api -X POST "repos/$REPO/actions/$target"; then
  if nonretryable_api_error; then
    skip "Run $RUN_ID can no longer be re-run (${GH_API_ERROR%%$'\n'*}); skip retry."
  fi
  fail_api
fi
echo "$started"
