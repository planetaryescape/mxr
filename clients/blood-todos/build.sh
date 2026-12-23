#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
repo_root="$(cd "$here/../.." && pwd)"
cd "$here"

release_flags=()
if [[ "${1:-}" == "--release" || "${BLOOD_RELEASE:-0}" == "1" ]]; then
    release_flags=(--release --opt z --lto thin)
fi

export PATH="$HOME/.blood/bin:/opt/homebrew/opt/lld/bin:$PATH"
if [[ -x "/opt/homebrew/opt/lld/bin/wasm-ld" && -z "${BLOOD_WASM_LD:-}" ]]; then
    export BLOOD_WASM_LD="/opt/homebrew/opt/lld/bin/wasm-ld"
fi

mkdir -p dist/web

blood pkg lock --offline 2>/dev/null || blood pkg lock
blood check
blood test

os_name="$(uname -s)"
if [[ "$os_name" == "Darwin" ]]; then
    blood build todos_native.main "${release_flags[@]}" -o dist/email-todos-macos

    app_dir="dist/Email To-Dos.app"
    rm -rf "$app_dir"
    mkdir -p "$app_dir/Contents/MacOS" "$app_dir/Contents/Resources"
    cp dist/email-todos-macos "$app_dir/Contents/MacOS/email-todos-macos"

    if [[ -f packaging/AppIcon.icns ]]; then
        cp packaging/AppIcon.icns "$app_dir/Contents/Resources/AppIcon.icns"
    fi

    cat > "$app_dir/Contents/Info.plist" <<'EOF'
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
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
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
else
    blood build todos_native.main "${release_flags[@]}" -o dist/email-todos
    printf 'Built native binary: %s\n' "$here/dist/email-todos"
fi

blood build todos_web --cdylib --target wasm32-unknown-unknown "${release_flags[@]}" -o dist/web/surface.wasm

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
