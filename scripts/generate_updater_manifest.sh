#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 3 ]]; then
  echo "usage: $0 <version> <artifacts-dir> <output-json>" >&2
  exit 2
fi

version="${1#v}"
artifacts_dir="$2"
output_json="$3"

if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
  echo "invalid version: $version" >&2
  exit 1
fi

arm_tar="mxr-desktop-${version}-aarch64.app.tar.gz"
arm_sig="${arm_tar}.sig"
x64_tar="mxr-desktop-${version}-x86_64.app.tar.gz"
x64_sig="${x64_tar}.sig"

for required in "$arm_tar" "$arm_sig" "$x64_tar" "$x64_sig"; do
  if [[ ! -s "${artifacts_dir}/${required}" ]]; then
    echo "missing updater artifact: ${artifacts_dir}/${required}" >&2
    exit 1
  fi
done

pub_date="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
mkdir -p "$(dirname "$output_json")"

python3 - "$version" "$pub_date" "$artifacts_dir" "$output_json" "$arm_tar" "$arm_sig" "$x64_tar" "$x64_sig" <<'PY'
import json, pathlib, sys

version, pub_date, artifacts_dir, output_json, arm_tar, arm_sig, x64_tar, x64_sig = sys.argv[1:]
base_dir = pathlib.Path(artifacts_dir)
base_url = f"https://github.com/planetaryescape/mxr/releases/download/v{version}"

arm_signature = (base_dir / arm_sig).read_text(encoding="utf-8").strip()
x64_signature = (base_dir / x64_sig).read_text(encoding="utf-8").strip()
if not arm_signature or not x64_signature:
    raise SystemExit("empty updater signature")

manifest = {
    "version": version,
    "notes": f"mxr v{version}",
    "pub_date": pub_date,
    "platforms": {
        "darwin-aarch64": {
            "signature": arm_signature,
            "url": f"{base_url}/{arm_tar}",
        },
        "darwin-x86_64": {
            "signature": x64_signature,
            "url": f"{base_url}/{x64_tar}",
        },
    },
}

pathlib.Path(output_json).write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
PY

echo "generate_updater_manifest: ok (${output_json})"
