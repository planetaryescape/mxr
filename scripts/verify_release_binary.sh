#!/usr/bin/env bash

set -euo pipefail

if [[ "$#" -ne 3 ]]; then
    echo "usage: $0 <mxr-binary> <version> <web-index.html>" >&2
    exit 2
fi

binary="$1"
version="$2"
index="$3"

if ! LC_ALL=C grep -aqF "${version} (Mixer)" "$binary"; then
    echo "::error ::${binary} was not compiled for ${version}. The compiler cache may have returned an older engine."
    exit 1
fi

bundle="$(grep -oE '/assets/index-[A-Za-z0-9_-]+\.js' "$index" | head -n1 || true)"
if [[ -z "$bundle" ]]; then
    echo "::error ::${index} names no web bundle, so the embedded web app cannot be checked."
    exit 1
fi
if ! LC_ALL=C grep -aqF "$bundle" "$binary"; then
    echo "::error ::${binary} does not embed ${bundle}. The compiler cache may have returned an older web app."
    exit 1
fi

echo "${binary} is ${version} and embeds ${bundle}"
