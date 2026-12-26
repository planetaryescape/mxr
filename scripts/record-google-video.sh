#!/bin/bash
set -euo pipefail
app="${MXR_APP:-/Applications/mxr.app}"
test_dir="$HOME/mxr-video-test"
version="$(defaults read "$app/Contents/Info" CFBundleShortVersionString)"
if [ "$(printf '%s\n' 0.6.397 "$version" | sort -V | head -1)" != 0.6.397 ]; then
  echo "This Mac has mxr $version. Update mxr to 0.6.397 or later, then run this again."
  exit 1
fi
if [ -z "${MXR_CHECK_ONLY:-}" ] && pgrep -x mxr-desktop >/dev/null; then
  echo "mxr is open. Quit it with Cmd+Q, then run this again."
  exit 1
fi
mkdir -p "$test_dir/config" "$test_dir/data" "$test_dir/run"
[ -f "$test_dir/config/config.toml" ] || printf '[bridge]\nport = 42917\n' > "$test_dir/config/config.toml"
export MXR_CONFIG_DIR="$test_dir/config" MXR_DATA_DIR="$test_dir/data"
export MXR_SOCKET_PATH="$test_dir/run/mxr.sock" MXR_INSTANCE=mxr-video MXR_KEYCHAIN=off
if [ -n "${MXR_CHECK_ONLY:-}" ]; then
  exec "$app/Contents/MacOS/mxr-engine" web --session-json --no-open
fi
echo "Test copy of mxr. Your own mail is not in it."
"$app/Contents/MacOS/mxr-desktop"
