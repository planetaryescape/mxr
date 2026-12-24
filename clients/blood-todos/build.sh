#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
repo_root="$(cd "$here/../.." && pwd)"
cd "$here"

release_flags=()
build_dmg=0
no_dmg=0
no_web=0
app_version="0.1.0"
while [[ $# -gt 0 ]]; do
    case "$1" in
        --release) release_flags=(--release --opt z --lto thin); build_dmg=1; shift ;;
        --dmg) build_dmg=1; shift ;;
        --no-dmg) no_dmg=1; shift ;;
        --no-web) no_web=1; shift ;;
        --version) app_version="${2#v}"; shift 2 ;;
        *) shift ;;
    esac
done
if [[ "${BLOOD_RELEASE:-0}" == "1" ]]; then
    release_flags=(--release --opt z --lto thin)
    build_dmg=1
fi
if [[ "$no_dmg" == "1" ]]; then
    build_dmg=0
fi

export PATH="$HOME/.blood/bin:/opt/homebrew/opt/lld/bin:$PATH"
if [[ -x "/opt/homebrew/opt/lld/bin/wasm-ld" && -z "${BLOOD_WASM_LD:-}" ]]; then
    export BLOOD_WASM_LD="/opt/homebrew/opt/lld/bin/wasm-ld"
fi
os_name="$(uname -s)"
if [[ "$os_name" == "Linux" && -z "${BLOOD_CC:-}" && -x "$here/packaging/blood-cc-linux.sh" ]]; then
    export BLOOD_CC="$here/packaging/blood-cc-linux.sh"
fi

blood pkg lock --offline 2>/dev/null || blood pkg lock
blood check
blood test

if [[ "$os_name" == "Darwin" ]]; then
    blood build todos_native.main ${release_flags[@]+"${release_flags[@]}"} -o dist/email-todos-macos

    app_dir="dist/Email To-Dos.app"
    rm -rf "$app_dir"
    mkdir -p "$app_dir/Contents/MacOS" "$app_dir/Contents/Resources"
    cp dist/email-todos-macos "$app_dir/Contents/MacOS/email-todos-macos"

    if [[ -f packaging/AppIcon.icns ]]; then
        cp packaging/AppIcon.icns "$app_dir/Contents/Resources/AppIcon.icns"
    fi

    cat > "$app_dir/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>email-todos-macos</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>com.bhekani.mxr.blood-todos</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Email To-Dos</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${app_version}</string>
  <key>CFBundleVersion</key>
  <string>${app_version}</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.productivity</string>
  <key>LSMinimumSystemVersion</key>
  <string>15.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
EOF
    printf 'Built native macOS app: %s\n' "$here/$app_dir"
    if [[ "$build_dmg" == "1" && -x "$here/packaging/build-dmg.sh" ]]; then
        "$here/packaging/build-dmg.sh" --app "$here/$app_dir"
    fi
else
    blood build todos_native.main ${release_flags[@]+"${release_flags[@]}"} -o dist/email-todos
    if [[ "$os_name" == "Linux" ]]; then
        wgpu_so=""
        for cand in "${WGPU_LIB_DIR:-}/libwgpu_native.so" "/usr/local/lib/libwgpu_native.so" "/usr/lib/libwgpu_native.so"; do
            if [[ -f "$cand" ]]; then
                wgpu_so="$cand"
                break
            fi
        done
        if [[ -n "$wgpu_so" ]]; then
            cp -f "$wgpu_so" dist/libwgpu_native.so
            if command -v patchelf >/dev/null 2>&1; then
                patchelf --set-rpath '$ORIGIN' dist/email-todos
            fi
        fi
    fi
    printf 'Built native binary: %s\n' "$here/dist/email-todos"
fi

if [[ "$no_web" != "1" ]]; then
    mkdir -p dist/web
    blood build todos_web --cdylib --target wasm32-unknown-unknown ${release_flags[@]+"${release_flags[@]}"} -o dist/web/surface.wasm

    pkgs_dir="$repo_root/.blood/pkgs"
    if [[ ! -d "$pkgs_dir" ]]; then
        pkgs_dir="$here/.blood/pkgs"
    fi
    ui_web_js="$(dirname "$(find "$pkgs_dir" -path '*/js/host.js' -print -quit)")"
    ui_wgsl="$(find "$pkgs_dir" -path '*/linux/shaders.wgsl.inc' -print -quit)"
    if [[ -z "$ui_web_js" || ! -d "$ui_web_js" || -z "$ui_wgsl" || ! -f "$ui_wgsl" ]]; then
        printf 'Could not find cached ui.web JS host files under %s\n' "$pkgs_dir" >&2
        exit 1
    fi

    cp -f "$ui_web_js"/{abi.js,trap.js,host.js,window.js,render.js,editor.js} dist/web/
    cp -f "$ui_wgsl" dist/web/ui.wgsl
    cp -f web-host/{index.html,bridge.js,sound.js,strokes.js} dist/web/
    chmod u+w dist/web/*.js dist/web/*.wgsl dist/web/*.html
    node web-host/patch-host.mjs dist/web

    printf 'Built web Wasm bundle: %s\n' "$here/dist/web"
fi
