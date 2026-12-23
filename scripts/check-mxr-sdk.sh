#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

tsc_bin="./clients/web/node_modules/.bin/tsc"
esbuild_bin="./clients/web/node_modules/.bin/esbuild"

if [[ ! -x "$tsc_bin" || ! -x "$esbuild_bin" ]]; then
  echo "Install clients/web dependencies first (npm --prefix clients/web ci --ignore-scripts)." >&2
  exit 1
fi

"$tsc_bin" -p sdks/typescript/tsconfig.json
"$tsc_bin" -p sdks/typescript/tsconfig.browser.json
"$tsc_bin" -p sdks/typescript/test/tsconfig.json

node --test sdks/typescript/test/*.test.mjs

for entry in dist/index.js dist/errors.js dist/events.js dist/sse.js dist/workspace.js dist/workflows.js dist/testing.js; do
  "$esbuild_bin" "sdks/typescript/$entry" --bundle --platform=browser --format=esm --minify >/dev/null
done

if [[ "${MXR_SDK_SKIP_PUBLISH_LINT:-${MXR_CLIENT_SKIP_PUBLISH_LINT:-0}}" != "1" ]]; then
  npx --yes publint@0.3.25 --strict sdks/typescript
  npx --yes @arethetypeswrong/cli@0.18.6 --pack sdks/typescript --profile esm-only
fi
