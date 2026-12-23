#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 ]]; then
    echo "usage: $0 <command> [args...]" >&2
    exit 2
fi

script_dir="$(cd "$(dirname "$0")" && pwd)"
shim_dir="$(mktemp -d "${TMPDIR:-/tmp}/codesign-retry-bin.XXXXXX")"
trap 'rm -rf "$shim_dir"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

cat > "$shim_dir/codesign" <<EOF
#!/usr/bin/env bash
exec bash "$script_dir/codesign_retry.sh" "\$@"
EOF
chmod +x "$shim_dir/codesign"

PATH="$shim_dir:$PATH" "$@"
