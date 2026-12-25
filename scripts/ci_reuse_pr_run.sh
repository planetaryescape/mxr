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
without_mxr_version() {
  local release
  if [[ "$2" == *Cargo.toml ]]; then
    git show "$1:$2" | awk '/^\[/ { section = $0 }
      !(section ~ /^\[(workspace\.)?package\]$/ && /^version = "/) { print }'
    return
  fi
  release="$(git show "$1:Cargo.toml" | awk '/^\[/ { section = $0 }
    section == "[workspace.package]" && /^version = "/ { print }')"
  git show "$1:$2" | awk -v release="$release" 'BEGIN { RS = ""; ORS = "\n\n" }
    { $0 = $0 "\n" }
    release && !/\nsource = / && (at = index($0, "\n" release "\n")) {
      $0 = substr($0, 1, at) substr($0, at + length(release) + 2)
    }
    { print }'
}
only_mxr_version_changed() {
  local old new
  case "$1" in
    *Cargo.toml | *Cargo.lock) ;;
    *) return 1 ;;
  esac
  old="$(without_mxr_version "$before" "$1" 2>/dev/null)" || return 1
  new="$(without_mxr_version "$sha" "$1" 2>/dev/null)" || return 1
  [[ "$old" == "$new" ]]
}
manifests="$(git -c core.quotePath=false diff --name-only --no-renames "$before" "$sha" -- \
  ':(glob)**/Cargo.toml' ':(glob)**/Cargo.lock' ':(glob)**/rust-toolchain*' .cargo \
  .github/workflows/ci.yml .github/actions/rust-cache scripts/hide_workspace_version.sh \
  clients/raycast/ReplyComposer/Package.resolved clients/raycast/ReplyComposer/Package.swift)"
while IFS= read -r manifest; do
  if [[ -n "$manifest" ]] && ! only_mxr_version_changed "$manifest"; then
    run_everything "${manifest} changed, and only main saves the build caches"
  fi
done <<<"$manifests"

pull="$(gh api "repos/${repo}/commits/${sha}/pulls" \
  --jq "[.[] | select(.merge_commit_sha == \"${sha}\" and .merged_at != null)][0] | select(. != null) | \"\(.number) \(.head.sha)\"")" ||
  run_everything "GitHub did not return the pull request"
if [[ -z "$pull" ]]; then
  run_everything "no merged pull request made this commit"
fi
read -r number head <<<"$pull"

runs="$(gh api "repos/${repo}/actions/workflows/ci.yml/runs?event=pull_request&status=success&head_sha=${head}" \
  --jq '.workflow_runs[] | select(.created_at > (now - 86400 | todate)) | .id as $id
    | [.referenced_workflows[] | select((.path | startswith("'"${repo}"'/.github/workflows/"))
        and ((.ref // "") | test("^refs/pull/[0-9]+/merge$")))][0] | select(. != null) | "\($id) \(.sha)"')" ||
  run_everything "GitHub did not return the pull request's runs"

main_tree="$(git rev-parse "${sha}^{tree}")"
while read -r run tested; do
  [[ -n "$run" ]] || continue
  tested_tree="$(gh api "repos/${repo}/git/commits/${tested}" --jq .tree.sha)" || continue
  if [[ "$tested_tree" != "$main_tree" ]]; then
    echo "Run ${run} on #${number} tested other files than main has." >&2
    continue
  fi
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
done <<<"$runs"

run_everything "no run on #${number} passed every suite in scope on the same files"
