#!/usr/bin/env bash
# Publish the Rust SDK (mxr-sdk) and the crates it is built from.
#
# Usage:
#   scripts/publish_crates.sh --dry-run   # package and build, upload nothing
#   scripts/publish_crates.sh             # upload the versions crates.io lacks
#
# The five crates share one version and no stable API between them, so the
# uploaded manifests pin each other exactly. The pins are written into a
# temporary copy of the workspace; this checkout does not change.

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
crates=(mxr-core mxr-transport mxr-config mxr-protocol mxr-sdk)

dry_run=false
if [[ "${1:-}" == "--dry-run" ]]; then
  dry_run=true
  shift
fi
if [[ $# -gt 0 ]]; then
  echo "usage: publish_crates.sh [--dry-run]" >&2
  exit 2
fi

if [[ "${dry_run}" == false && -n "$(git -C "${root}" status --porcelain)" ]]; then
  echo "commit or remove local changes before publishing" >&2
  exit 1
fi

version="$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "${root}/Cargo.toml")"
if [[ ! "${version}" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "cannot read the workspace version from Cargo.toml" >&2
  exit 1
fi

is_published() {
  local status
  status="$(curl -sS --retry 3 -o "${work}/index" -w '%{http_code}' \
    "https://index.crates.io/${1:0:2}/${1:2:2}/$1")"
  case "${status}" in
    200) grep -qF "\"vers\":\"${version}\"" "${work}/index" ;;
    404) return 1 ;;
    *)
      echo "crates.io index answered ${status} for $1" >&2
      exit 1
      ;;
  esac
}

work="$(mktemp -d "${root}/.publish-crates.XXXXXX")"
trap 'rm -rf "${work}"' EXIT

selected=()
for crate in "${crates[@]}"; do
  if [[ "${dry_run}" == false ]] && is_published "${crate}"; then
    echo "${crate} ${version} is already on crates.io"
  else
    selected+=(-p "${crate}")
  fi
done
if [[ ${#selected[@]} -eq 0 ]]; then
  exit 0
fi

mkdir "${work}/src"
git -C "${root}" ls-files -z | tar -C "${root}" --null -T - -cf - | tar -C "${work}/src" -xf -
for crate in "${crates[@]}"; do
  case "${crate}" in
    mxr-sdk) rel_path="sdks/rust" ;;
    *) rel_path="crates/${crate#mxr-}" ;;
  esac
  line="${crate} = { path = \"${rel_path}\", version = \""
  if ! grep -qF "${line}" "${work}/src/Cargo.toml"; then
    echo "Cargo.toml has no workspace dependency line for ${crate}" >&2
    exit 1
  fi
  sed -i.bak "s|^\(${line}\)[^\"]*\"|\1=${version}\"|" "${work}/src/Cargo.toml"
done

cd "${work}/src"
flags=(--locked --allow-dirty)
if [[ "${dry_run}" == true ]]; then
  flags+=(--dry-run)
fi
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-${root}/target-cli/publish}"
cargo publish "${flags[@]}" "${selected[@]}"
