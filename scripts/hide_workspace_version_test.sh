#!/usr/bin/env bash

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
export RUNNER_TEMP="$tmp/runner"
mkdir -p "$RUNNER_TEMP" "$tmp/repo"
cd "$tmp/repo"

hide() { bash "$root/scripts/hide_workspace_version.sh" hide; }
restore() { bash "$root/scripts/hide_workspace_version.sh" restore; }

manifest() {
  sed "s/^version = .*/version = \"$1\"/" "$root/Cargo.toml"
}

manifest 1.2.3 >Cargo.toml
cp Cargo.toml "$tmp/original"
hide
cp Cargo.toml "$tmp/hidden-1"
restore
cmp Cargo.toml "$tmp/original" || {
  echo 'restore must put back the same Cargo.toml' >&2
  exit 1
}

manifest 1.2.4 >Cargo.toml
hide
cmp Cargo.toml "$tmp/hidden-1" || {
  echo 'a release bump must not change the manifest that the cache key reads' >&2
  exit 1
}
restore

sed 's/^sqlx = /sqlx-changed = /; s/^tokio = /tokio-changed = /' "$tmp/original" >Cargo.toml
if cmp -s Cargo.toml "$tmp/original"; then
  echo 'the fixture must change a dependency' >&2
  exit 1
fi
hide
if cmp -s Cargo.toml "$tmp/hidden-1"; then
  echo 'a dependency change must still change the cache key' >&2
  exit 1
fi
restore

printf '[package]\nname = "x"\nversion = "1.0.0"\n' >Cargo.toml
cp Cargo.toml "$tmp/original"
if hide 2>/dev/null; then
  echo 'a manifest with no workspace version must fail' >&2
  exit 1
fi
cmp Cargo.toml "$tmp/original"

echo "hide_workspace_version_test: ok"
