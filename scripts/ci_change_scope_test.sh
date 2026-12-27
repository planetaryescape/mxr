#!/usr/bin/env bash

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
git_binary="$(command -v git)"

commit_all() {
  git add -A
  git commit -q -m "$1"
}

reset_fixture() {
  git reset -q --hard "$baseline"
  git clean -qfd
}

assert_scope() {
  local event_name="$1" base="$2" head="$3"
  local expected_rust="$4" expected_web="$5" expected_apps_web="$6" expected_docs="$7" expected_expensive="$8"
  local expected_classifier="${9:-false}"
  local expected_swift="${10:-false}"
  local expected_blood="${11:-false}"
  local expected actual

  expected="$(printf 'rust=%s\nweb=%s\napps_web=%s\ndocs=%s\nexpensive=%s\nclassifier=%s\nswift=%s\nblood=%s' \
    "$expected_rust" "$expected_web" "$expected_apps_web" "$expected_docs" "$expected_expensive" \
    "$expected_classifier" "$expected_swift" "$expected_blood")"
  actual="$(bash scripts/ci_change_scope.sh "$event_name" "$base" "$head")"
  if [[ "$actual" != "$expected" ]]; then
    printf 'unexpected scope for %s %s %s\nexpected:\n%s\nactual:\n%s\n' \
      "$event_name" "$base" "$head" "$expected" "$actual" >&2
    exit 1
  fi
}

mkdir -p "$tmp/repo"
cd "$tmp/repo"
git init -q
git config user.email ci@example.test
git config user.name 'CI test'
mkdir -p scripts src clients/web/src core/web/src core/protocol/src core/provider-fake/src \
  core/daemon/src core/tui/src core/config/src core/llm/src site .github/workflows
cp "$root/scripts/ci_change_scope.sh" scripts/ci_change_scope.sh
cp "$root/scripts/ci_change_scope_test.sh" scripts/ci_change_scope_test.sh
cp "$root/scripts/ci_workflow_test.sh" scripts/ci_workflow_test.sh
touch .github/workflows/ci.yml .github/workflows/openapi-conformance.yml \
  .github/workflows/release.yml src/main.rs clients/web/src/app.ts core/web/src/lib.rs \
  core/protocol/src/lib.rs core/provider-fake/src/lib.rs core/daemon/src/lib.rs \
  core/tui/src/lib.rs core/config/src/lib.rs core/llm/src/lib.rs Cargo.toml site/index.md
commit_all baseline
baseline="$(git rev-parse HEAD)"

echo rust >src/main.rs
commit_all 'Rust-only change'
assert_scope push "$baseline" HEAD true false false false false

reset_fixture
echo web >clients/web/src/app.ts
commit_all 'web-only change'
assert_scope push "$baseline" HEAD false true true false false

reset_fixture
echo protocol >core/protocol/src/lib.rs
commit_all 'protocol change'
assert_scope pull_request "$baseline" HEAD true true false false false false true true

# The full-set classifier eval runs for the code that decides a graded
# answer: the demo generator, the detectors, the daemon's post-sync
# classification and the eval itself.
for classifier_path in core/provider-fake/src/lib.rs core/provider-fake/src/fixtures/scenarios/bulk.rs \
  core/todo/src/detect.rs core/reader/src/lib.rs core/daemon/src/loops.rs \
  core/daemon/src/handler/todos.rs core/daemon/src/handler/reading/mod.rs \
  core/daemon/src/handler/arrival_placement.rs core/daemon/src/handler/arrival_rules.rs \
  core/daemon/src/handler/sender_context.rs core/daemon/src/handler/todo_timing.rs \
  core/daemon/src/handler/mode_marks.rs core/daemon/src/handler/update_schedule.rs \
  core/daemon/src/handler/arrivals.rs core/daemon/src/handler/tests/classify_eval_full.rs; do
  reset_fixture
  mkdir -p "$(dirname "$classifier_path")"
  echo change >"$classifier_path"
  commit_all "classifier path $classifier_path"
  assert_scope pull_request "$baseline" HEAD true false false false false true
done

# Not for the rest of the daemon, its plumbing crates, or the fake
# provider's spool and conformance helpers.
for other_path in core/daemon/src/lib.rs core/daemon/src/handler/draft_compose.rs \
  core/daemon/src/handler/tests/classify_eval.rs core/store/src/lib.rs \
  core/config/src/lib.rs core/llm/src/lib.rs core/provider-fake/src/spool.rs \
  core/daemon/src/handler/reading_item_key.rs core/daemon/src/handler/record_amount.rs \
  core/todo/Cargo.toml; do
  reset_fixture
  mkdir -p "$(dirname "$other_path")"
  echo change >"$other_path"
  commit_all "non-classifier path $other_path"
  assert_scope pull_request "$baseline" HEAD true false false false false false
done

reset_fixture
printf '[[package]]\nname = "mail-judge"\nversion = "0.1.0"\n' >Cargo.lock
commit_all 'install classifier'
before_update="$(git rev-parse HEAD)"
printf '[[package]]\nname = "mail-judge"\nversion = "0.1.1"\n' >Cargo.lock
commit_all 'upgrade classifier'
assert_scope pull_request "$before_update" HEAD true false false false false true

reset_fixture
echo change >Cargo.toml
commit_all 'root manifest change'
assert_scope pull_request "$baseline" HEAD true false false false false false

reset_fixture
echo change >Cargo.lock
commit_all 'lock file change'
assert_scope pull_request "$baseline" HEAD true false false false false false

reset_fixture
echo tui >core/tui/src/lib.rs
commit_all 'tui change'
assert_scope pull_request "$baseline" HEAD true false false false false false

reset_fixture
echo web >core/web/src/lib.rs
commit_all 'web crate change'
assert_scope push "$baseline" HEAD true true false false false false true

reset_fixture
echo change >scripts/check_architecture_boundaries_test.sh
commit_all 'boundary test script change'
assert_scope pull_request "$baseline" HEAD true false false false false false

reset_fixture
echo docs >site/index.md
commit_all 'site-only change'
assert_scope push "$baseline" HEAD false false false true false

reset_fixture
mkdir -p site/src/content/docs/reference
echo docs >site/src/content/docs/reference/keybindings.md
commit_all 'keybindings reference change'
assert_scope pull_request "$baseline" HEAD false true false true false

reset_fixture
mkdir -p clients/raycast/src
echo raycast >clients/raycast/src/now.tsx
commit_all 'Raycast extension change'
assert_scope pull_request "$baseline" HEAD false true false false false

reset_fixture
mkdir -p sdks/rust/src
echo rust >sdks/rust/src/lib.rs
commit_all 'Rust SDK change'
assert_scope pull_request "$baseline" HEAD true false false false false

reset_fixture
mkdir -p sdks/typescript/src
echo sdk >sdks/typescript/src/client.ts
commit_all 'TypeScript SDK change'
assert_scope pull_request "$baseline" HEAD false true false false false

reset_fixture
mkdir -p sdks/conformance/src
echo suite >sdks/conformance/src/cases.mjs
commit_all 'SDK conformance suite change'
assert_scope pull_request "$baseline" HEAD true true false false false false true true

reset_fixture
mkdir -p sdks/swift/Sources/MxrCore
echo 'public enum A {}' >sdks/swift/Sources/MxrCore/A.swift
commit_all 'Swift SDK change'
assert_scope pull_request "$baseline" HEAD false false false false false false true false

reset_fixture
mkdir -p clients/ios
cat <<'EOF' >clients/ios/project.yml
name: Mxr
settings:
  base:
    MARKETING_VERSION: "0.6.373" # x-release-please-version
EOF
commit_all 'iOS app change'
assert_scope pull_request "$baseline" HEAD false false false false false false true false

ios_base="$(git rev-parse HEAD)"
sed -i.bak 's/"0.6.373"/"0.6.374"/' clients/ios/project.yml && rm -f clients/ios/project.yml.bak
commit_all 'iOS marketing version bump only'
assert_scope pull_request "$ios_base" HEAD false false false false false false false false

reset_fixture
mkdir -p sdks/blood
echo blood >sdks/blood/client.blood
commit_all 'Blood SDK change'
assert_scope pull_request "$baseline" HEAD false false false false false false false true

reset_fixture
mkdir -p clients/blood-todos/native
echo blood >clients/blood-todos/native/main.blood
commit_all 'Blood Todos app change'
assert_scope pull_request "$baseline" HEAD false false false false false false false true

reset_fixture
mkdir -p core/transport/src
echo wss >core/transport/src/wss.rs
commit_all 'Transport crate change'
assert_scope pull_request "$baseline" HEAD true false false false false false false true

reset_fixture
mkdir -p docs/reference
echo '{}' >docs/reference/tui-keymap.json
commit_all 'TUI keymap reference change'
assert_scope pull_request "$baseline" HEAD false true false false false

for examples in cli-reference-examples demo-search-examples; do
  reset_fixture
  mkdir -p site/scripts
  echo '{}' >"site/scripts/$examples.json"
  commit_all "$examples change"
  assert_scope pull_request "$baseline" HEAD true false false true false
done

reset_fixture
echo workflow >.github/workflows/ci.yml
commit_all 'CI workflow change'
assert_scope push "$baseline" HEAD true true false true false true true true

for other_file in .github/workflows/openapi-conformance.yml .github/workflows/release.yml \
  scripts/ci_change_scope_test.sh scripts/ci_workflow_test.sh; do
  reset_fixture
  printf '\n# change\n' >>"$other_file"
  commit_all "change $other_file"
  assert_scope push "$baseline" HEAD false false false false false
done

reset_fixture
echo workflow >.github/workflows/blood-todos-windows.yml
commit_all 'called workflow change'
assert_scope push "$baseline" HEAD false false false false false false false true

reset_fixture
printf '\n# scope script change\n' >>scripts/ci_change_scope.sh
commit_all 'scope script change'
assert_scope push "$baseline" HEAD true true false true false true true true

reset_fixture
echo rust >src/main.rs
echo web >clients/web/src/app.ts
echo docs >site/index.md
commit_all 'mixed change'
assert_scope push "$baseline" HEAD true true true true false

reset_fixture
git rm -q clients/web/src/app.ts
commit_all 'delete web path'
assert_scope push "$baseline" HEAD false true true false false

reset_fixture
git mv site/index.md clients/web/src/renamed.md
commit_all 'rename between scopes'
if ! git diff --name-status --find-renames "$baseline" HEAD | grep -Eq '^R[0-9]+[[:space:]]+site/index\.md[[:space:]]+clients/web/src/renamed\.md$'; then
  echo 'rename fixture must be recognized as a rename' >&2
  exit 1
fi
assert_scope push "$baseline" HEAD false true true true false

reset_fixture
echo spaced >'clients/web/src/file with spaces.ts'
commit_all 'path with spaces'
assert_scope push "$baseline" HEAD false true true false false

# A release-please merge only bumps versions: the workspace version, each
# workspace crate's Cargo.lock entry, the manifest, CHANGELOG and the OpenAPI
# document under site/. It runs the docs build and nothing that compiles.
write_release_files() {
  local version="$1" serde_version="$2" serde_checksum="$3"
  printf '[workspace.package]\nversion = "%s"\nedition = "2021"\n\n[workspace.dependencies]\nserde = "%s"\n' \
    "$version" "$serde_version" >Cargo.toml
  printf '# generated\nversion = 4\n\n[[package]]\nname = "mxr"\nversion = "%s"\ndependencies = [\n "mxr-core",\n "serde",\n]\n\n[[package]]\nname = "mxr-core"\nversion = "%s"\n\n[[package]]\nname = "serde"\nversion = "%s"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "%s"\n' \
    "$version" "$version" "$serde_version" "$serde_checksum" >Cargo.lock
  printf '{\n  ".": "%s"\n}\n' "$version" >.release-please-manifest.json
  mkdir -p site/public sdks/typescript
  printf '{\n  "info": {\n    "version": "%s"\n  }\n}\n' "$version" >site/public/openapi.json
  echo "## $version" >>CHANGELOG.md
  printf '{\n  "name": "mxr-sdk",\n  "version": "%s"\n}\n' "$version" >sdks/typescript/package.json
  echo "## $version" >>sdks/typescript/CHANGELOG.md
}

reset_fixture
write_release_files 0.6.1 1.0.1 aaaa
commit_all 'before the release'
release_base="$(git rev-parse HEAD)"
write_release_files 0.6.2 1.0.1 aaaa
commit_all 'chore(main): release 0.6.2'
assert_scope push "$release_base" HEAD false false false true false false

cp "$root/Cargo.toml" "$root/Cargo.lock" .
commit_all 'the real manifests'
real_base="$(git rev-parse HEAD)"
version="$(awk '/^\[/ { section = $0 } section == "[workspace.package]" && /^version = "/ { print }' Cargo.toml)"
awk -v version="$version" '/^\[/ { section = $0 }
  section == "[workspace.package]" && $0 == version { $0 = "version = \"999.0.0\"" }
  { print }' "$root/Cargo.toml" >Cargo.toml
awk -v version="$version" 'BEGIN { RS = ""; ORS = "\n\n" }
  !/\nsource = / { sub("\n" version, "\nversion = \"999.0.0\"") }
  { print }' "$root/Cargo.lock" >Cargo.lock
commit_all 'chore(main): release 999.0.0'
if [[ "$(grep -c '^version = "999.0.0"$' Cargo.lock)" -lt 2 ]]; then
  echo 'the release bump did not reach the workspace packages in Cargo.lock' >&2
  exit 1
fi
assert_scope push "$real_base" HEAD false false false false false false

# The same release with a real dependency bump in the lock file is Rust.
git reset -q --hard "$release_base"
write_release_files 0.6.2 1.0.2 bbbb
commit_all 'chore(main): release 0.6.2'
assert_scope push "$release_base" HEAD true false false true false false

# So is a manifest change beyond the version, whatever the commit says.
git reset -q --hard "$release_base"
write_release_files 0.6.2 1.0.1 aaaa
printf 'tokio = "1"\n' >>Cargo.toml
commit_all 'chore(main): release 0.6.2'
assert_scope push "$release_base" HEAD true false false true false false

# A TypeScript SDK version bump with another package.json field still needs
# the web suites, including Raycast.
git reset -q --hard "$release_base"
write_release_files 0.6.2 1.0.1 aaaa
printf '{\n  "name": "mxr-sdk",\n  "version": "0.6.2",\n  "description": "changed"\n}\n' >sdks/typescript/package.json
commit_all 'chore(main): release 0.6.2'
assert_scope push "$release_base" HEAD false true false true false false

reset_fixture
mkdir -p packages/mail-threading/src
echo 'pub fn thread() {}' >packages/mail-threading/src/lib.rs
commit_all 'fix(mail-threading): standalone package edit'
assert_scope push "$baseline" HEAD false false false false false false

reset_fixture
assert_scope push '' HEAD true true true true false true true true
assert_scope push 0000000000000000000000000000000000000000 HEAD true true true true false true true true
assert_scope workflow_dispatch '' '' true true true true true true true true

if bash scripts/ci_change_scope.sh push invalid-ref HEAD >/dev/null 2>&1; then
  echo 'invalid base ref must fail' >&2
  exit 1
fi
if bash scripts/ci_change_scope.sh push "$baseline" invalid-ref >/dev/null 2>&1; then
  echo 'invalid head ref must fail' >&2
  exit 1
fi
if bash scripts/ci_change_scope.sh push '' invalid-ref >/dev/null 2>&1; then
  echo 'missing base must not hide an invalid head ref' >&2
  exit 1
fi

mkdir -p "$tmp/bin"
cat >"$tmp/bin/git" <<'EOF'
#!/usr/bin/env bash
if [[ "$1" == diff ]]; then
  exit 23
fi
exec "$REAL_GIT" "$@"
EOF
chmod +x "$tmp/bin/git"
set +e
diff_output="$(PATH="$tmp/bin:$PATH" REAL_GIT="$git_binary" \
  bash scripts/ci_change_scope.sh push "$baseline" HEAD 2>"$tmp/diff-error")"
diff_status=$?
set -e
if [[ "$diff_status" -eq 0 || -n "$diff_output" ]] || \
  ! grep -Fq 'ci_change_scope: git diff failed' "$tmp/diff-error"; then
  echo 'git diff failure must return an error without emitting a scope' >&2
  exit 1
fi

echo 'ci_change_scope_test: ok'
