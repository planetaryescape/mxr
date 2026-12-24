#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
build_sh="$repo/clients/blood-todos/build.sh"
dmg_workflow="$repo/.github/workflows/blood-todos-dmg.yml"
linux_workflow="$repo/.github/workflows/blood-todos-linux.yml"

if ! grep -Fq -- '--no-web) no_web=1; shift ;;' "$build_sh"; then
    echo "clients/blood-todos/build.sh must accept --no-web." >&2
    exit 1
fi
if ! grep -Fq 'blood build todos_web --cdylib --target wasm32-unknown-unknown' "$build_sh"; then
    echo "clients/blood-todos/build.sh must still build todos_web by default." >&2
    exit 1
fi
if ! grep -Fq 'if [[ "$no_web" != "1" ]]; then' "$build_sh"; then
    echo "clients/blood-todos/build.sh must skip the wasm32 web bundle when --no-web is set." >&2
    exit 1
fi

if ! grep -Fq './build.sh --release --no-dmg --no-web --version "$VERSION"' "$dmg_workflow"; then
    echo "blood-todos-dmg.yml must pass --no-web so the macOS DMG job does not need wasm-ld." >&2
    exit 1
fi
if ! grep -Fq 'clients/blood-todos/dist/Email To-Dos.app' "$dmg_workflow"; then
    echo "blood-todos-dmg.yml must package dist/Email To-Dos.app into the DMG." >&2
    exit 1
fi
if grep -Fq 'dist/web' "$dmg_workflow"; then
    echo "blood-todos-dmg.yml must not consume the Email To-Dos web bundle." >&2
    exit 1
fi
if ! grep -Fq './build.sh --release --no-dmg --no-web --version "$VERSION"' "$linux_workflow"; then
    echo "blood-todos-linux.yml must pass --no-web so the Linux job does not need wasm-ld." >&2
    exit 1
fi
if grep -Fq 'dist/web' "$linux_workflow"; then
    echo "blood-todos-linux.yml must not consume the Email To-Dos web bundle." >&2
    exit 1
fi

if grep -R --include='*.yml' -n 'clients/blood-todos/build.sh\|(cd clients/blood-todos && ./build.sh' "$repo/.github/workflows" \
    | grep -vE 'blood-todos-(dmg|linux)\.yml'; then
    echo "Only blood-todos-dmg.yml and blood-todos-linux.yml should invoke clients/blood-todos/build.sh." >&2
    exit 1
fi

fixture="$(mktemp -d "${TMPDIR:-/tmp}/blood-todos-build.XXXXXX")"
trap 'rm -rf "$fixture"' EXIT

client="$fixture/repo/clients/blood-todos"
mkdir -p \
    "$client/web-host" \
    "$client/packaging" \
    "$fixture/repo/.blood/pkgs/ui/js" \
    "$fixture/repo/.blood/pkgs/ui/linux" \
    "$fixture/bin" \
    "$fixture/home"
cp "$build_sh" "$client/build.sh"
chmod +x "$client/build.sh"

for name in index.html bridge.js sound.js strokes.js; do
    printf 'fixture\n' > "$client/web-host/$name"
done
printf 'process.exit(0)\n' > "$client/web-host/patch-host.mjs"
for name in abi.js trap.js host.js window.js render.js editor.js; do
    printf 'fixture\n' > "$fixture/repo/.blood/pkgs/ui/js/$name"
done
printf 'fixture\n' > "$fixture/repo/.blood/pkgs/ui/linux/shaders.wgsl.inc"

cat > "$fixture/bin/blood" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >> "${BLOOD_LOG:?}"
if [[ "${1:-}" == "build" ]]; then
    out=""
    while [[ $# -gt 0 ]]; do
        if [[ "$1" == "-o" ]]; then
            out="$2"
            shift 2
        else
            shift
        fi
    done
    if [[ -z "$out" ]]; then
        echo "fake blood build missing -o" >&2
        exit 1
    fi
    mkdir -p "$(dirname "$out")"
    printf 'fake-binary\n' > "$out"
fi
EOF
cat > "$fixture/bin/node" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf 'node %s\n' "$*" >> "${BLOOD_LOG:?}"
EOF
chmod +x "$fixture/bin/blood" "$fixture/bin/node"

run_build() {
    local log="$1"
    shift
    : > "$log"
    (
        cd "$client"
        HOME="$fixture/home" \
        PATH="$fixture/bin:/usr/bin:/bin" \
        BLOOD_LOG="$log" \
        ./build.sh "$@"
    )
}

native_output() {
    if [[ "$(uname -s)" == "Darwin" ]]; then
        printf '%s\n' "$client/dist/email-todos-macos"
    else
        printf '%s\n' "$client/dist/email-todos"
    fi
}

default_log="$fixture/default.log"
run_build "$default_log"
if ! grep -Fq 'build todos_web --cdylib --target wasm32-unknown-unknown' "$default_log"; then
    echo "Default build.sh must compile the wasm32 todos_web bundle." >&2
    cat "$default_log" >&2
    exit 1
fi
if [[ ! -f "$client/dist/web/surface.wasm" ]]; then
    echo "Default build.sh must write dist/web/surface.wasm." >&2
    exit 1
fi
if [[ ! -f "$(native_output)" ]]; then
    echo "Default build.sh must still produce the native binary." >&2
    exit 1
fi

rm -rf "$client/dist"
no_web_log="$fixture/no-web.log"
run_build "$no_web_log" --no-web
if grep -Fq 'todos_web' "$no_web_log"; then
    echo "build.sh --no-web must not compile todos_web." >&2
    cat "$no_web_log" >&2
    exit 1
fi
if grep -Fq 'node ' "$no_web_log"; then
    echo "build.sh --no-web must not patch the web host bundle." >&2
    cat "$no_web_log" >&2
    exit 1
fi
if [[ -e "$client/dist/web/surface.wasm" ]]; then
    echo "build.sh --no-web must not write dist/web/surface.wasm." >&2
    exit 1
fi
if [[ ! -f "$(native_output)" ]]; then
    echo "build.sh --no-web must still produce the native binary." >&2
    exit 1
fi

if ! cmp -s "$repo/site/public/install-email-todos.sh" "$repo/clients/blood-todos/install.sh"; then
    echo "clients/blood-todos/install.sh and site/public/install-email-todos.sh must stay identical." >&2
    exit 1
fi

echo "blood_todos_build_test: ok"
