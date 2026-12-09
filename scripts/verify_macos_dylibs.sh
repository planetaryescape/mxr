#!/usr/bin/env bash
set -euo pipefail

if [[ $# -eq 0 ]]; then
  echo "Usage: $0 <mach-o-binary> [<mach-o-binary> ...]" >&2
  exit 2
fi

OTOOL_CMD="${OTOOL_BIN:-otool}"
failed=0

for bin in "$@"; do
  if [[ ! -f "$bin" ]]; then
    echo "FAIL: binary not found: $bin" >&2
    failed=1
    continue
  fi

  libs="$("$OTOOL_CMD" -L "$bin" | awk '/^[[:space:]]+/ { sub(/^[[:space:]]+/, ""); sub(/ \(compatibility version.*$/, ""); print }')"
  if [[ -z "$libs" ]]; then
    echo "FAIL: otool -L returned no libraries for $bin" >&2
    failed=1
    continue
  fi

  while IFS= read -r lib; do
    [[ -z "$lib" ]] && continue
    case "$lib" in
      /System/Library/*|/usr/lib/*)
        ;;
      *)
        echo "FAIL: $bin links non-system dylib: $lib" >&2
        failed=1
        ;;
    esac
  done <<< "$libs"
done

if [[ "$failed" -ne 0 ]]; then
  exit 1
fi

echo "verify_macos_dylibs: ok ($# binaries)"
