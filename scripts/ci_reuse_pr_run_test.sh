#!/usr/bin/env bash

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
export GITHUB_REPOSITORY=example/repo
export FAKE="$tmp/api"
mkdir -p "$tmp/bin" "$tmp/repo" "$FAKE"

cat >"$tmp/bin/gh" <<'GH'
#!/usr/bin/env bash
set -euo pipefail
filter=""
path=""
shift
while [[ "$#" -gt 0 ]]; do
  case "$1" in
    --jq) filter="$2"; shift 2 ;;
    --paginate) shift ;;
    *) path="$1"; shift ;;
  esac
done
case "$path" in
  */commits/*/pulls) file=pulls ;;
  */git/commits/merge*) file="commit-${path##*/}" ;;
  */workflows/ci.yml/runs\?event=pull_request\&status=success\&head_sha=headsha) file=runs ;;
  */actions/runs/*/jobs*) file="jobs-$(sed -E 's#.*/runs/([0-9]+)/jobs.*#\1#' <<<"$path")" ;;
  *) echo "unexpected request: $path" >&2; exit 1 ;;
esac
[[ -f "$FAKE/$file" ]] || exit 1
jq -r "$filter" "$FAKE/$file"
GH
chmod +x "$tmp/bin/gh"
export PATH="$tmp/bin:$PATH"

cd "$tmp/repo"
git init -q
git config user.email ci@example.test
git config user.name 'CI test'
mkdir -p src core/a
echo one >src/main.rs
echo '[package]' >core/a/Cargo.toml
git add -A
git commit -q -m base
base="$(git rev-parse HEAD)"
echo two >src/main.rs
git commit -q -am change
sha="$(git rev-parse HEAD)"

scope="$tmp/scope"
write_scope() {
  local name value
  : >"$scope"
  for name in rust web apps_web docs expensive classifier swift blood; do
    value=false
    [[ " $* " == *" $name "* ]] && value=true
    echo "$name=$value" >>"$scope"
  done
}
write_jobs() {
  local run="$1"
  shift
  printf '%s\n' "$@" | jq -R '{name: (. | sub("^[^|]*\\|"; "")), conclusion: (. | sub("\\|.*$"; ""))}' |
    jq -s '{jobs: .}' >"$FAKE/jobs-$run"
}
write_runs() {
  printf '%s\n' "$@" | jq -s '{workflow_runs: map({id: ., created_at: (now | todate), referenced_workflows: [
    {path: "other/repo/.github/workflows/shared.yml@main", sha: "othersha"},
    {path: "example/repo/.github/workflows/pinned.yml@v1", sha: "mergepinned", ref: "refs/tags/v1"},
    {path: "example/repo/.github/workflows/part.yml@merge\(.)", sha: "merge\(.)", ref: "refs/pull/7/merge"}]})}' >"$FAKE/runs"
}
light=('success|cargo deny' 'success|Architecture Boundaries' 'success|Adapter Skeleton Example'
  'success|Transport Skeleton Example' 'success|Rust SDK Package' 'success|Format' 'success|Clippy'
  'success|Test Quality Audit (non-blocking)' 'success|SQLx Offline' 'success|Rustdoc')
heavy=('success|Test (fast / no semantic)' 'success|Test (semantic-local)' 'success|SDK Conformance Suite')
web=('success|TypeScript SDK (mxr-sdk)' 'success|Raycast Typecheck and Tests' 'success|Web Unit Tests')
reset_api() {
  rm -f "$FAKE"/*
  jq -n --arg sha "$sha" '[{number: 7, merge_commit_sha: $sha, merged_at: "2026-01-01", head: {sha: "headsha"}}]' >"$FAKE/pulls"
  jq -n --arg tree "$(git rev-parse "$sha^{tree}")" '{tree: {sha: $tree}}' |
    tee "$FAKE/commit-merge11" "$FAKE/commit-mergepinned" >"$FAKE/commit-merge12"
  write_runs 11
  write_jobs 11 "${light[@]}" "${heavy[@]}" "${web[@]}" 'skipped|Web E2E' 'skipped|Classifier Eval (full set)'
}

expect() {
  local why="$1" want="$2" actual expected
  actual="$(bash "$root/scripts/ci_reuse_pr_run.sh" "$base" "$sha" "$scope" 2>"$tmp/log")"
  expected="$(cat "$scope")"
  [[ "$want" == skip ]] && expected="$(sed 's/=true$/=false/' "$scope")"
  if [[ "$actual" != "$expected" ]]; then
    printf '%s: expected to %s\n%s\n' "$why" "$want" "$(cat "$tmp/log")" >&2
    exit 1
  fi
}

write_scope rust web
reset_api
expect 'the pull request passed the same files' skip

write_scope rust classifier
expect 'a suite in scope was skipped on the pull request' run

write_scope apps_web web
expect 'browser tests did not run on the pull request' run
write_jobs 11 "${light[@]}" "${heavy[@]}" "${web[@]}" 'success|Build E2E Daemon' 'success|Web E2E (1)'
expect 'browser tests passed on the pull request' skip

write_scope rust
reset_api
write_jobs 11 "${light[@]}" "${heavy[@]/success/skipped}"
expect 'only a draft run passed' run
write_runs 11 12
write_jobs 12 "${light[@]}" "${heavy[@]}"
expect 'a later full run passed' skip

reset_api
write_scope blood
write_jobs 11 'success|Blood SDK (mxr_sdk)'
expect 'the Windows app did not build on the pull request' run

write_scope rust
reset_api
echo '{"tree": {"sha": "0000"}}' >"$FAKE/commit-merge11"
expect 'the only run tested other files' run
write_runs 11 12
write_jobs 12 "${light[@]}" "${heavy[@]}"
expect 'a second run on the same head tested these files' skip

reset_api
jq '.workflow_runs[].referenced_workflows = []' "$FAKE/runs" >"$tmp/runs"
mv "$tmp/runs" "$FAKE/runs"
expect 'GitHub does not say which commit the run tested' run

reset_api
jq '.workflow_runs[].created_at = "2020-01-01T00:00:00Z"' "$FAKE/runs" >"$tmp/runs"
mv "$tmp/runs" "$FAKE/runs"
expect 'the run is too old for its dependency audits' run

reset_api
echo '{"workflow_runs": []}' >"$FAKE/runs"
expect 'no run passed' run

reset_api
echo '[]' >"$FAKE/pulls"
expect 'a direct push has no pull request' run

reset_api
jq -n '[{number: 7, merge_commit_sha: "other", merged_at: "2026-01-01", head: {sha: "headsha"}}]' >"$FAKE/pulls"
expect 'the pull request merged as another commit' run

for missing in pulls commit-merge11 runs jobs-11; do
  reset_api
  rm "$FAKE/$missing"
  expect "GitHub fails to return $missing" run
done

reset_api
write_scope rust expensive
expect 'a full run stays full' run

write_scope
expect 'an empty scope stays empty' run

write_scope rust
for manifest in core/a/Cargo.toml Cargo.lock rust-toolchain.toml .cargo/config.toml .github/workflows/ci.yml \
  .github/actions/rust-cache/action.yml scripts/hide_workspace_version.sh \
  clients/raycast/ReplyComposer/Package.resolved clients/raycast/ReplyComposer/Package.swift; do
  git checkout -q -B manifest "$base"
  mkdir -p "$(dirname "$manifest")"
  echo changed >"$manifest"
  git add -A
  git commit -q -m "$manifest"
  sha="$(git rev-parse HEAD)"
  reset_api
  expect "$manifest changed" run
done

lock() {
  printf '[[package]]\nname = "mail-events"\nversion = "%s"\n\n[[package]]\nname = "mxr"\nversion = "%s"\n\n' "$1" "$1" >Cargo.lock
  printf '[[package]]\nname = "serde"\nversion = "%s"\nsource = "registry"\nchecksum = "%s"\n' "$2" "$3" >>Cargo.lock
  printf '[workspace.package]\nversion = "%s"\n' "$1" >Cargo.toml
  git add -A
  git commit -q -m lock
}
git checkout -q -B release "$base"
lock 0.1.0 1.0.0 aaa
base="$(git rev-parse HEAD)"
lock 0.1.1 1.0.0 aaa
sha="$(git rev-parse HEAD)"
reset_api
expect 'a release changes only versions' skip
lock 0.1.1 1.0.1 bbb
sha="$(git rev-parse HEAD)"
reset_api
expect 'a dependency was updated' run

lock 0.1.1 0.1.1 bbb
base="$(git rev-parse HEAD)"
lock 0.1.2 0.1.2 bbb
sha="$(git rev-parse HEAD)"
reset_api
expect 'an outside package moves between the same versions as mxr' run

base="$(git rev-parse HEAD)"
seq 20000 | sed 's/^/checksum = /' >>Cargo.lock
git commit -q -am 'large lockfile change'
sha="$(git rev-parse HEAD)"
reset_api
expect 'a large lockfile change' run

printf '[dependencies.serde]\nversion = "1.0"\n' >core/a/Cargo.toml
git commit -q -am 'dependency table'
base="$(git rev-parse HEAD)"
printf '[dependencies.serde]\nversion = "1.1"\n' >core/a/Cargo.toml
git commit -q -am 'dependency requirement'
sha="$(git rev-parse HEAD)"
reset_api
expect 'a dependency table asks for another version' run

git checkout -q -B same-version release
write_manifests() {
  printf '[workspace.package]\nversion = "%s"\n' "$1" >Cargo.toml
  printf '[package]\nname = "a"\n\n[dependencies.serde]\nversion = "%s"\n' "$1" >core/a/Cargo.toml
  git add -A
  git commit -q -m "$1"
}
write_manifests 0.1.0
base="$(git rev-parse HEAD)"
write_manifests 0.1.1
sha="$(git rev-parse HEAD)"
reset_api
expect 'a dependency moves between the same versions as mxr' run

if ! grep -E '^    uses: \./\.github/workflows/' "$root/.github/workflows/ci.yml" >/dev/null; then
  echo "ci.yml calls no workflow of this repository, so GitHub does not record which commit a run tested" >&2
  exit 1
fi

while IFS= read -r job; do
  name="${job% (1)}"
  if ! grep -Fxq "    name: ${name% / Build*}" "$root/.github/workflows/ci.yml"; then
    echo "ci.yml has no job named ${job}, so main would never reuse a run" >&2
    exit 1
  fi
done < <(grep -E '^  needed\+=' "$root/scripts/ci_reuse_pr_run.sh" | grep -oE '"[^"]+"' | tr -d '"' | sort -u)

while IFS= read -r name; do
  if ! grep -E '^  needed\+=' "$root/scripts/ci_reuse_pr_run.sh" | grep -F "\"${name}" >/dev/null; then
    echo "main can skip ${name}, but scripts/ci_reuse_pr_run.sh does not check that it passed" >&2
    exit 1
  fi
done < <(awk '
  /^  [a-z0-9-]+:$/ { name = "" }
  /^    name: / { name = substr($0, 11) }
  /needs\.changes\.outputs\.(rust|web|apps_web|docs|classifier|swift|blood) == / && !/github.event_name == .pull_request. &&/ && name { print name; name = "" }
' "$root/.github/workflows/ci.yml")

echo "ci_reuse_pr_run_test: ok"
