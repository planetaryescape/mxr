#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

docker run --rm -i --platform linux/amd64 \
  -v "$repo_root/install.sh:/install.sh:ro" \
  ubuntu:24.04 bash -s <<'CONTAINER'
set -euo pipefail

fail() {
  echo "install_linux_test: $1" >&2
  exit 1
}

apt-get update -qq
DEBIAN_FRONTEND=noninteractive apt-get install -y -qq curl ca-certificates >/dev/null 2>&1

mxr="$HOME/.local/bin/mxr"
message="mxr cannot start yet: this computer does not have the libdbus-1.so.3 library."

bash /install.sh >/tmp/first.out 2>/tmp/first.err || fail "the install script failed without libdbus"
cat /tmp/first.err
if "$mxr" version >/dev/null 2>&1; then
  fail "mxr started without libdbus, so this test no longer covers the missing library"
fi
grep -Fxq "$message" /tmp/first.err || fail "the install script did not report the missing library"

command="$(grep -A1 -Fx 'Install it with:' /tmp/first.err | tail -n 1)"
[[ -n "${command// /}" ]] || fail "the install script did not print an install command"
DEBIAN_FRONTEND=noninteractive bash -euo pipefail -c "$command" >/dev/null 2>&1 || fail "the printed command failed: $command"
"$mxr" version || fail "mxr did not start after the printed command"

bash /install.sh >/tmp/second.out 2>/tmp/second.err || fail "the install script failed with libdbus"
if grep -Fq "$message" /tmp/second.err; then
  fail "the install script reported a library that is installed"
fi
CONTAINER

echo "install_linux_test: ok"
