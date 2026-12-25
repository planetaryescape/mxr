#!/usr/bin/env bash

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

assert_range() {
  local why="$1" expected="$2"
  shift 2
  local actual
  actual="$(bash "$root/scripts/secret_scan_range.sh" "$@")"
  if [[ "$actual" != "$expected" ]]; then
    printf '%s: expected %s, got %s\n' "$why" "$expected" "$actual" >&2
    exit 1
  fi
}

commit_file() {
  mkdir -p "$(dirname "$1")"
  printf '%s\n' "$2" >"$1"
  git add -A
  git commit -q -m "$1"
}

cd "$tmp"
git init -q
git config user.email ci@example.test
git config user.name 'CI test'
commit_file README.md one
base="$(git rev-parse HEAD)"
commit_file src/main.rs two

assert_range 'a pull request scans its own commits' "$base..HEAD" pull_request "$base" HEAD
assert_range 'a push scans the pushed commits' "$base..HEAD" push "$base" HEAD
assert_range 'a manual run scans everything' HEAD workflow_dispatch "$base" HEAD
assert_range 'an unknown event scans everything' HEAD schedule "$base" HEAD
assert_range 'an empty base scans everything' HEAD push "" HEAD
assert_range 'a new branch scans everything' HEAD push 0000000000000000000000000000000000000000 HEAD
assert_range 'a base missing from the clone scans everything' HEAD push 1111111111111111111111111111111111111111 HEAD

commit_file src/secret.txt planted
git rm -q src/secret.txt
git commit -q -m 'remove it again'
range="$(bash "$root/scripts/secret_scan_range.sh" pull_request "$base" HEAD)"
if ! git log --format=%s "$range" | grep -Fxq 'src/secret.txt'; then
  echo 'a commit that a later commit reverts must stay in the range' >&2
  exit 1
fi

git checkout -q -b rewritten "$base"
commit_file other.txt three
assert_range 'a rewritten branch scans everything' HEAD push '@{-1}' HEAD

for config in .gitleaks.toml .gitleaksignore .github/workflows/ci.yml scripts/secret_scan_range.sh; do
  git checkout -q -B "config-test" "$base"
  commit_file "$config" changed
  assert_range "a change to $config scans everything" HEAD pull_request "$base" HEAD
done

echo "secret_scan_range_test: ok"
