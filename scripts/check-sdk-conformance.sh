#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

tsc_bin="./apps/web/node_modules/.bin/tsc"
if [[ ! -x "$tsc_bin" ]]; then
  echo "Install apps/web dependencies first (npm --prefix apps/web ci --ignore-scripts)." >&2
  exit 1
fi

"$tsc_bin" -p sdks/typescript/tsconfig.json

mxr_bin="${MXR_BIN:-${repo_root}/target-cli/debug/mxr}"
if [[ ! -x "$mxr_bin" ]]; then
  echo "Building mxr daemon binary..." >&2
  cargo build --locked -p mxr
  mxr_bin="${repo_root}/target-cli/debug/mxr"
fi
export MXR_BIN="$mxr_bin"

driver_target_dir="${CARGO_TARGET_DIR:-${repo_root}/target-cli}"
driver_stage="${driver_target_dir}/sdk-conformance-driver-stage"
mkdir -p "${driver_stage}/src"
cp "${repo_root}/Cargo.lock" "${driver_stage}/Cargo.lock"
sed "s|path = \"../../../rust\"|path = \"${repo_root}/sdks/rust\"|" \
  "${repo_root}/sdks/conformance/drivers/rust/Cargo.toml" > "${driver_stage}/Cargo.toml"
cp "${repo_root}/sdks/conformance/drivers/rust/src/main.rs" "${driver_stage}/src/main.rs"

echo "Building Rust SDK conformance driver..." >&2
CARGO_TARGET_DIR="$driver_target_dir" cargo build --quiet --manifest-path "${driver_stage}/Cargo.toml"
rust_driver_bin="${driver_target_dir}/debug/mxr-sdk-conformance-driver"

echo "Running SDK conformance suite against Rust IPC driver..."
node sdks/conformance/runner.mjs run --driver "$rust_driver_bin"

echo "Running SDK conformance suite against TypeScript HTTP driver..."
node sdks/conformance/runner.mjs run --driver "node sdks/conformance/drivers/ts-http.mjs"

echo "Running SDK conformance suite against TypeScript Node IPC driver..."
node sdks/conformance/runner.mjs run --driver "node sdks/conformance/drivers/ts-ipc.mjs"
