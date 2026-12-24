#!/usr/bin/env bash

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "${tmp}"' EXIT

assert_output() {
  local output="$1"
  local expected="$2"
  if ! grep -qx "${expected}" <<< "${output}"; then
    echo "missing expected output: ${expected}" >&2
    echo "${output}" >&2
    return 1
  fi
}

commit_all() {
  local subject="$1"
  git add .
  git commit -q -m "${subject}"
}

reset_fixture() {
  git reset -q --hard "${baseline}"
  git clean -qfd
}

mkdir -p "${tmp}/repo"
cd "${tmp}/repo"
git init -q
git config user.email "ci@example.test"
git config user.name "CI"

mkdir -p scripts src core/web/src docs .github/workflows
cp "${root}/scripts/release_change_scope.sh" scripts/release_change_scope.sh
cp "${root}/release-please-config.json" release-please-config.json
touch .github/workflows/release-please.yml
touch scripts/v1_launch_proof.sh scripts/v1_launch_proof_cleanup.sh scripts/verify-mailmerge-outcomes.py scripts/s08c_headless_smoke.py scripts/verify-archive-recovery.py
cat > Cargo.toml <<'EOF'
[workspace]
members = ["core/web"]

[workspace.package]
version = "0.1.0"
EOF
cat > Cargo.lock <<'EOF'
version = 4

[[package]]
name = "mxr"
version = "0.1.0"
EOF
cat > src/main.rs <<'EOF'
fn main() {}
EOF
cat > core/web/src/lib.rs <<'EOF'
pub fn web() {}
EOF
cat > docs/notes.md <<'EOF'
# Notes
EOF
commit_all "baseline"
baseline="$(git rev-parse HEAD)"

echo "pub fn web_changed() {}" >> core/web/src/lib.rs
commit_all "rust: touch web"
output="$(bash scripts/release_change_scope.sh "${baseline}" HEAD)"
assert_output "${output}" "cli_changed=true"
assert_output "${output}" "has_artifacts=true"

reset_fixture
perl -0pi -e 's/version = "0.1.0"/version = "0.1.1"/g' Cargo.toml Cargo.lock
commit_all "chore: version bump"
output="$(bash scripts/release_change_scope.sh "${baseline}" HEAD)"
assert_output "${output}" "cli_changed=false"
assert_output "${output}" "has_artifacts=false"

reset_fixture
echo " " >> release-please-config.json
commit_all "fix: release configuration"
output="$(bash scripts/release_change_scope.sh "${baseline}" HEAD)"
assert_output "${output}" "cli_changed=true"
assert_output "${output}" "has_artifacts=true"

reset_fixture
perl -0pi -e 's/version = "0.1.0"/version = "0.1.1"/g' Cargo.toml Cargo.lock
commit_all "release: prepare mxr 0.1.1"
output="$(bash scripts/release_change_scope.sh "${baseline}" HEAD)"
assert_output "${output}" "cli_changed=true"
assert_output "${output}" "has_artifacts=true"

for proof in scripts/v1_launch_proof.sh scripts/v1_launch_proof_cleanup.sh scripts/verify-mailmerge-outcomes.py scripts/s08c_headless_smoke.py scripts/verify-archive-recovery.py; do
  reset_fixture
  echo "# release proof fixture change" >> "${proof}"
  commit_all "fix: update release proof fixture"
  output="$(bash scripts/release_change_scope.sh "${baseline}" HEAD)"
  assert_output "${output}" "cli_changed=true"
  assert_output "${output}" "has_artifacts=true"
  assert_output "${output}" "packages_changed=false"
done

reset_fixture
mkdir -p packages/mail-threading/src
echo "pub fn thread() {}" > packages/mail-threading/src/lib.rs
commit_all "fix(mail-threading): touch standalone package"
output="$(bash scripts/release_change_scope.sh "${baseline}" HEAD)"
assert_output "${output}" "cli_changed=false"
assert_output "${output}" "has_artifacts=false"
assert_output "${output}" "packages_changed=true"

reset_fixture
mkdir -p sdks/typescript/src
echo "export const ok = true;" > sdks/typescript/src/index.ts
commit_all "fix(mxr-sdk): touch TypeScript SDK"
output="$(bash scripts/release_change_scope.sh "${baseline}" HEAD)"
assert_output "${output}" "cli_changed=false"
assert_output "${output}" "has_artifacts=false"
assert_output "${output}" "packages_changed=true"

reset_fixture
mkdir -p sdks/rust/src
echo "pub fn ok() {}" > sdks/rust/src/lib.rs
commit_all "fix(mxr-sdk): touch Rust SDK"
output="$(bash scripts/release_change_scope.sh "${baseline}" HEAD)"
assert_output "${output}" "cli_changed=true"
assert_output "${output}" "has_artifacts=true"
assert_output "${output}" "packages_changed=false"

reset_fixture
echo "name: linux" > .github/workflows/blood-todos-linux.yml
commit_all "ci: touch blood-todos Linux release workflow"
output="$(bash scripts/release_change_scope.sh "${baseline}" HEAD)"
assert_output "${output}" "cli_changed=true"
assert_output "${output}" "has_artifacts=true"
assert_output "${output}" "packages_changed=false"

reset_fixture
echo "name: windows" > .github/workflows/blood-todos-windows.yml
commit_all "ci: touch blood-todos Windows release workflow"
output="$(bash scripts/release_change_scope.sh "${baseline}" HEAD)"
assert_output "${output}" "cli_changed=true"
assert_output "${output}" "has_artifacts=true"
assert_output "${output}" "packages_changed=false"

reset_fixture
mkdir -p sdks/blood
echo "pub fn ok() {}" > sdks/blood/client.blood
commit_all "fix(mxr-sdk): touch Blood SDK"
output="$(bash scripts/release_change_scope.sh "${baseline}" HEAD)"
assert_output "${output}" "cli_changed=true"
assert_output "${output}" "has_artifacts=true"
assert_output "${output}" "packages_changed=false"

echo "release_change_scope_test: ok"
