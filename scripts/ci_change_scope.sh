#!/usr/bin/env bash

set -euo pipefail

if [[ "$#" -ne 3 ]]; then
  echo "usage: $0 <event-name> <base-ref> <head-ref>" >&2
  exit 2
fi

event_name="$1"
base="$2"
head="$3"

rust=false
web=false
apps_web=false
docs=false
expensive=false
classifier=false
swift=false
blood=false

print_scope() {
  printf 'rust=%s\nweb=%s\napps_web=%s\ndocs=%s\nexpensive=%s\nclassifier=%s\nswift=%s\nblood=%s\n' \
    "$rust" "$web" "$apps_web" "$docs" "$expensive" "$classifier" "$swift" "$blood"
}

classify_path() {
  local path="$1"

  case "$path" in
    site/scripts/cli-reference-examples.json|site/scripts/demo-search-examples.json)
      rust=true
      ;;
    Cargo.toml|Cargo.lock|rust-toolchain*|build.rs|core/*|sdks/rust/*|sdks/conformance/*|scripts/check-sdk-conformance.sh|src/*|.sqlx/*)
      rust=true
      ;;
    deny.toml|tests/*|benches/*|examples/*|scripts/test_quality_audit.sh|scripts/test_quality_audit_test.sh|scripts/check_architecture_boundaries.sh|scripts/check_architecture_boundaries_test.sh|scripts/s08c_headless_smoke.py)
      rust=true
      ;;
  esac

  # The full-set classifier eval takes about 20 minutes, so it runs only when
  # the code that decides a graded answer changes: the demo generator and its
  # labels, the detectors (and the reader text they read), the daemon's
  # post-sync classification (`post_sync_classification` in loops.rs and the
  # handlers it calls), and the eval itself. A store, sync, core, protocol,
  # config, llm or dependency change can still move an answer; only a manual
  # run (workflow_dispatch) catches that. The eval seeds no rules and skips the
  # relationship workers, and safety only checks drafts, so the rules,
  # relationship and safety crates can't.
  case "$path" in
    core/provider-fake/src/fixtures*|core/provider-fake/src/lib.rs)
      classifier=true
      ;;
    core/todo/src/*|core/records/src/*|core/deliveries/src/*|core/updates/src/*|core/reading/src/*|core/reader/src/*)
      classifier=true
      ;;
    core/daemon/src/loops.rs|core/daemon/src/handler/classify_eval.rs|core/daemon/src/handler/classify_eval_asks.rs)
      classifier=true
      ;;
    core/daemon/src/handler/deliveries.rs|core/daemon/src/handler/todos.rs|core/daemon/src/handler/todo_resolution*|core/daemon/src/handler/asks_upgrade.rs|core/daemon/src/handler/records.rs|core/daemon/src/handler/reading/*|core/daemon/src/handler/updates.rs)
      classifier=true
      ;;
    core/daemon/src/handler/arrival_placement.rs|core/daemon/src/handler/arrival_rules.rs|\
    core/daemon/src/handler/sender_context.rs|core/daemon/src/handler/todo_timing.rs|\
    core/daemon/src/handler/mode_marks.rs|core/daemon/src/handler/update_schedule.rs)
      classifier=true
      ;;
    # Who and home: the stored assessment, where an arrival goes, and the
    # rules those read.
    core/daemon/src/handler/assessments.rs|core/daemon/src/handler/ask_assessments.rs|core/daemon/src/handler/arrivals.rs|core/daemon/src/handler/mail_kind.rs|core/daemon/src/handler/conversation_shape.rs|core/daemon/src/handler/mode_rules.rs|core/daemon/src/handler/desk_lanes.rs)
      classifier=true
      ;;
    core/daemon/src/handler/tests/mode_bench/*|core/core/src/mail_evidence.rs)
      classifier=true
      ;;
    core/daemon/src/handler/tests/classify_eval_*|core/daemon/src/handler/tests/snapshots/mxr__handler__tests__classify_eval_full__*)
      classifier=true
      ;;
  esac

  case "$path" in
    clients/web/*)
      apps_web=true
      web=true
      ;;
    core/web/*|core/protocol/*)
      web=true
      swift=true
      ;;
    # The Raycast extension and TypeScript SDK share generated bridge types.
    # A release-please changelog bump does not change those types.
    sdks/typescript/CHANGELOG.md)
      ;;
    clients/raycast/*|sdks/typescript/*|sdks/conformance/*|scripts/check-mxr-sdk.sh|scripts/check-sdk-conformance.sh)
      web=true
      ;;
    # Web unit tests check these docs against the web keymap and TUI parity.
    site/src/content/docs/reference/keybindings.md|docs/reference/tui-keymap.json)
      web=true
      ;;
  esac

  case "$path" in
    site/*)
      docs=true
      ;;
  esac

  case "$path" in
    sdks/swift/*|sdks/conformance/*|clients/ios/*|scripts/check-swift-sdk.sh|sdks/ipc-schema.json)
      swift=true
      ;;
  esac

  case "$path" in
    sdks/blood/*|sdks/conformance/*|clients/blood-todos/*|workspace.blood|package.lock|scripts/check-blood-sdk.sh|sdks/ipc-schema.json|core/protocol/*|core/transport/*)
      blood=true
      ;;
  esac

  case "$path" in
    .github/workflows/blood-todos-windows.yml)
      blood=true
      ;;
    .github/workflows/ci.yml|scripts/ci_change_scope.sh)
      rust=true
      web=true
      docs=true
      classifier=true
      swift=true
      blood=true
      ;;
  esac
}

# A release-please merge bumps the workspace version in Cargo.toml, every
# workspace crate's entry in Cargo.lock, and sdks/typescript/package.json
# (release-please-config.json). Nothing compiles differently, so those
# manifests alone don't start the Rust or web suites. Compared with the
# versions blanked, so a dependency, feature or checksum change in the same
# diff still counts.
normalize_lock() {
  awk 'BEGIN { RS = ""; ORS = "\n\n" }
    !/\nsource = / && /\nname = "(mail-events|mxr(-[a-z0-9-]+)?)"\n/ { sub(/\nversion = "[^"]*"/, "\nversion = \"*\"") }
    { print }'
}

normalize_manifest() {
  awk '/^\[/ { section = $0 }
    (section == "[package]" || section == "[workspace.package]") && /^version[[:space:]]*=[[:space:]]*"/ { $0 = "version = \"*\"" }
    { print }'
}

normalize_mxr_sdk_package() {
  python3 -c 'import json,sys; data=json.load(sys.stdin); data["version"]="*"; json.dump(data, sys.stdout, sort_keys=True, separators=(",", ":"))'
}

normalize_ios_project() {
  awk '/^[[:space:]]*MARKETING_VERSION:[[:space:]]*"/ { sub(/"[^"]*"/, "\"*\"") } { print }'
}

version_only_manifest() {
  local path="$1" normalize before after
  case "$path" in
    Cargo.lock) normalize=normalize_lock ;;
    Cargo.toml | core/*/Cargo.toml | sdks/rust/Cargo.toml) normalize=normalize_manifest ;;
    sdks/typescript/package.json) normalize=normalize_mxr_sdk_package ;;
    clients/ios/project.yml) normalize=normalize_ios_project ;;
    *) return 1 ;;
  esac
  before="$(git show "${base}:${path}")" || return 1
  after="$(git show "${head}:${path}")" || return 1
  [[ "$("$normalize" <<<"$before")" == "$("$normalize" <<<"$after")" ]]
}

if [[ "$event_name" == "workflow_dispatch" ]]; then
  rust=true
  web=true
  apps_web=true
  docs=true
  expensive=true
  classifier=true
  swift=true
  blood=true
  print_scope
  exit 0
fi

if ! git rev-parse --verify --quiet --end-of-options "${head}^{commit}" >/dev/null; then
  echo "ci_change_scope: invalid head ref: ${head}" >&2
  exit 1
fi

if [[ -z "$base" || "$base" =~ ^0+$ ]]; then
  # The first push has no usable comparison point, so run every normal gate.
  rust=true
  web=true
  apps_web=true
  docs=true
  classifier=true
  swift=true
  blood=true
  print_scope
  exit 0
fi

if ! git rev-parse --verify --quiet --end-of-options "${base}^{commit}" >/dev/null; then
  echo "ci_change_scope: invalid base ref: ${base}" >&2
  exit 1
fi

mail_versions() {
  git show "$1:Cargo.lock" 2>/dev/null | awk '
    /^name = / { mail = $3 ~ /^"mail-(codes|judge|parcels|signs)"$/; name = $3 }
    mail && /^version = / { print name, $3 }'
}

if [[ "$(mail_versions "$base")" != "$(mail_versions "$head")" ]]; then
  classifier=true
fi

changes_file="$(mktemp)"
trap 'rm -f "$changes_file"' EXIT

if ! git diff --name-status -z --find-renames "$base" "$head" -- >"$changes_file"; then
  echo "ci_change_scope: git diff failed for ${base}..${head}" >&2
  exit 1
fi

while IFS= read -r -d '' status; do
  case "$status" in
    R*|C*)
      IFS= read -r -d '' old_path
      IFS= read -r -d '' new_path
      classify_path "$old_path"
      classify_path "$new_path"
      ;;
    *)
      IFS= read -r -d '' path
      if [[ "$status" == M ]] && version_only_manifest "$path"; then
        continue
      fi
      classify_path "$path"
      ;;
  esac
done <"$changes_file"

print_scope
