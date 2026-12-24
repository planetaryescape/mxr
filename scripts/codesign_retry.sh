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

child_pid=""
child_pgid=""

# Run the command in its own process group so a signal delivered only to this
# wrapper can be forwarded to the active codesign or sleep and its descendants.
start_child() {
    set -m
    "$@" &
    child_pid=$!
    child_pgid=$child_pid
    set +m
}

reap_child() {
    local status=0
    if [[ -z "$child_pid" ]]; then
        return 0
    fi
    if wait "$child_pid"; then
        status=0
    else
        status=$?
    fi
    child_pid=""
    child_pgid=""
    return "$status"
}

group_alive() {
    [[ -n "$child_pgid" ]] && kill -0 -- "-$child_pgid" 2>/dev/null
}

# Background descendants often ignore INT. Forward the received signal, then
# escalate to TERM/KILL if the process group is still alive, and reap.
forward_cancel() {
    local sig="$1"
    local code="$2"
    local i
    if [[ -n "$child_pgid" ]]; then
        kill -"$sig" -- "-$child_pgid" 2>/dev/null || true
    elif [[ -n "$child_pid" ]]; then
        kill -"$sig" "$child_pid" 2>/dev/null || true
    fi
    for i in 1 2 3 4 5; do
        group_alive || break
        /bin/sleep 0.1
    done
    if group_alive; then
        kill -TERM -- "-$child_pgid" 2>/dev/null || true
        for i in 1 2 3 4 5 6 7 8 9 10; do
            group_alive || break
            /bin/sleep 0.1
        done
    fi
    if group_alive; then
        kill -KILL -- "-$child_pgid" 2>/dev/null || true
    fi
    if [[ -n "$child_pid" ]]; then
        wait "$child_pid" 2>/dev/null || true
    fi
    child_pid=""
    child_pgid=""
    exit "$code"
}

trap 'forward_cancel INT 130' INT
trap 'forward_cancel TERM 143' TERM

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

run_codesign() {
    set -m
    "$codesign_bin" "$@" >"$log" 2>&1 &
    child_pid=$!
    child_pgid=$child_pid
    set +m
    reap_child
}

attempt=1
while true; do
    if run_codesign "$@"; then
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
    start_child sleep "$delay"
    if ! reap_child; then
        exit $?
    fi
    attempt=$((attempt + 1))
done
