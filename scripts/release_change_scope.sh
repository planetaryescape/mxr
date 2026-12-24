#!/usr/bin/env bash

set -euo pipefail

base_ref="${1:-}"
head_ref="${2:-HEAD}"

emit_output() {
  local key="$1"
  local value="$2"
  if [[ -n "${GITHUB_OUTPUT:-}" ]]; then
    echo "${key}=${value}" >> "${GITHUB_OUTPUT}"
  fi
  echo "${key}=${value}"
}

if [[ -z "${base_ref}" ]]; then
  emit_output cli_changed true
  emit_output has_artifacts true
  emit_output packages_changed true
  exit 0
fi

changed_files="$(git diff --name-only "${base_ref}" "${head_ref}")"

relevant_diff() {
  local path="$1"
  local ignore_regex="$2"
  local diff_lines

  diff_lines="$(
    git diff --unified=0 "${base_ref}" "${head_ref}" -- "${path}" |
      awk '/^[+-]/ && !/^\+\+\+|^---/ {print}'
  )"

  [[ -z "${diff_lines}" ]] && return 1

  if printf '%s\n' "${diff_lines}" | grep -Eqv "${ignore_regex}"; then
    return 0
  fi

  return 1
}

cargo_toml_ignore='^[+-][[:space:]]*$|^[+-][[:space:]]*#|^[+-][[:space:]]*version([[:space:]]*=[[:space:]]*"[^"]+"|\.workspace[[:space:]]*=[[:space:]]*true)$|^[+-][[:space:]]*mxr-[^[:space:]=]+[[:space:]]*=[[:space:]]*\{[[:space:]]*path[[:space:]]*=[[:space:]]*"(core/[^"]+|sdks/rust)",[[:space:]]*version[[:space:]]*=[[:space:]]*"[^"]+".*\}$'
cargo_lock_ignore='^[+-][[:space:]]*$|^[+-][[:space:]]*version[[:space:]]*=[[:space:]]*"[^"]+"$'
package_json_ignore='^[+-][[:space:]]*"version":[[:space:]]*"[^"]+",?$'

cli_changed=false
packages_changed=false

while IFS= read -r path; do
  [[ -z "${path}" ]] && continue
  case "${path}" in
    core/*/Cargo.toml|sdks/rust/Cargo.toml|Cargo.toml|Cargo.lock)
      ;;
    packages/*|sdks/typescript/*)
      packages_changed=true
      ;;
    .github/workflows/release.yml|.github/workflows/release-please.yml|release-please-config.json|scripts/release_change_scope.sh)
      cli_changed=true
      ;;
    scripts/render_homebrew_formula.sh|packaging/homebrew/mxr.rb|scripts/publish_crates.sh|scripts/publish_workspace_crates.sh|scripts/verify_macos_dylibs.sh|scripts/generate_updater_manifest.sh)
      cli_changed=true
      ;;
    # The desktop app ships in the same release as the CLI archives, so a
    # change to it needs a release even when no CLI byte changed.
    clients/desktop/*|.github/workflows/desktop-signed.yml|scripts/render_homebrew_cask.sh|packaging/homebrew/mxr-desktop.rb)
      cli_changed=true
      ;;
    clients/blood-todos/*|sdks/blood/*|.github/workflows/blood-todos-dmg.yml|.github/workflows/blood-todos-linux.yml|.github/workflows/blood-todos-windows.yml)
      cli_changed=true
      ;;
    scripts/v1_launch_proof.sh|scripts/v1_launch_proof_cleanup.sh|scripts/verify-mailmerge-outcomes.py|scripts/s08c_headless_smoke.py|scripts/verify-archive-recovery.py)
      cli_changed=true
      ;;
    core/*|sdks/rust/*|vendor/*|.sqlx/*)
      cli_changed=true
      ;;
    clients/web/*)
      cli_changed=true
      ;;
  esac
done <<< "${changed_files}"

if relevant_diff "Cargo.toml" "${cargo_toml_ignore}"; then
  cli_changed=true
fi

if relevant_diff "Cargo.lock" "${cargo_lock_ignore}"; then
  cli_changed=true
fi

while IFS= read -r manifest; do
  [[ -z "${manifest}" ]] && continue
  if relevant_diff "${manifest}" "${cargo_toml_ignore}"; then
    cli_changed=true
    break
  fi
done < <(printf '%s\n' "${changed_files}" | grep -E '^(core/.+|sdks/rust)/Cargo\.toml$' || true)

has_artifacts=false
if [[ "${cli_changed}" == true ]]; then
  has_artifacts=true
fi

# A release commit (`release: prepare mxr X.Y.Z`) tagged as the head ref
# legitimately needs binaries even if the cargo diff against the previous
# tag contains only version bumps (e.g. when an earlier failed release
# already absorbed the feature changes). Force CLI artifacts in this case.
head_subject="$(git log -1 --pretty=%s "${head_ref}" 2>/dev/null || echo "")"
if printf '%s\n' "${head_subject}" | grep -Eq '^release: prepare mxr [0-9]+\.[0-9]+\.[0-9]+($|[[:space:]])'; then
  cli_changed=true
  has_artifacts=true
fi

emit_output cli_changed "${cli_changed}"
emit_output has_artifacts "${has_artifacts}"
emit_output packages_changed "${packages_changed}"
