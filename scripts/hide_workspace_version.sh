#!/usr/bin/env bash

set -euo pipefail

saved="${RUNNER_TEMP:?}/Cargo.toml.with-version"

case "${1:-}" in
  hide)
    cp -p Cargo.toml "$saved"
    awk '/^\[/ { section = $0 }
      section == "[workspace.package]" && /^version[[:space:]]*=/ { $0 = "version = \"0.0.0\""; found = 1 }
      { print }
      END { if (!found) exit 1 }' "$saved" >Cargo.toml || {
      mv "$saved" Cargo.toml
      echo "hide_workspace_version: Cargo.toml has no [workspace.package] version" >&2
      exit 1
    }
    ;;
  restore)
    if [[ -f "$saved" ]]; then
      mv "$saved" Cargo.toml
    fi
    ;;
  *)
    echo "usage: $0 hide|restore" >&2
    exit 2
    ;;
esac
