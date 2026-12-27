#!/usr/bin/env bash

set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

index="$tmp/index.html"
echo '<script type="module" src="/assets/index-New_1-a.js"></script>' >"$index"

binary() {
    printf '\x00\xcf\xfa%s (Mixer)\x00\xff%s\x00' "$1" "$2" >"$tmp/mxr"
}

verify() {
    bash scripts/verify_release_binary.sh "$tmp/mxr" 1.2.3 "$index" >"$tmp/log" 2>&1
}

binary 1.2.3 /assets/index-New_1-a.js
verify || { cat "$tmp/log" >&2; exit 1; }

binary 1.2.2 /assets/index-New_1-a.js
if verify; then
    echo "verify_release_binary_test: an engine from the previous release must fail" >&2
    exit 1
fi

binary 1.2.3 /assets/index-Old_1-a.js
if verify; then
    echo "verify_release_binary_test: a web app from an earlier build must fail" >&2
    exit 1
fi

binary 1.2.3 /assets/index-New_1-a.js
echo '<p>not built</p>' >"$index"
if verify; then
    echo "verify_release_binary_test: an index with no bundle must fail" >&2
    exit 1
fi

echo "verify_release_binary_test: ok"
