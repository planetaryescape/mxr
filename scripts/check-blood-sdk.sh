#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

export PATH="$PATH:$HOME/.blood/bin:/opt/homebrew/opt/lld/bin"
if [[ -x "/opt/homebrew/opt/lld/bin/wasm-ld" && -z "${BLOOD_WASM_LD:-}" ]]; then
  export BLOOD_WASM_LD="/opt/homebrew/opt/lld/bin/wasm-ld"
fi

if ! command -v blood >/dev/null 2>&1; then
  echo "blood compiler not found in PATH or \$HOME/.blood/bin." >&2
  exit 1
fi

blood pkg fetch
blood check mxr_sdk
blood check mxr_sdk_live_test
blood check mxr_sdk_conformance_driver
blood check todos_native
blood lint mxr_sdk
blood lint mxr_sdk_live_test
blood lint mxr_sdk_conformance_driver
blood lint todos_native
blood test mxr_sdk
blood test todos_shared

if [[ "${MXR_BLOOD_SDK_SKIP_LIVE:-0}" == "1" ]]; then
  exit 0
fi

resolve_mxr_bin() {
  if [[ -n "${MXR_BIN:-}" && -x "${MXR_BIN}" ]]; then
    printf '%s\n' "$MXR_BIN"
    return 0
  fi
  for candidate in \
    "$repo_root/target-cli/debug/mxr" \
    "$repo_root/target-cli/release/mxr" \
    "$repo_root/target/debug/mxr" \
    "$repo_root/target/release/mxr" \
    "/opt/homebrew/bin/mxr" \
    "/usr/local/bin/mxr"; do
    if [[ -x "$candidate" ]]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  if command -v mxr >/dev/null 2>&1; then
    command -v mxr
    return 0
  fi
  return 1
}

mxr_bin="$(resolve_mxr_bin || true)"
if [[ -z "$mxr_bin" ]]; then
  echo "mxr binary not found for live daemon IPC verification; set MXR_BIN or build mxr." >&2
  exit 1
fi

tmp_dir="$(mktemp -d /tmp/mxr-blood-sdk-live.XXXXXX)"
daemon_pid=""
cleanup() {
  if [[ -n "$daemon_pid" ]] && kill -0 "$daemon_pid" 2>/dev/null; then
    kill "$daemon_pid" 2>/dev/null || true
    wait "$daemon_pid" 2>/dev/null || true
  fi
  rm -rf "$tmp_dir"
}
trap cleanup EXIT

cfg_dir="$tmp_dir/config"
data_dir="$tmp_dir/data"
sock_path="$tmp_dir/mxr.sock"
mkdir -p "$cfg_dir" "$data_dir"

MXR_INSTANCE="mxr-blood-sdk-live" \
MXR_CONFIG_DIR="$cfg_dir" \
MXR_DATA_DIR="$data_dir" \
MXR_SOCKET_PATH="$sock_path" \
MXR_KEYCHAIN="off" \
MXR_DAEMON_AUTOSTART="off" \
"$mxr_bin" daemon --foreground --no-bridge >"$tmp_dir/daemon.log" 2>&1 &
daemon_pid="$!"

ready=0
for _ in $(seq 1 100); do
  if [[ -S "$sock_path" ]]; then
    ready=1
    break
  fi
  if ! kill -0 "$daemon_pid" 2>/dev/null; then
    echo "mxr daemon exited before opening $sock_path:" >&2
    cat "$tmp_dir/daemon.log" >&2 || true
    exit 1
  fi
  sleep 0.1
done

if [[ "$ready" -ne 1 ]]; then
  echo "Timed out waiting for mxr daemon socket at $sock_path:" >&2
  cat "$tmp_dir/daemon.log" >&2 || true
  exit 1
fi

MXR_INSTANCE="mxr-blood-sdk-live" \
MXR_CONFIG_DIR="$cfg_dir" \
MXR_DATA_DIR="$data_dir" \
MXR_SOCKET_PATH="$sock_path" \
MXR_DAEMON_ADDR="unix://$sock_path" \
blood run mxr_sdk_live_test.main

if command -v node >/dev/null 2>&1; then
  driver_bin="$tmp_dir/mxr-blood-conformance-driver"
  blood build mxr_sdk_conformance_driver.main -o "$driver_bin"
  MXR_BIN="$mxr_bin" node sdks/conformance/runner.mjs run --driver "$driver_bin"
fi
