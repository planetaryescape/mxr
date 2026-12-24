#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 ]]; then
    echo "usage: $0 <command> [args...]" >&2
    exit 2
fi

script_dir="$(cd "$(dirname "$0")" && pwd)"
shim_dir="$(mktemp -d "${TMPDIR:-/tmp}/codesign-retry-bin.XXXXXX")"
child_pid=""
child_pgid=""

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

trap 'rm -rf "$shim_dir"' EXIT
trap 'forward_cancel INT 130' INT
trap 'forward_cancel TERM 143' TERM

cat > "$shim_dir/codesign" <<EOF
#!/usr/bin/env bash
exec bash "$script_dir/codesign_retry.sh" "\$@"
EOF
chmod +x "$shim_dir/codesign"

# Keep the wrapped build in its own process group so wrapper-only cancellation
# reaches Tauri and the codesign children it starts.
set -m
PATH="$shim_dir:$PATH" "$@" &
child_pid=$!
child_pgid=$child_pid
set +m
status=0
if wait "$child_pid"; then
    status=0
else
    status=$?
fi
child_pid=""
child_pgid=""
exit "$status"
