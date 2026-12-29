#!/bin/bash
set -euo pipefail
app="${MXR_APP:-/Applications/mxr.app}"
check_seconds="${MXR_CHECK_ONLY:-}"
for name in ${!MXR_@}; do unset "$name"; done
test_dir="$HOME/mxr-video-test"
key_service=mxr-video-gmail-oauth-key
key_account=token-key
port=42917
port_bytes=a5a7
web_data="$HOME/Library/WebKit/dev.planetaryescape.mxr/WebsiteData/Default"

if [ -z "$check_seconds" ] && pgrep -x mxr-desktop >/dev/null; then
  echo "mxr is open. Quit it with Cmd+Q, then run this again."
  exit 1
fi

if [ "${1:-}" = --delete ]; then
  if [ -e "$test_dir/data/mxr.db" ] && lsof -- "$test_dir/data/mxr.db" >/dev/null 2>&1; then
    echo "The test copy is still running. Quit it, then run this again."
    exit 1
  fi
  targets=()
  if [ -d "$test_dir" ]; then targets+=("$test_dir"); fi
  for origin in "$web_data"/*/*/origin; do
    [ -f "$origin" ] || continue
    if xxd -p "$origin" | tr -d '\n' | grep -Eq "^([0-9a-f]{2})*01${port_bytes}\$"; then
      targets+=("$(dirname "$origin")")
    fi
  done
  has_key=
  if security find-generic-password -s "$key_service" -a "$key_account" >/dev/null 2>&1; then has_key=1; fi
  echo "This deletes the test copy from this Mac for good:"
  for target in ${targets[@]+"${targets[@]}"}; do echo "  folder: $target"; done
  if [ -n "$has_key" ]; then echo "  Keychain item: $key_service ($key_account)"; fi
  if [ ${#targets[@]} -eq 0 ] && [ -z "$has_key" ]; then
    echo "  nothing, it is already gone"
    exit
  fi
  echo "It does not change your own mxr, your Gmail mail or mxr's access to Gmail."
  if [ "${2:-}" != --yes ]; then
    echo "Nothing is deleted yet. To delete, run: bash scripts/record-google-video.sh --delete --yes"
    exit
  fi
  for target in ${targets[@]+"${targets[@]}"}; do rm -r -- "$target"; done
  if [ -n "$has_key" ]; then security delete-generic-password -s "$key_service" -a "$key_account" >/dev/null; fi
  echo "Deleted."
  exit
fi

version="$(defaults read "$app/Contents/Info" CFBundleShortVersionString)"
if [ "$(printf '%s\n' 0.6.397 "$version" | sort -V | head -1)" != 0.6.397 ]; then
  echo "This Mac has mxr $version. Update mxr to 0.6.397 or later, then run this again."
  exit 1
fi
mkdir -p "$test_dir/config" "$test_dir/data" "$test_dir/run" "$test_dir/Applications"
if ! grep -qs '^\[accounts' "$test_dir/config/config.toml"; then
  printf '[general]\nsync_interval = 86400\n\n[bridge]\nport = %s\n' "$port" > "$test_dir/config/config.toml"
fi
export MXR_CONFIG_DIR="$test_dir/config" MXR_DATA_DIR="$test_dir/data"
export MXR_SOCKET_PATH="$test_dir/run/mxr.sock" MXR_INSTANCE=mxr-video
export EMAIL_TODOS_APP_DIR="$test_dir/Applications"
engine="$app/Contents/MacOS/mxr-engine"
trap '"$engine" web stop || true; "$engine" daemon stop --confirm' EXIT
if [ -n "$check_seconds" ]; then
  "$engine" web --session-json --no-open
  sleep "$check_seconds"
  exit
fi
echo "Test copy of mxr. Your own mail is not in it."
"$app/Contents/MacOS/mxr-desktop"
