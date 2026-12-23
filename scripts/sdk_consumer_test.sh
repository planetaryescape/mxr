#!/usr/bin/env bash

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="$(mktemp -d)"
trap 'rm -rf "${app}"' EXIT

mkdir -p "${app}/src" "${app}/home" "${app}/run"
cp "${root}/Cargo.lock" "${app}/Cargo.lock"
cat > "${app}/Cargo.toml" <<TOML
[package]
name = "sdk-consumer"
version = "0.0.0"
edition = "2021"

[workspace]

[dependencies]
mxr-client = { path = "${root}/crates/client" }
tokio = { version = "1", features = ["macros", "rt"] }
TOML
cat > "${app}/src/main.rs" <<'RUST'
#[tokio::main(flavor = "current_thread")]
async fn main() {
    match mxr_client::Mxr::connect().await {
        Ok(_) => println!("connected"),
        Err(error) => println!("{error}"),
    }
}
RUST

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-${root}/target-cli/sdk-consumer}"
cargo build --quiet --manifest-path "${app}/Cargo.toml"
output="$(env -u MXR_INSTANCE -u MXR_SOCKET_PATH -u MXR_CONFIG_DIR -u MXR_DATA_DIR \
  -u XDG_CONFIG_HOME -u XDG_DATA_HOME \
  HOME="${app}/home" XDG_RUNTIME_DIR="${app}/run" MXR_DAEMON_AUTOSTART=0 \
  "${CARGO_TARGET_DIR}/debug/sdk-consumer")"
if [[ "${output}" != *"/mxr/mxr.sock"* ]]; then
  echo "a debug build that uses mxr-client must look for the installed mxr, got: ${output}" >&2
  exit 1
fi
echo "sdk_consumer_test: ok"
