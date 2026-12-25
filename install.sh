#!/usr/bin/env bash
set -euo pipefail

REPO="${MXR_REPO:-planetaryescape/mxr}"
VERSION="${1:-latest}"
INSTALL_DIR="${MXR_INSTALL_DIR:-$HOME/.local/bin}"

os="$(uname -s)"
arch="$(uname -m)"

case "$os" in
  Darwin) platform="macos" ;;
  Linux) platform="linux" ;;
  *)
    echo "Unsupported OS: $os" >&2
    exit 1
    ;;
esac

case "$arch" in
  arm64|aarch64) target_arch="aarch64" ;;
  x86_64|amd64) target_arch="x86_64" ;;
  *)
    echo "Unsupported architecture: $arch" >&2
    exit 1
    ;;
esac

if [[ "$VERSION" == "latest" ]]; then
  latest_url="$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest")"
  tag="${latest_url##*/}"
  version="${tag#v}"
  archive="mxr-v${version}-${platform}-${target_arch}.tar.gz"
  url="https://github.com/${REPO}/releases/download/v${version}/${archive}"
else
  version="${VERSION#v}"
  archive="mxr-v${version}-${platform}-${target_arch}.tar.gz"
  url="https://github.com/${REPO}/releases/download/v${version}/${archive}"
fi

tmp_dir="$(mktemp -d)"
trap 'rm -rf "$tmp_dir"' EXIT

verify_checksum() {
  local archive="$1"
  local checksum_file="${archive}.sha256"

  if command -v sha256sum >/dev/null 2>&1; then
    (cd "$tmp_dir" && sha256sum -c "$checksum_file")
  elif command -v shasum >/dev/null 2>&1; then
    (cd "$tmp_dir" && shasum -a 256 -c "$checksum_file")
  else
    echo "Cannot verify checksum: install sha256sum or shasum" >&2
    exit 1
  fi
}

echo "Downloading $url"
curl -fsSL "$url" -o "$tmp_dir/$archive"
curl -fsSL "${url}.sha256" -o "$tmp_dir/$archive.sha256"
verify_checksum "$archive"

tar -xzf "$tmp_dir/$archive" -C "$tmp_dir"

mkdir -p "$INSTALL_DIR"
if [ -f "$tmp_dir/bin/mxr" ]; then
    install "$tmp_dir/bin/mxr-runtime" "$INSTALL_DIR/mxr-runtime"
    install "$tmp_dir/bin/mxr" "$INSTALL_DIR/mxr"
else
    install "$tmp_dir/mxr" "$INSTALL_DIR/mxr"
fi

# Companion executables ship in the same archive. They are installed when
# present so an older archive, which has only `mxr`, still installs cleanly.
for companion in mxr-mailmerge; do
    if [ -f "$tmp_dir/$companion" ]; then
        install "$tmp_dir/$companion" "$INSTALL_DIR/$companion"
        echo "Installed $companion to $INSTALL_DIR/$companion"
    fi
done

echo "Installed mxr to $INSTALL_DIR/mxr"

libdbus_install_command() {
  local as_root=""
  if [[ "$(id -u)" -ne 0 ]]; then
    as_root="sudo "
  fi
  if command -v apt-get >/dev/null 2>&1; then
    echo "${as_root}apt-get update && ${as_root}apt-get install -y libdbus-1-3"
  elif command -v dnf >/dev/null 2>&1; then
    echo "${as_root}dnf install -y dbus-libs"
  elif command -v zypper >/dev/null 2>&1; then
    echo "${as_root}zypper install -y libdbus-1-3"
  elif command -v pacman >/dev/null 2>&1; then
    echo "${as_root}pacman -S --needed dbus"
  fi
}

libdbus_is_missing() {
  local binary="$INSTALL_DIR/mxr"
  if [[ -f "$INSTALL_DIR/mxr-runtime" ]]; then
    binary="$INSTALL_DIR/mxr-runtime"
  fi
  [[ "$platform" == "linux" ]] || return 1
  command -v ldd >/dev/null 2>&1 || return 1
  local libraries
  libraries="$(ldd "$binary" 2>/dev/null || true)"
  [[ "$libraries" == *"libdbus-1.so.3 => not found"* ]]
}

if libdbus_is_missing; then
  install_command="$(libdbus_install_command)"
  {
    echo
    echo "mxr cannot start yet: this computer does not have the libdbus-1.so.3 library."
    if [[ -n "$install_command" ]]; then
      echo "Install it with:"
      echo "  $install_command"
    else
      echo "Install the package that provides libdbus-1.so.3."
    fi
    echo
  } >&2
fi

echo "Run: $INSTALL_DIR/mxr version"
