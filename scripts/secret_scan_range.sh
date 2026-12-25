#!/usr/bin/env bash

set -euo pipefail

if [[ "$#" -ne 3 ]]; then
  echo "usage: $0 <event-name> <base-ref> <head-ref>" >&2
  exit 2
fi

event_name="$1"
base="$2"
head="$3"

full_history() {
  printf '%s\n' "$head"
  exit 0
}

case "$event_name" in
  pull_request | push) ;;
  *) full_history ;;
esac

if [[ -z "$base" || "$base" =~ ^0+$ ]]; then
  full_history
fi
if ! git rev-parse --verify --quiet --end-of-options "${base}^{commit}" >/dev/null; then
  full_history
fi
if ! git merge-base --is-ancestor "$base" "$head"; then
  full_history
fi

if ! git diff --quiet "$base" "$head" -- \
  .gitleaks.toml .gitleaksignore .github/workflows/ci.yml \
  scripts/secret_scan_range.sh; then
  full_history
fi

printf '%s..%s\n' "$base" "$head"
