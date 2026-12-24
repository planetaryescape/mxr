#!/usr/bin/env bash
set -euo pipefail

cc="${BLOOD_REAL_CC:-}"
if [[ -z "$cc" ]]; then
  for cand in clang-20 clang-19 clang; do
    if command -v "$cand" >/dev/null 2>&1; then
      cc="$(command -v "$cand")"
      break
    fi
  done
fi
if [[ -z "$cc" ]]; then
  echo "Could not find clang (Clang 19+ required for Blood Linux UI builds)." >&2
  exit 1
fi

args=()
is_c=0
for a in "$@"; do
  if [[ "$a" == *.c ]]; then
    is_c=1
  fi
  if [[ "$a" == "-fno-gnu-inline-asm" || "$a" == "-fno-asm" ]]; then
    continue
  fi
  args+=("$a")
done

if [[ "$is_c" == "1" ]]; then
  exec "$cc" -fgnu-inline-asm "${args[@]}"
else
  exec "$cc" "${args[@]}"
fi
