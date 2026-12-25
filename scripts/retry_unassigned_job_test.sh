#!/usr/bin/env bash
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/retry_unassigned_job.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

cat >"$tmp/gh" <<'GH'
#!/usr/bin/env bash
case "$*" in
  *"/rerun"*) echo "$*" >>"$CALLS" ;;
  *"/jobs"*) echo 77 ;;
  *"/annotations"*) echo "$ANNOTATION" ;;
  *"/pulls"*) [[ "$*" == *"head=someone:topic"* ]] && echo "$PR_HEAD" ;;
  *"/actions/runs/1"*)
    [[ -n "$EVENT" ]] || { echo "gh: Not Found (HTTP 404)" >&2; exit 1; }
    printf '%s\told\tsomeone\ttopic\n' "$EVENT"
    ;;
esac
GH
chmod +x "$tmp/gh"

unassigned="The job was not acquired by Runner of type hosted even after multiple attempts"

check() {
  local name="$1" event="$2" head="$3" annotation="$4" expected="$5" restarts="$6"
  shift 6
  : >"$tmp/calls"
  local output status=0
  output="$(PATH="$tmp:$PATH" REPO=o/r CALLS="$tmp/calls" EVENT="$event" PR_HEAD="$head" \
    ANNOTATION="$annotation" bash "$script" 1 "$@" 2>&1)" || status=$?
  if [[ "$output" != *"$expected"* || "$(wc -l <"$tmp/calls" | tr -d ' ')" != "$restarts" ]]; then
    echo "FAIL: $name (exit $status): $output" >&2
    exit 1
  fi
}

check "a pull request with a newer commit" pull_request new "$unassigned" "Skipped run 1: it tested old" 0
check "a pull request that is closed" pull_request "" "$unassigned" "no open pull request" 0
check "the latest commit of a pull request" pull_request old "$unassigned" "Started job 77" 1
check "a push to main or a tag" push new "$unassigned" "Started job 77" 1
check "a run started by hand" workflow_dispatch new "$unassigned" "Started job 77" 1
check "a job that a person cancelled" push new "The run was canceled by @someone." "Every job got a runner" 0
check "a dry run" push new "$unassigned" "Would start job 77" 0 --dry-run
check "a run that cannot be read" "" new "$unassigned" "Not Found" 0

echo "retry_unassigned_job tests passed"
