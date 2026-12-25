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
  needed+=("cargo deny" "Architecture Boundaries" "Adapter Skeleton Example" "Transport Skeleton Example")
  needed+=("Rust SDK Package" "Format" "Clippy" "Test (fast / no semantic)" "Test (semantic-local)")
  needed+=("Test Quality Audit (non-blocking)" "SDK Conformance Suite" "SQLx Offline" "Rustdoc")
fi
if in_scope web; then
  needed+=("Test Quality Audit (non-blocking)" "TypeScript SDK (mxr-sdk)" "SDK Conformance Suite")
  needed+=("Raycast Typecheck and Tests" "Web Unit Tests")
fi
if in_scope apps_web; then
  needed+=("Build E2E Daemon" "Web E2E (1)")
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
  needed+=("Blood SDK (mxr_sdk)" "Email To-Dos Windows (x86_64) / Build Email To-Dos Windows x86_64")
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
release_version() {
  git show "$1:Cargo.toml" 2>/dev/null | awk '!line && /^version = "/ { line = $0 } END { print line }' || true
}
manifest_changes="$(git diff -U0 "$before" "$sha" -- \
  ':(glob)**/Cargo.toml' ':(glob)**/Cargo.lock' ':(glob)**/rust-toolchain*' .cargo)"
if grep -vE '^(\+\+\+|---) ' <<<"$manifest_changes" | grep -E '^[+-]' |
  grep -vFx -e "-$(release_version "$before")" -e "+$(release_version "$sha")" >/dev/null; then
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

behind="$(gh api "repos/${repo}/compare/${before}...${head}" --jq .behind_by)" ||
  run_everything "GitHub did not compare #${number} with main"
if [[ "$behind" != 0 ]]; then
  run_everything "#${number} did not contain all of main, so its runs tested other files"
fi

base_changes="$(gh api --paginate "repos/${repo}/issues/${number}/timeline?per_page=100" \
  --jq '.[] | select(.event == "base_ref_changed" or .event == "automatic_base_change_succeeded") | .event')" ||
  run_everything "GitHub did not return the history of #${number}"
if [[ -n "$base_changes" ]]; then
  run_everything "#${number} changed its base branch, so its runs may have tested other files"
fi

runs="$(gh api "repos/${repo}/actions/workflows/ci.yml/runs?event=pull_request&status=success&head_sha=${head}" \
  --jq '.workflow_runs[] | select(.created_at > (now - 86400 | todate)) | .id')" ||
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
