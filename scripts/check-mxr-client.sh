#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

tsc_bin="./apps/web/node_modules/.bin/tsc"
esbuild_bin="./apps/web/node_modules/.bin/esbuild"

if [[ ! -x "$tsc_bin" || ! -x "$esbuild_bin" ]]; then
  echo "Install apps/web dependencies first (npm --prefix apps/web ci --ignore-scripts)." >&2
  exit 1
fi

"$tsc_bin" -p packages/mxr-client/tsconfig.json
"$tsc_bin" -p packages/mxr-client/tsconfig.browser.json
"$tsc_bin" -p packages/mxr-client/test/tsconfig.json

node --test packages/mxr-client/test/*.test.mjs

for entry in dist/index.js dist/errors.js dist/events.js dist/sse.js dist/workspace.js; do
  "$esbuild_bin" "packages/mxr-client/$entry" --bundle --platform=browser --format=esm --minify >/dev/null
done

if [[ "${MXR_CLIENT_SKIP_PUBLISH_LINT:-0}" != "1" ]]; then
  npx --yes publint@0.3.25 --strict packages/mxr-client
  npx --yes @arethetypeswrong/cli@0.18.6 --pack packages/mxr-client --profile esm-only
fi
