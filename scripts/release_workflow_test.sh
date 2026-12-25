#!/usr/bin/env bash
set -euo pipefail

workflow=".github/workflows/release.yml"

live_gmail_block="$(sed -n '/name: Run live Gmail release smoke/,/cargo test -p mxr --test integration live_gmail_e2e::/p' "$workflow")"
if ! grep -Fq 'skipping live provider smoke' <<<"$live_gmail_block"; then
    echo "Release workflow must skip live Gmail smoke when test credentials are missing." >&2
    exit 1
fi
if grep -Fq 'exit 1' <<<"$live_gmail_block"; then
    echo "Release workflow must not fail the release when live Gmail smoke credentials are missing." >&2
    exit 1
fi

apple_import_block="$(sed -n '/name: Import Apple Developer ID certificate/,/name: Sign CLI binaries/p' "$workflow")"
if ! grep -Fq 'macOS binary will be unsigned' <<<"$apple_import_block"; then
    echo "Release workflow must degrade to unsigned macOS binaries when Apple signing secrets are absent." >&2
    exit 1
fi
if grep -Fq 'required for macOS releases' <<<"$apple_import_block"; then
    echo "Release workflow must not require Apple signing secrets to publish release artifacts." >&2
    exit 1
fi

sign_block="$(sed -n '/name: Sign CLI binaries/,/name: Package CLI archive/p' "$workflow")"
if ! grep -Fq 'cannot sign without an identity name' <<<"$sign_block"; then
    echo "Release workflow must skip signing gracefully when APPLE_DEVELOPER_ID is absent." >&2
    exit 1
fi
if grep -Fq 'exit 1' <<<"$sign_block"; then
    echo "Release workflow must not fail when APPLE_DEVELOPER_ID is absent." >&2
    exit 1
fi
if ! grep -Fq 'bash scripts/codesign_retry.sh --force --options runtime --timestamp' <<<"$sign_block"; then
    echo "Release workflow must retry CLI codesign on Apple timestamp-server failures." >&2
    exit 1
fi

notary_block="$(sed -n '/name: Notarize macOS binary/,/name: Generate CLI SHA256 checksum/p' "$workflow")"
if ! grep -Fq "APPLE_CODESIGNED == 'true'" <<<"$notary_block"; then
    echo "Release workflow must only notarize binaries after codesigning succeeded." >&2
    exit 1
fi
if ! grep -Fq 'Notarization secrets not set' <<<"$notary_block"; then
    echo "Release workflow must skip notarization gracefully when Apple notarization secrets are absent." >&2
    exit 1
fi
if grep -Fq 'exit 1' <<<"$notary_block"; then
    echo "Release workflow must not fail when notarization secrets are absent." >&2
    exit 1
fi

# A release must stay a draft until its assets are attached: release-please makes
# the draft and release.yml publishes it only via the upload-then-publish script.
if ! grep -Fq '"draft": true' release-please-config.json || ! grep -Fq '"force-tag-creation": true' release-please-config.json; then
    echo "release-please must create releases as drafts and still create the tag." >&2
    exit 1
fi
if ! jq -e '."make-latest" == false and all(.packages[]; has("make-latest") | not)' release-please-config.json >/dev/null; then
    echo "release-please must never mark a release as Latest; only publish_github_release.sh may, once the app downloads are attached." >&2
    exit 1
fi
if grep -Fq 'softprops/action-gh-release' "$workflow"; then
    echo "Release workflow must publish through scripts/publish_github_release.sh, not an action that publishes before assets exist." >&2
    exit 1
fi
if ! grep -Fq 'scripts/publish_github_release.sh' "$workflow"; then
    echo "Release workflow must publish through scripts/publish_github_release.sh." >&2
    exit 1
fi

publish_job="$(sed -n '/^  github-release:/,/^  homebrew:/p' "$workflow")"
if ! grep -Fq "needs.desktop.result == 'success'" <<<"$publish_job" \
    || ! grep -Fq "needs.plan.outputs.has_artifacts != 'true' && needs.desktop.result == 'skipped'" <<<"$publish_job"; then
    echo "Artifact releases must require the desktop job before publishing; only artifact-free releases may skip it." >&2
    exit 1
fi
# shellcheck disable=SC2016 # literal workflow expression, not a shell variable
if ! grep -Fq 'group: release-publish-${{ github.ref }}' <<<"$publish_job" || ! grep -Fq 'cancel-in-progress: false' <<<"$publish_job"; then
    echo "github-release must serialize publishers per tag without cancelling one mid-upload." >&2
    exit 1
fi

# The tap update runs on Linux so a cancelled macOS runner cannot leave Homebrew a
# release behind. Only the install check, which pushes nothing, runs on macOS.
tap_job="$(sed -n '/^  homebrew:/,/^  homebrew-verify:/p' "$workflow")"
verify_job="$(sed -n '/^  homebrew-verify:/,$p' "$workflow")"
if [[ -z "$tap_job" ]] || [[ -z "$verify_job" ]]; then
    echo "Release workflow must define the homebrew tap job and the homebrew-verify job." >&2
    exit 1
fi
if grep -Fq 'macos-' <<<"$tap_job" || ! grep -Fq 'runs-on: ubuntu-24.04' <<<"$tap_job"; then
    echo "The homebrew tap job must run on the Linux runner, not macOS." >&2
    exit 1
fi
if ! grep -Fq 'git -C tap push origin HEAD:main' <<<"$tap_job"; then
    echo "The homebrew tap job must push the formula and cask." >&2
    exit 1
fi
if grep -Fq 'git -C tap push' <<<"$verify_job" || ! grep -Fq 'runs-on: macos-15' <<<"$verify_job"; then
    echo "The homebrew-verify job must run brew install on macos-15 and must not push to the tap." >&2
    exit 1
fi
if ! grep -Fq 'needs: [plan, homebrew]' <<<"$verify_job" || ! grep -Fq "needs.homebrew.outputs.has_cask == 'true'" <<<"$verify_job"; then
    echo "The homebrew-verify job must wait on the homebrew tap job and take the cask decision from its output." >&2
    exit 1
fi

desktop_workflow=".github/workflows/desktop-signed.yml"
if ! grep -Fq 'runs-on: [self-hosted, macOS, ARM64, mxr-builder]' "$desktop_workflow"; then
    echo "Desktop signed workflow must run on the self-hosted mxr-builder runner." >&2
    exit 1
fi
rust_home_line="$(grep -nF './.github/actions/self-hosted-rust-home' "$desktop_workflow" | head -n1 | cut -d: -f1 || true)"
toolchain_line="$(grep -nF 'dtolnay/rust-toolchain' "$desktop_workflow" | head -n1 | cut -d: -f1 || true)"
if [[ -z "$rust_home_line" ]] || [[ -z "$toolchain_line" ]] || (( rust_home_line >= toolchain_line )); then
    echo "Desktop signed workflow must run ./.github/actions/self-hosted-rust-home before dtolnay/rust-toolchain." >&2
    exit 1
fi
if grep -Fq 'Swatinem/rust-cache' "$workflow"; then
    echo "Release workflow runs on new tags and must not save tag-scoped Swatinem/rust-cache entries." >&2
    exit 1
fi
if grep -Fq 'Swatinem/rust-cache' "$desktop_workflow"; then
    echo "Desktop signed workflow must not run Swatinem/rust-cache on the self-hosted runner." >&2
    exit 1
fi
if grep -Fq 'cache: npm' "$workflow"; then
    echo "Release workflow runs on new tags and must not save tag-scoped npm caches." >&2
    exit 1
fi
if grep -Fq 'cache: npm' "$desktop_workflow"; then
    echo "Desktop signed workflow must not save tag-scoped npm caches on the self-hosted runner." >&2
    exit 1
fi

publish_packages_workflow=".github/workflows/publish-packages.yml"
if ! grep -Fq '"mxr-sdk-v*"' "$publish_packages_workflow" \
    || ! grep -Fq 'publish-npm:' "$publish_packages_workflow" \
    || ! grep -Fq 'id-token: write' "$publish_packages_workflow"; then
    echo "Publish Packages workflow must publish mxr-sdk-v* tags with OIDC provenance." >&2
    exit 1
fi

desktop_notary_block="$(sed -n '/name: Notarise and staple the dmg/,/name: Verify the signature/p' "$desktop_workflow")"
if [[ "$(grep -Fc 'xcrun notarytool submit "$DMG"' <<<"$desktop_notary_block")" -ne 1 ]] \
    || ! grep -Fq "if: env.NOTARIZED == 'true'" <<<"$desktop_notary_block" \
    || ! grep -Fq -- '--key "$NOTARIZE_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER"' <<<"$desktop_notary_block" \
    || ! grep -Fq -- '--wait' <<<"$desktop_notary_block" \
    || ! grep -Fq 'bash scripts/staple_dmg.sh "$DMG"' <<<"$desktop_notary_block"; then
    echo "Desktop notarization must retain one submit/wait and use the bounded stapling helper." >&2
    exit 1
fi
spec_lint_block="$(sed -n '/^  spec-lint:/,$p' .github/workflows/openapi-conformance.yml)"
if ! grep -Fq 'timeout-minutes: 20' <<<"$spec_lint_block" \
    || ! grep -Fq 'run: python3 scripts/openapi_schemathesis_lint.py .openapi/spec.json' <<<"$spec_lint_block" \
    || ! grep -Fq 'schemathesis run --dry-run --validate-schema=true' scripts/openapi_schemathesis_lint.py; then
    echo "OpenAPI spec lint must retain validation with a 20-minute job timeout." >&2
    exit 1
fi
bash scripts/staple_dmg_test.sh
bash scripts/blood_todos_build_test.sh
bash scripts/codesign_retry_test.sh

desktop_stage_block="$(sed -n '/name: Stage bundled engine binaries/,/name: Build the dmg/p' "$desktop_workflow")"
desktop_build_block="$(sed -n '/name: Build the dmg/,/name: Sign the dmg if the build left it unsigned/p' "$desktop_workflow")"
desktop_sign_dmg_block="$(sed -n '/name: Sign the dmg if the build left it unsigned/,/name: Notarise and staple the dmg/p' "$desktop_workflow")"
if ! grep -Fq 'bash scripts/codesign_retry.sh --force --options runtime --timestamp' <<<"$desktop_stage_block"; then
    echo "Desktop signed workflow must retry sidecar codesign on Apple timestamp-server failures." >&2
    exit 1
fi
if ! grep -Fq 'bash "$GITHUB_WORKSPACE/scripts/with_codesign_retry.sh"' <<<"$desktop_build_block" \
    || ! grep -Fq 'npx tauri build --target "${TARGET_TRIPLE}" --bundles app,dmg' <<<"$desktop_build_block"; then
    echo "Desktop signed workflow must wrap tauri build so Tauri codesign retries Apple timestamp-server failures." >&2
    exit 1
fi
if ! grep -Fq 'bash scripts/codesign_retry.sh --force --timestamp --keychain "$KEYCHAIN_PATH" --sign "$APPLE_SIGNING_IDENTITY" "$DMG"' <<<"$desktop_sign_dmg_block"; then
    echo "Desktop signed workflow must retry DMG codesign on Apple timestamp-server failures." >&2
    exit 1
fi

build_cross_block="$(sed -n '/name: Build (cross)/,/name: Build (native)/p' "$workflow")"
build_native_block="$(sed -n '/name: Build (native)/,/name: Verify macOS dynamic libraries/p' "$workflow")"
macos_dylib_block="$(sed -n '/name: Verify macOS dynamic libraries/,/name: SPA embedded in release binary/p' "$workflow")"
desktop_verify_block="$(sed -n '/name: Verify the signature/,/name: Checksum/p' "$desktop_workflow")"

if ! grep -Fq 'PCRE2_SYS_STATIC: "1"' <<<"$build_cross_block" \
    || ! grep -Fq 'PCRE2_SYS_STATIC: "1"' <<<"$build_native_block"; then
    echo "Release workflow must force static pcre2 linking via PCRE2_SYS_STATIC=1 in both cross and native build steps." >&2
    exit 1
fi
if ! grep -Fq "matrix.platform_family == 'macos'" <<<"$macos_dylib_block" \
    || ! grep -Fq 'bash scripts/verify_macos_dylibs.sh' <<<"$macos_dylib_block"; then
    echo "Release workflow must verify macOS dynamic libraries with scripts/verify_macos_dylibs.sh." >&2
    exit 1
fi
if ! grep -Fq 'bash scripts/verify_macos_dylibs.sh' <<<"$desktop_verify_block"; then
    echo "Desktop signed workflow must verify macOS dynamic libraries inside Verify the signature." >&2
    exit 1
fi
if ! grep -Fq 'mxr-desktop" --version' <<<"$desktop_verify_block"; then
    echo "Desktop signed workflow must compare the app's own version with the release inside Verify the signature." >&2
    exit 1
fi

dylib_tmp="$(mktemp -d)"
trap 'rm -rf "$dylib_tmp"' EXIT
touch "$dylib_tmp/good-bin" "$dylib_tmp/fat-bin" "$dylib_tmp/bad-bin"
cat > "$dylib_tmp/mock-otool" <<'EOF'
#!/usr/bin/env bash
case "$2" in
  *good-bin)
    printf '%s:\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0, current version 1351.0.0)\n\t/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation (compatibility version 300.0.0, current version 3000.0.0)\n' "$2"
    ;;
  *fat-bin)
    printf '%s (architecture x86_64):\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0, current version 1351.0.0)\n%s (architecture arm64):\n\t/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation (compatibility version 300.0.0, current version 3000.0.0)\n' "$2" "$2"
    ;;
  *bad-bin)
    printf '%s:\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0, current version 1351.0.0)\n\t/opt/homebrew/opt/pcre2/lib/libpcre2-8.0.dylib (compatibility version 17.0.0, current version 17.1.0)\n' "$2"
    ;;
esac
EOF
chmod +x "$dylib_tmp/mock-otool"
OTOOL_BIN="$dylib_tmp/mock-otool" bash scripts/verify_macos_dylibs.sh "$dylib_tmp/good-bin" "$dylib_tmp/fat-bin" >/dev/null
if OTOOL_BIN="$dylib_tmp/mock-otool" bash scripts/verify_macos_dylibs.sh "$dylib_tmp/bad-bin" >/dev/null 2>&1; then
    echo "verify_macos_dylibs.sh must reject binaries linked to /opt/homebrew dylibs." >&2
    exit 1
fi

if ! grep -Fq 'x86_64-apple-darwin' "$workflow" \
    || ! grep -Fq 'desktop-intel:' "$workflow" \
    || ! grep -Fq 'scripts/generate_updater_manifest.sh' "$workflow"; then
    echo "Release workflow must build Intel Mac artifacts and generate latest.json updater manifest." >&2
    exit 1
fi
if ! grep -Fq 'TAURI_SIGNING_PRIVATE_KEY' "$desktop_workflow"; then
    echo "Desktop signed workflow must pass TAURI_SIGNING_PRIVATE_KEY for signed updater artifacts." >&2
    exit 1
fi

manifest_dir="$dylib_tmp/artifacts"
mkdir -p "$manifest_dir"
printf 'arm-bytes' > "$manifest_dir/mxr-desktop-0.6.297-aarch64.app.tar.gz"
printf 'arm-sig-data\n' > "$manifest_dir/mxr-desktop-0.6.297-aarch64.app.tar.gz.sig"
printf 'x64-bytes' > "$manifest_dir/mxr-desktop-0.6.297-x86_64.app.tar.gz"
printf 'x64-sig-data\n' > "$manifest_dir/mxr-desktop-0.6.297-x86_64.app.tar.gz.sig"
bash scripts/generate_updater_manifest.sh "0.6.297" "$manifest_dir" "$manifest_dir/latest.json" >/dev/null
if ! jq -e '
    .version == "0.6.297"
    and .platforms["darwin-aarch64"].signature == "arm-sig-data"
    and (.platforms["darwin-aarch64"].url | endswith("/v0.6.297/mxr-desktop-0.6.297-aarch64.app.tar.gz"))
    and .platforms["darwin-x86_64"].signature == "x64-sig-data"
    and (.platforms["darwin-x86_64"].url | endswith("/v0.6.297/mxr-desktop-0.6.297-x86_64.app.tar.gz"))
' "$manifest_dir/latest.json" >/dev/null; then
    echo "generate_updater_manifest.sh produced an invalid per-platform latest.json mapping." >&2
    cat "$manifest_dir/latest.json" >&2
    exit 1
fi

crates_io_job="$(sed -n '/^  crates-io:/,/^  homebrew:/p' "$workflow")"
if [[ -z "$crates_io_job" ]]; then
    echo "Release workflow must define the crates-io publish job." >&2
    exit 1
fi

if grep -Fq 'SCCACHE_GHA_ENABLED' "$workflow"; then
    echo "Release workflow must not store compiler output in the tag-scoped Actions cache." >&2
    exit 1
fi
build_job="$(sed -n '/^  build-binaries:/,/^  desktop:/p' "$workflow")"
if ! grep -Fq "RUSTC_WRAPPER: \${{ matrix.platform_family == 'macos' && 'sccache' || '' }}" <<<"$build_job"; then
    echo "Release Mac builds must use the runner's compiler cache, and Linux builds must not." >&2
    exit 1
fi
if ! grep -A1 -F 'mozilla-actions/sccache-action' <<<"$build_job" | grep -Fq "if: matrix.platform_family == 'macos'"; then
    echo "Release builds must install sccache on the Macs only." >&2
    exit 1
fi
if ! grep -Fq 'bash scripts/verify_release_binary.sh' <<<"$build_job"; then
    echo "Release Mac builds use a compiler cache that lasts between releases, so they must check the engine's version and web app." >&2
    exit 1
fi
bash scripts/verify_release_binary_test.sh
rust_home_action=".github/actions/self-hosted-rust-home/action.yml"
if ! grep -Fq 'SCCACHE_DIR=$home/sccache' "$rust_home_action"; then
    echo "The self-hosted runner must keep its compiler cache in its own folder, apart from the developer's." >&2
    exit 1
fi

formula_dir="$dylib_tmp/formula-artifacts"
mkdir -p "$formula_dir"
printf 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  mxr-v0.6.369-macos-aarch64.tar.gz\n' > "$formula_dir/mxr-v0.6.369-macos-aarch64.tar.gz.sha256"
printf 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb  mxr-v0.6.369-macos-x86_64.tar.gz\n' > "$formula_dir/mxr-v0.6.369-macos-x86_64.tar.gz.sha256"
printf 'cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc  mxr-v0.6.369-linux-x86_64.tar.gz\n' > "$formula_dir/mxr-v0.6.369-linux-x86_64.tar.gz.sha256"
rendered_formula="$dylib_tmp/mxr.rb"
bash scripts/render_homebrew_formula.sh "0.6.369" "$formula_dir" "$rendered_formula"
if grep -Eq '^[[:space:]]*version "' "$rendered_formula"; then
    echo "Rendered Homebrew formula must not set a redundant version field." >&2
    exit 1
fi
if ! grep -Fq 'license any_of: ["MIT", "Apache-2.0"]' "$rendered_formula"; then
    echo "Rendered Homebrew formula must use valid SPDX any_of license syntax." >&2
    exit 1
fi
for expected in \
    'releases/download/v0.6.369/mxr-v0.6.369-macos-aarch64.tar.gz' \
    'releases/download/v0.6.369/mxr-v0.6.369-macos-x86_64.tar.gz' \
    'releases/download/v0.6.369/mxr-v0.6.369-linux-x86_64.tar.gz' \
    'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa' \
    'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb' \
    'cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc'; do
    if ! grep -Fq "$expected" "$rendered_formula"; then
        echo "Rendered Homebrew formula is missing expected content: $expected" >&2
        exit 1
    fi
done

echo "release_workflow_test: ok"
