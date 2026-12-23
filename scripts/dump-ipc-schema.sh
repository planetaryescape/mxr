#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mode=update
if [[ "${1:-}" == --check ]]; then
  mode=check
  shift
fi
if [[ $# -gt 1 || "${1:-}" == --* ]]; then
  echo "usage: $0 [--check] [output.json]" >&2
  exit 2
fi
OUT="${1:-$REPO_ROOT/sdks/ipc-schema.json}"
if [[ "$OUT" != /* ]]; then OUT="$PWD/$OUT"; fi

if [[ "$mode" == check && ! -f "$OUT" ]]; then
  echo "[dump-ipc-schema] missing artifact: $OUT" >&2
  exit 1
fi

if ! command -v cargo >/dev/null 2>&1; then
  echo "[dump-ipc-schema] cargo is required" >&2
  exit 2
fi

if [[ "$mode" == update ]]; then
  mkdir -p "$(dirname "$OUT")"
fi

scratch="$(mktemp -d "$(dirname "$OUT")/.mxr-ipc-schema.XXXXXX")"
trap 'rm -rf "$scratch"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

if [[ "$mode" == check ]]; then
  cp "$OUT" "$scratch/before.json"
fi

cd "$REPO_ROOT"
cargo build --example dump_ipc_schema -p mxr-protocol --features openapi --locked --quiet >&2
target_dir="$(cargo metadata --locked --format-version 1 --no-deps | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')"
"$target_dir/debug/examples/dump_ipc_schema" > "$scratch/schema.json"

python3 - "$scratch/schema.json" <<'PY'
import json, sys

with open(sys.argv[1], "r", encoding="utf-8") as fh:
    doc = json.load(fh)

required = (
    "$schema",
    "$ref",
    "$defs",
    "protocol_version",
    "min_compatible_protocol_version",
    "framing",
    "max_frame_bytes",
    "transports",
)
missing = [key for key in required if key not in doc]
if missing:
    sys.stderr.write(f"[dump-ipc-schema] exporter output missing keys: {', '.join(missing)}\n")
    sys.exit(1)
PY

if [[ "$mode" == check ]]; then
  if ! cmp -s "$scratch/before.json" "$OUT"; then
    echo "[dump-ipc-schema] artifact changed during --check; retry from a stable input" >&2
    exit 1
  fi
  if ! cmp -s "$OUT" "$scratch/schema.json"; then
    echo "[dump-ipc-schema] stale artifact: $OUT. Run bash scripts/dump-ipc-schema.sh and commit sdks/ipc-schema.json." >&2
    diff -u "$OUT" "$scratch/schema.json" | head -n 80 >&2 || true
    exit 1
  fi
  echo "[dump-ipc-schema] current: $OUT"
else
  mv "$scratch/schema.json" "$OUT"
  echo "[dump-ipc-schema] wrote $OUT"
fi
