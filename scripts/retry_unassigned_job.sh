#!/usr/bin/env bash
set -euo pipefail

repo="${REPO:?set REPO to owner/name}"
run_id="${1:?usage: retry_unassigned_job.sh RUN_ID [--dry-run]}"
dry_run="${2:-}"

run="$(gh api "repos/$repo/actions/runs/$run_id" \
  --jq '[.event, .head_sha, (.head_repository.owner.login // "deleted"), .head_branch] | @tsv')"
IFS=$'\t' read -r event commit owner branch <<<"$run"

if [[ "$event" == "pull_request" ]]; then
  latest="$(gh api -X GET "repos/$repo/pulls" -f state=open -f head="$owner:$branch" --jq '.[0].head.sha // ""')"
  if [[ -z "$latest" ]]; then
    echo "Skipped run $run_id: $owner:$branch has no open pull request."
    exit 0
  fi
  if [[ "$latest" != "$commit" ]]; then
    echo "Skipped run $run_id: it tested $commit, but the pull request is now at $latest."
    exit 0
  fi
fi

jobs="$(gh api --paginate "repos/$repo/actions/runs/$run_id/jobs" \
  --jq '.jobs[] | select(.conclusion == "cancelled" and (.steps | length) == 0) | .id')"
for job in $jobs; do
  messages="$(gh api "repos/$repo/check-runs/$job/annotations" --jq '.[].message')"
  if [[ "$messages" == *"was not acquired by Runner"* ]]; then
    if [[ "$dry_run" == "--dry-run" ]]; then
      echo "Would start job $job again."
      exit 0
    fi
    gh api -X POST "repos/$repo/actions/jobs/$job/rerun"
    echo "Started job $job again."
    exit 0
  fi
done
echo "Every job got a runner."
