#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 ]]; then
    echo "usage: $0 <codesign-args...>" >&2
    exit 2
fi

codesign_bin="${CODESIGN_BIN:-/usr/bin/codesign}"
if [[ ! -x "$codesign_bin" ]]; then
    echo "codesign not found at $codesign_bin" >&2
    exit 1
fi

trap 'exit 130' INT
trap 'exit 143' TERM

inspect_only=false
for arg in "$@"; do
    case "$arg" in
        --verify|--display|-d|-dv|-dvv|-dvvv) inspect_only=true ;;
    esac
done

timestamp_failure() {
    grep -Eqi 'A timestamp was expected but was not found|timestamp service is not available' "$1"
}

log="$(mktemp "${TMPDIR:-/tmp}/codesign-retry.XXXXXX")"
trap 'rm -f "$log"' EXIT

attempt=1
while true; do
    if "$codesign_bin" "$@" >"$log" 2>&1; then
        cat "$log"
        exit 0
    else
        status=$?
    fi
    cat "$log"
    if [[ "$inspect_only" == true || "$status" -eq 130 || "$status" -eq 143 || "$attempt" -eq 3 ]]; then
        exit "$status"
    fi
    if ! timestamp_failure "$log"; then
        exit "$status"
    fi
    if [[ "$attempt" -eq 1 ]]; then delay=10; else delay=20; fi
    echo "codesign timestamp server failed; retrying after ${delay}s (attempt ${attempt}/3)" >&2
    sleep "$delay"
    attempt=$((attempt + 1))
done
