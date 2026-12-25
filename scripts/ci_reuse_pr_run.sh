#!/usr/bin/env bash

set -euo pipefail

if [[ "$#" -ne 3 ]]; then
  echo "usage: $0 <before> <sha> <scope-file>" >&2
  exit 2
fi

before="$1"
sha="$2"
scope_file="$3"
repo="${GITHUB_REPOSITORY:?}"

run_everything() {
  echo "Running every suite in scope: $1" >&2
  cat "$scope_file"
  exit 0
}

in_scope() {
  grep -Fxq "$1=true" "$scope_file"
}

needed=()
if in_scope rust; then
  needed+=("Clippy" "Test (fast / no semantic)" "Test (semantic-local)" "SDK Conformance Suite")
fi
if in_scope web; then
  needed+=("Web Unit Tests" "Raycast Typecheck and Tests" "SDK Conformance Suite")
fi
if in_scope apps_web; then
  needed+=("Web E2E (1)")
fi
if in_scope docs; then
  needed+=("Docs Build")
fi
if in_scope classifier; then
  needed+=("Classifier Eval (full set)")
fi
if in_scope swift; then
  needed+=("Swift SDK (MxrSDK)")
fi
if in_scope blood; then
  needed+=("Blood SDK (mxr_sdk)")
fi

if [[ "${#needed[@]}" -eq 0 ]]; then
  run_everything "no suite is in scope"
fi
if in_scope expensive; then
  run_everything "this is a full run"
fi
if ! git rev-parse --verify --quiet --end-of-options "${before}^{commit}" >/dev/null; then
  run_everything "the commit before this push is unknown"
fi
manifest_changes="$(git diff -U0 "$before" "$sha" -- \
  ':(glob)**/Cargo.toml' ':(glob)**/Cargo.lock' ':(glob)**/rust-toolchain*' .cargo)"
if grep -vE '^(\+\+\+|---) ' <<<"$manifest_changes" | grep -E '^[+-]' | grep -qvE '^[+-]version = "[^"]*"$'; then
  run_everything "Rust dependencies or settings changed, and only main saves the build caches"
fi

pull="$(gh api "repos/${repo}/commits/${sha}/pulls" \
  --jq "[.[] | select(.merge_commit_sha == \"${sha}\" and .merged_at != null)][0] | select(. != null) | \"\(.number) \(.head.sha)\"")" ||
  run_everything "GitHub did not return the pull request"
if [[ -z "$pull" ]]; then
  run_everything "no merged pull request made this commit"
fi
read -r number head <<<"$pull"

head_tree="$(gh api "repos/${repo}/git/commits/${head}" --jq .tree.sha)" ||
  run_everything "GitHub did not return the pull request's files"
if [[ "$head_tree" != "$(git rev-parse "${sha}^{tree}")" ]]; then
  run_everything "main's files differ from the files that #${number} tested"
fi

runs="$(gh api "repos/${repo}/actions/workflows/ci.yml/runs?event=pull_request&status=success&head_sha=${head}" \
  --jq '.workflow_runs[].id')" ||
  run_everything "GitHub did not return the pull request's runs"

for run in $runs; do
  passed="$(gh api --paginate "repos/${repo}/actions/runs/${run}/jobs?per_page=100" \
    --jq '.jobs[] | select(.conclusion == "success") | .name')" || continue
  missing=""
  for job in "${needed[@]}"; do
    if ! grep -Fxq "$job" <<<"$passed"; then
      missing="$job"
      break
    fi
  done
  if [[ -z "$missing" ]]; then
    echo "Run ${run} on #${number} passed every suite in scope on the same files; not running them again." >&2
    sed 's/=true$/=false/' "$scope_file"
    exit 0
  fi
  echo "Run ${run} on #${number} did not pass ${missing}." >&2
done

run_everything "no run on #${number} passed every suite in scope"
