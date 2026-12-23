#!/usr/bin/env bash

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
checker="${root}/scripts/check_architecture_boundaries.sh"

run_in_fixture() {
  local dir="$1"
  (cd "${dir}" && bash "${checker}")
}

expect_fail() {
  local label="$1"
  local dir="$2"
  local expected_substring="$3"
  local output
  if output="$(run_in_fixture "${dir}" 2>&1)"; then
    echo "expected failure for ${label}, but succeeded: ${output}" >&2
    return 1
  fi
  if [[ "${output}" != *"${expected_substring}"* ]]; then
    echo "expected [${expected_substring}] in output for ${label}, got: ${output}" >&2
    return 1
  fi
}

expect_pass() {
  local label="$1"
  local dir="$2"
  local output
  if ! output="$(run_in_fixture "${dir}" 2>&1)"; then
    echo "expected pass for ${label}, got: ${output}" >&2
    return 1
  fi
}

expect_pass "real workspace passes" "${root}"

tmp="$(mktemp -d)"
trap 'rm -rf "${tmp}"' EXIT

mkdir -p "${tmp}/unknown/core/mystery"
cat > "${tmp}/unknown/core/mystery/Cargo.toml" <<'EOF'
[package]
name = "mxr-mystery"
version = "0.1.0"
edition = "2021"
EOF
expect_fail "unknown package errors" "${tmp}/unknown" "mxr-mystery has no entry in ALLOW"

mkdir -p "${tmp}/transport/core/transport"
cat > "${tmp}/transport/core/transport/Cargo.toml" <<'EOF'
[package]
name = "mxr-transport"
version = "0.1.0"
edition = "2021"

[dependencies]
mxr-core = { path = "../core" }
EOF
expect_fail "mxr-transport internal dep rejected" "${tmp}/transport" "mxr-transport has disallowed internal deps: mxr-core"

mkdir -p "${tmp}/alias/core/core"
cat > "${tmp}/alias/core/core/Cargo.toml" <<'EOF'
[package]
name = "mxr-core"
version = "0.1.0"
edition = "2021"

[dependencies]
store = { package = "mxr-store", path = "../store" }
EOF
expect_fail "aliased dependency resolved" "${tmp}/alias" "mxr-core has disallowed internal deps: mxr-store"

mkdir -p "${tmp}/ws-alias/core/core"
cat > "${tmp}/ws-alias/Cargo.toml" <<'EOF'
[workspace]
members = ["core/core"]

[workspace.dependencies]
store_alias = { package = "mxr-store", path = "core/store" }
EOF
cat > "${tmp}/ws-alias/core/core/Cargo.toml" <<'EOF'
[package]
name = "mxr-core"
version = "0.1.0"
edition = "2021"

[dependencies]
store_alias = { workspace = true }
EOF
expect_fail "workspace-aliased dependency resolved" "${tmp}/ws-alias" "mxr-core has disallowed internal deps: mxr-store"

mkdir -p "${tmp}/target-dep/core/core"
cat > "${tmp}/target-dep/core/core/Cargo.toml" <<'EOF'
[package]
name = "mxr-core"
version = "0.1.0"
edition = "2021"

[target.'cfg(unix)'.dependencies]
mxr-store = { path = "../store" }
EOF
expect_fail "target-specific dependency checked" "${tmp}/target-dep" "mxr-core has disallowed internal deps: mxr-store"

mkdir -p "${tmp}/target-alias/core/core"
cat > "${tmp}/target-alias/core/core/Cargo.toml" <<'EOF'
[package]
name = "mxr-core"
version = "0.1.0"
edition = "2021"

[target.'cfg(target_os = "macos")'.dependencies]
db = { package = "mxr-store", path = "../store" }
EOF
expect_fail "aliased target-specific dependency checked" "${tmp}/target-alias" "mxr-core has disallowed internal deps: mxr-store"

mkdir -p "${tmp}/external-fork/core/provider-imap"
cat > "${tmp}/external-fork/Cargo.toml" <<'EOF'
[workspace]
members = ["core/provider-imap"]

[workspace.dependencies]
async-imap = { package = "mxr-async-imap", version = "0.10.6" }
EOF
cat > "${tmp}/external-fork/core/provider-imap/Cargo.toml" <<'EOF'
[package]
name = "mxr-provider-imap"
version = "0.1.0"
edition = "2021"

[dependencies]
async-imap = { workspace = true }
EOF
expect_pass "published external mxr-async-imap fork is allowed" "${tmp}/external-fork"

mkdir -p "${tmp}/registry-dep/core/core"
cat > "${tmp}/registry-dep/core/core/Cargo.toml" <<'EOF'
[package]
name = "mxr-core"
version = "0.1.0"
edition = "2021"

[dependencies]
mxr-store = "0.1.0"
EOF
expect_pass "plain registry dependency without path is not treated as internal" "${tmp}/registry-dep"

mkdir -p "${tmp}/outside-core/tools/extra"
cat > "${tmp}/outside-core/Cargo.toml" <<'EOF'
[workspace]
members = ["tools/*"]
EOF
cat > "${tmp}/outside-core/tools/extra/Cargo.toml" <<'EOF'
[package]
name = "mxr-extra"
version = "0.1.0"
edition = "2021"
EOF
expect_fail "workspace member outside core/* is checked" "${tmp}/outside-core" "mxr-extra has no entry in ALLOW"

mkdir -p "${tmp}/cycle/core/"{core,store}
cat > "${tmp}/cycle/Cargo.toml" <<'EOF'
[workspace]
members = ["core/*"]

[workspace.dependencies]
database = { package = "mxr-store", path = "core/store" }
EOF
cat > "${tmp}/cycle/core/core/Cargo.toml" <<'EOF'
[package]
name = "mxr-core"

[target.'cfg(unix)'.dev-dependencies]
database = { workspace = true }
EOF
cat > "${tmp}/cycle/core/store/Cargo.toml" <<'EOF'
[package]
name = "mxr-store"

[build-dependencies]
mxr-core = { path = "../core" }
EOF
expect_fail "test and build dependencies cannot form a cycle" "${tmp}/cycle" "mxr-core -> mxr-store -> mxr-core"

cat > "${tmp}/cycle/Cargo.toml" <<'EOF'
[workspace]
members = ["core/*"]

[workspace.dependencies]
mxr-store = "0.1.0"
EOF
cat > "${tmp}/cycle/core/core/Cargo.toml" <<'EOF'
[package]
name = "mxr-core"

[dev-dependencies]
mxr-store = { workspace = true }
EOF
expect_pass "inherited registry dependency does not create a workspace cycle" "${tmp}/cycle"

cat > "${tmp}/cycle/core/core/Cargo.toml" <<'EOF'
[package]
name = "mxr-core"
EOF
layers="$(cd "${tmp}/cycle" && bash "${checker}" --layers)"
if [[ "${layers}" != *$'Layer 0: mxr-core\nLayer 1: mxr-store' ]]; then
  echo "expected dependencies before their consumers, got: ${layers}" >&2
  exit 1
fi

echo "architecture boundary script tests passed"
