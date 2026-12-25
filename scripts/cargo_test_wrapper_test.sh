#!/usr/bin/env bash

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
fixture="$(mktemp -d)"
trap 'rm -rf "$fixture"' EXIT

cat >"${fixture}/cargo" <<'EOF'
#!/usr/bin/env bash
printf 'exported=%s\n' "${CARGO_TARGET_DIR-unset}"
printf '%s\n' "$@"
EOF
chmod +x "${fixture}/cargo"

expected="$(printf '%s\n' exported=unset test --config "build.target-dir=\"${root}/target-cli\"" --locked -p mxr --lib -- a::b)"

for directory in "$root" "${root}/scripts"; do
  actual="$(cd "$directory" && CARGO_TARGET_DIR=/elsewhere PATH="${fixture}:${PATH}" \
    "${root}/scripts/cargo-test" --locked -p mxr --lib -- a::b)"
  if [[ "$actual" != "$expected" ]]; then
    echo "scripts/cargo-test must build in this checkout's target-cli without exporting CARGO_TARGET_DIR, because sccache puts that variable in its key." >&2
    diff <(printf '%s\n' "$expected") <(printf '%s\n' "$actual") >&2 || true
    exit 1
  fi
done

echo "cargo_test_wrapper_test: ok"
