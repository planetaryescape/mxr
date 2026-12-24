#!/usr/bin/env bash
set -euo pipefail

REPO="${MXR_REPO:-planetaryescape/mxr}"
REF="${MXR_REF:-main}"
VERSION="${1:-latest}"

os="$(uname -s)"
arch="$(uname -m)"

case "$os" in
  Darwin) platform="macos" ;;
  Linux) platform="linux" ;;
  *)
    echo "Unsupported OS: $os (on Windows, download https://github.com/${REPO}/releases/latest/download/email-todos-windows-x86_64.zip)" >&2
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

install_macos_bundle() {
  local bundle_src="$1"
  local app_dir="${EMAIL_TODOS_APP_DIR:-}"
  if [[ -z "$app_dir" ]]; then
    if [[ -w "/Applications" ]]; then
      app_dir="/Applications"
    else
      app_dir="$HOME/Applications"
    fi
  fi
  mkdir -p "$app_dir"
  local dest="$app_dir/Email To-Dos.app"
  local stage="$app_dir/.Email To-Dos.app.new.$$"
  rm -rf "$stage"
  cp -R "$bundle_src" "$stage"
  xattr -dr com.apple.quarantine "$stage" 2>/dev/null || true
  rm -rf "$dest"
  mv "$stage" "$dest"
  echo "Installed Email To-Dos to $dest"
  echo "Launch: open \"$dest\""
}

install_linux_binary() {
  local bin_src="$1"
  local wgpu_src="${2:-}"
  local install_dir="${EMAIL_TODOS_INSTALL_DIR:-$HOME/.local/bin}"
  local lib_dir="${EMAIL_TODOS_LIB_DIR:-$HOME/.local/lib/email-todos}"
  mkdir -p "$install_dir"
  if [[ -n "$wgpu_src" && -f "$wgpu_src" ]]; then
    mkdir -p "$lib_dir"
    local stage_bin="$lib_dir/.email-todos.new.$$"
    local stage_lib="$lib_dir/.libwgpu_native.so.new.$$"
    local stage_link="$install_dir/.email-todos.link.$$"
    install -m 755 "$bin_src" "$stage_bin"
    install -m 644 "$wgpu_src" "$stage_lib"
    mv -f "$stage_lib" "$lib_dir/libwgpu_native.so"
    mv -f "$stage_bin" "$lib_dir/email-todos"
    ln -sfn "$lib_dir/email-todos" "$stage_link"
    mv -f "$stage_link" "$install_dir/email-todos"
  else
    local stage_bin="$install_dir/.email-todos.new.$$"
    install -m 755 "$bin_src" "$stage_bin"
    mv -f "$stage_bin" "$install_dir/email-todos"
  fi
  echo "Installed email-todos to $install_dir/email-todos"
  echo "Launch: $install_dir/email-todos"
}

prebuilt_installed=0

try_prebuilt_release() {
  [[ "${EMAIL_TODOS_FROM_SOURCE:-0}" == "1" ]] && return 0
  [[ -n "${EMAIL_TODOS_SRC_DIR:-}" ]] && return 0

  local tag
  if [[ "$VERSION" == "latest" ]]; then
    local latest_url
    latest_url="$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest" 2>/dev/null || true)"
    tag="${latest_url##*/}"
  else
    tag="v${VERSION#v}"
  fi
  [[ -z "$tag" || "$tag" == "latest" ]] && return 0

  if [[ "$platform" == "macos" && "$target_arch" == "aarch64" ]]; then
    local dmg_ver="${tag#v}"
    local dmg_name="email-todos-${dmg_ver}-macos-arm64.dmg"
    local dmg_url="https://github.com/${REPO}/releases/download/${tag}/${dmg_name}"
    if curl -fsSLI "$dmg_url" >/dev/null 2>&1; then
      echo "Downloading $dmg_url"
      curl -fsSL "$dmg_url" -o "$tmp_dir/$dmg_name"
      if curl -fsSLI "${dmg_url}.sha256" >/dev/null 2>&1; then
        curl -fsSL "${dmg_url}.sha256" -o "$tmp_dir/$dmg_name.sha256"
        verify_checksum "$dmg_name"
      fi
      local mount_dir="$tmp_dir/dmg-mount"
      mkdir -p "$mount_dir"
      hdiutil attach -nobrowse -readonly -mountpoint "$mount_dir" "$tmp_dir/$dmg_name" >/dev/null
      if [[ ! -d "$mount_dir/Email To-Dos.app" ]]; then
        hdiutil detach "$mount_dir" -quiet || true
        echo "Downloaded DMG does not contain Email To-Dos.app" >&2
        exit 1
      fi
      install_macos_bundle "$mount_dir/Email To-Dos.app"
      hdiutil detach "$mount_dir" -quiet || true
      prebuilt_installed=1
      return 0
    fi
  fi

  local archive="email-todos-${tag}-${platform}-${target_arch}.tar.gz"
  local url="https://github.com/${REPO}/releases/download/${tag}/${archive}"

  if ! curl -fsSLI "$url" >/dev/null 2>&1; then
    return 0
  fi

  echo "Downloading $url"
  curl -fsSL "$url" -o "$tmp_dir/$archive"
  curl -fsSL "${url}.sha256" -o "$tmp_dir/$archive.sha256"
  verify_checksum "$archive"
  tar -xzf "$tmp_dir/$archive" -C "$tmp_dir"

  if [[ "$platform" == "macos" ]]; then
    if [[ ! -d "$tmp_dir/Email To-Dos.app" ]]; then
      echo "Downloaded archive does not contain Email To-Dos.app" >&2
      exit 1
    fi
    install_macos_bundle "$tmp_dir/Email To-Dos.app"
    prebuilt_installed=1
    return 0
  elif [[ "$platform" == "linux" ]]; then
    if [[ ! -f "$tmp_dir/email-todos" ]]; then
      echo "Downloaded archive does not contain email-todos" >&2
      exit 1
    fi
    install_linux_binary "$tmp_dir/email-todos" "$tmp_dir/libwgpu_native.so"
    prebuilt_installed=1
    return 0
  fi
  return 0
}

find_blood() {
  if [[ -n "${BLOOD:-}" && -x "${BLOOD}" ]]; then
    printf '%s\n' "$BLOOD"
    return 0
  fi
  if command -v blood >/dev/null 2>&1; then
    command -v blood
    return 0
  fi
  local candidate
  for candidate in "$HOME/.blood/bin/blood" "$HOME/.local/bin/blood" "/opt/homebrew/bin/blood" "/usr/local/bin/blood"; do
    if [[ -x "$candidate" ]]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  return 1
}

check_mxr_note() {
  if ! command -v mxr >/dev/null 2>&1 && [[ ! -x "/opt/homebrew/bin/mxr" ]] && [[ ! -x "$HOME/.local/bin/mxr" ]]; then
    echo ""
    echo "Email To-Dos reads mail from a local or paired mxr daemon."
    if [[ "$platform" == "macos" ]]; then
      echo "Install mxr first: brew install planetaryescape/mxr/mxr"
    else
      echo "Install mxr first: curl -fsSL https://mxr.sh/install.sh | bash"
    fi
  fi
}

try_prebuilt_release
if [[ "$prebuilt_installed" == "1" ]]; then
  check_mxr_note
  exit 0
fi

blood_bin="$(find_blood || true)"
if [[ -z "$blood_bin" ]]; then
  echo "No prebuilt Email To-Dos archive is published for ${platform}-${target_arch} yet." >&2
  echo "Install Blood 0.0.22 from https://blood-lang.org/ and rerun this installer to build locally." >&2
  exit 1
fi

src_dir=""
if [[ -n "${EMAIL_TODOS_SRC_DIR:-}" ]]; then
  src_dir="$EMAIL_TODOS_SRC_DIR"
else
  tarball_url="https://github.com/${REPO}/archive/refs/heads/${REF}.tar.gz"
  echo "Fetching Email To-Dos source from ${REPO}@${REF}"
  curl -fsSL "$tarball_url" -o "$tmp_dir/repo.tar.gz"
  tar -xzf "$tmp_dir/repo.tar.gz" -C "$tmp_dir"
  repo_root="$(find "$tmp_dir" -mindepth 1 -maxdepth 1 -type d | head -n 1)"
  if [[ -d "$repo_root/apps/blood-todos" ]]; then
    src_dir="$repo_root/apps/blood-todos"
  elif [[ -d "$repo_root/clients/blood-todos" ]]; then
    src_dir="$repo_root/clients/blood-todos"
  else
    echo "Could not find Email To-Dos source in ${REPO}@${REF}." >&2
    exit 1
  fi
fi

echo "Building Email To-Dos with $blood_bin"
(cd "$src_dir" && BLOOD="$blood_bin" ./build.sh --release)

if [[ "$platform" == "macos" ]]; then
  install_macos_bundle "$src_dir/dist/Email To-Dos.app"
else
  install_linux_binary "$src_dir/dist/email-todos" "$src_dir/dist/libwgpu_native.so"
fi

check_mxr_note
