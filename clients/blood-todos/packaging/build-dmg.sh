#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd "$(dirname "$0")" && pwd)"
client_dir="$(cd "$script_dir/.." && pwd)"
arch_name="$(uname -m)"
if [[ "$arch_name" == "arm64" || "$arch_name" == "aarch64" ]]; then
    arch_tag="arm64"
else
    arch_tag="$arch_name"
fi

app_path="$client_dir/dist/Email To-Dos.app"
out_dmg="$client_dir/dist/Email-To-Dos-macos-${arch_tag}.dmg"
vol_name="Email To-Dos"
sign_identity="${APPLE_DEVELOPER_ID:-}"
keychain_path=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --app) app_path="$2"; shift 2 ;;
        --out) out_dmg="$2"; shift 2 ;;
        --sign) sign_identity="$2"; shift 2 ;;
        --keychain) keychain_path="$2"; shift 2 ;;
        -h|--help)
            echo "Usage: $0 [--app <Email To-Dos.app>] [--out <path.dmg>] [--sign <identity>] [--keychain <path>]"
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 2
            ;;
    esac
done

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "build-dmg.sh only runs on macOS." >&2
    exit 1
fi

if [[ ! -d "$app_path" ]]; then
    echo "App bundle not found: $app_path" >&2
    exit 1
fi

out_dir="$(dirname "$out_dmg")"
mkdir -p "$out_dir"

bg_tiff="$script_dir/dmg-background.tiff"
if [[ ! -f "$bg_tiff" || "$script_dir/render-dmg-bg.swift" -nt "$bg_tiff" ]]; then
    tmp_bg="$(mktemp -d "${TMPDIR:-/tmp}/email-todos-bg.XXXXXX")"
    swift "$script_dir/render-dmg-bg.swift" "$tmp_bg/bg-1x.png" "$tmp_bg/bg-2x.png"
    tiffutil -cathidpicheck "$tmp_bg/bg-1x.png" "$tmp_bg/bg-2x.png" -out "$bg_tiff" >/dev/null
    rm -rf "$tmp_bg"
fi

work_dir="$(mktemp -d "${TMPDIR:-/tmp}/email-todos-dmg.XXXXXX")"
stage_dir="$work_dir/stage"
rw_dmg="$work_dir/rw.dmg"
device=""

cleanup() {
    if [[ -n "$device" ]]; then
        hdiutil detach "$device" -quiet 2>/dev/null || hdiutil detach -force "$device" -quiet 2>/dev/null || true
    fi
    rm -rf "$work_dir"
}
trap cleanup EXIT

mkdir -p "$stage_dir/.background"
ditto "$app_path" "$stage_dir/Email To-Dos.app"

sign_args=()
if [[ -n "$keychain_path" ]]; then
    sign_args=(--keychain "$keychain_path")
fi

if [[ -n "$sign_identity" ]]; then
    codesign --force --deep --options runtime --timestamp "${sign_args[@]}" --sign "$sign_identity" "$stage_dir/Email To-Dos.app"
else
    codesign --force --deep --sign - "$stage_dir/Email To-Dos.app" >/dev/null 2>&1 || true
fi

ln -s /Applications "$stage_dir/Applications"
cp "$bg_tiff" "$stage_dir/.background/background.tiff"
if [[ -f "$script_dir/AppIcon.icns" ]]; then
    cp "$script_dir/AppIcon.icns" "$stage_dir/.VolumeIcon.icns"
fi

hdiutil create \
    -srcfolder "$stage_dir" \
    -volname "$vol_name" \
    -fs HFS+ \
    -fsargs "-c c=64,a=16,e=16" \
    -format UDRW \
    -ov \
    "$rw_dmg" >/dev/null

attach_plist="$work_dir/attach.plist"
hdiutil attach -readwrite -noverify -noautoopen -plist "$rw_dmg" > "$attach_plist"

device="$(/usr/bin/python3 -c '
import plistlib, sys
with open(sys.argv[1], "rb") as f:
    data = plistlib.load(f)
for ent in data.get("system-entities", []):
    if ent.get("mount-point"):
        print(ent.get("dev-entry", ""))
        break
' "$attach_plist")"

mount_point="$(/usr/bin/python3 -c '
import plistlib, sys
with open(sys.argv[1], "rb") as f:
    data = plistlib.load(f)
for ent in data.get("system-entities", []):
    if ent.get("mount-point"):
        print(ent["mount-point"])
        break
' "$attach_plist")"

if [[ -z "$device" || -z "$mount_point" ]]; then
    echo "Failed to attach read-write DMG." >&2
    exit 1
fi

if command -v SetFile >/dev/null 2>&1; then
    SetFile -a V "$mount_point/.background" 2>/dev/null || true
    if [[ -f "$mount_point/.VolumeIcon.icns" ]]; then
        SetFile -a V "$mount_point/.VolumeIcon.icns" 2>/dev/null || true
        SetFile -a C "$mount_point" 2>/dev/null || true
    fi
fi

/usr/bin/python3 "$script_dir/write-ds-store.py" "$mount_point"

sync
sleep 1
hdiutil detach "$device" -quiet || hdiutil detach -force "$device" -quiet
device=""

rm -f "$out_dmg" "${out_dmg}.sha256"
hdiutil convert "$rw_dmg" -format UDZO -imagekey zlib-level=9 -o "$out_dmg" >/dev/null

if [[ -n "$sign_identity" ]]; then
    codesign --force --timestamp "${sign_args[@]}" --sign "$sign_identity" "$out_dmg"
fi

(cd "$out_dir" && shasum -a 256 "$(basename "$out_dmg")" > "$(basename "$out_dmg").sha256")

printf 'Built macOS installer DMG: %s (%s)\n' "$out_dmg" "$(du -h "$out_dmg" | awk '{print $1}')"
