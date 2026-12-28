#!/usr/bin/env bash
# Drive scripts/retry_unassigned_jobs.sh with a fake gh that records calls and
# returns fixture JSON, including GitHub's HTTP 404/403/422 error lines and
# transient 5xx / network failures.
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
script="$repo/scripts/retry_unassigned_jobs.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir -p "$work/bin"
cat > "$work/bin/gh" <<'FAKE'
#!/usr/bin/env bash
set -euo pipefail
echo "$*" >> "$FAKE/log"

path=""
method="GET"
args=("$@")
i=0
while [[ $i -lt ${#args[@]} ]]; do
  case "${args[$i]}" in
    api) ;;
    --paginate) ;;
    -X)
      i=$((i + 1))
      method="${args[$i]}"
      ;;
    --jq)
      i=$((i + 1))
      ;;
    *)
      if [[ -z "$path" && "${args[$i]}" != -* ]]; then
        path="${args[$i]}"
      fi
      ;;
  esac
  i=$((i + 1))
done

fail_http() {
  echo "gh: ${2} (HTTP $1)" >&2
  exit 1
}

fail_net() {
  echo "gh: $1" >&2
  exit 1
}

# Fail the first N matching calls, then fall through so a retry can succeed.
if [[ -f "$FAKE/flaky" ]]; then
  while read -r fails match code message; do
    [[ -n "$fails" ]] || continue
    if [[ "$path" == *"$match"* ]]; then
      count="$(grep -c -- "$match" "$FAKE/log" || true)"
      if [[ "$count" -le "$fails" ]]; then
        fail_http "$code" "$message"
      fi
    fi
  done < "$FAKE/flaky"
fi

if [[ -f "$FAKE/http" ]]; then
  while read -r code match message; do
    [[ -n "$code" ]] || continue
    if [[ "$path" == *"$match"* ]]; then
      fail_http "$code" "$message"
    fi
  done < "$FAKE/http"
fi

if [[ -f "$FAKE/net" ]]; then
  while read -r match message; do
    [[ -n "$match" ]] || continue
    if [[ "$path" == *"$match"* ]]; then
      fail_net "$message"
    fi
  done < "$FAKE/net"
fi

case "$method $path" in
  "GET repos/example/mxr/actions/runs/100")
    cat "$FAKE/run.json"
    ;;
  "GET repos/example/mxr/actions/runs/100/attempts/1/jobs?per_page=100"|"GET repos/example/mxr/actions/runs/100/jobs?per_page=100")
    cat "$FAKE/jobs.json"
    ;;
  "GET repos/example/mxr/check-runs/"*"/annotations?per_page=100")
    check_id="${path#repos/example/mxr/check-runs/}"
    check_id="${check_id%/annotations?per_page=100}"
    cat "$FAKE/annotations-$check_id.json"
    ;;
  "GET repos/example/mxr/actions/workflows/9/runs?branch=topic&event=pull_request&per_page=1")
    cat "$FAKE/newest.json"
    ;;
  "POST repos/example/mxr/actions/jobs/"*"/rerun"|"POST repos/example/mxr/actions/runs/100/rerun-failed-jobs")
    echo '{}'
    ;;
  *)
    echo "unexpected gh call: $method $path ($*)" >&2
    exit 1
    ;;
esac
FAKE
chmod +x "$work/bin/gh"

fail() {
  echo "FAIL: $1" >&2
  if [[ -f "$FAKE/output" ]]; then
    cat "$FAKE/output" >&2
  fi
  if [[ -f "$FAKE/log" ]]; then
    echo "gh log:" >&2
    cat "$FAKE/log" >&2
  fi
  exit 1
}

setup() {
  export FAKE="$work/fake"
  rm -rf "$FAKE"
  mkdir -p "$FAKE"
  : > "$FAKE/log"
  cat > "$FAKE/run.json" <<'EOF'
{"id":100,"status":"completed","conclusion":"failure","run_attempt":1,"event":"pull_request","head_branch":"topic","workflow_id":9}
EOF
  cat > "$FAKE/newest.json" <<'EOF'
{"workflow_runs":[{"id":100}]}
EOF
}

run_retry() {
  local status=0
  PATH="$work/bin:$PATH" REPO=example/mxr RUN_ID=100 RUN_ATTEMPT=1 \
    GH_API_RETRIES="${GH_API_RETRIES:-2}" GH_API_RETRY_SLEEP=0 \
    bash "$script" > "$FAKE/output" 2>&1 || status=$?
  return "$status"
}

assert_status() {
  local expected="$1" actual="$2" name="$3"
  [[ "$actual" -eq "$expected" ]] || fail "$name: expected exit $expected, got $actual"
}

assert_log_has() {
  grep -Fq "$1" "$FAKE/log" || fail "$2: missing gh call $1"
}

assert_log_lacks() {
  if grep -Fq "$1" "$FAKE/log"; then
    fail "$2: unexpected gh call $1"
  fi
}

assert_output_has() {
  grep -Fq "$1" "$FAKE/output" || fail "$2: missing output $1"
}

# 1. A single queued job that never got a runner is started again.
setup
cat > "$FAKE/jobs.json" <<'EOF'
{"jobs":[
  {"id":11,"name":"Clippy","conclusion":"success","runner_id":7,"steps":[{},{}],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/11"},
  {"id":22,"name":"Swift SDK (MxrSDK)","conclusion":"cancelled","runner_id":0,"steps":[],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/22"}
]}
EOF
cat > "$FAKE/annotations-22.json" <<'EOF'
[{"message":"The job was not acquired by Runner of type hosted even after multiple attempts"}]
EOF
status=0
run_retry || status=$?
assert_status 0 "$status" "unassigned"
assert_log_has "repos/example/mxr/actions/jobs/22/rerun" "unassigned"
assert_output_has "Started job 22 again." "unassigned"
echo "retry_unassigned_jobs_test: unassigned ok"

# 2. Concurrency cancel: jobs that already ran steps were cancelled with the run.
setup
cat > "$FAKE/run.json" <<'EOF'
{"id":100,"status":"completed","conclusion":"cancelled","run_attempt":1,"event":"pull_request","head_branch":"topic","workflow_id":9}
EOF
cat > "$FAKE/jobs.json" <<'EOF'
{"jobs":[
  {"id":31,"name":"Clippy","conclusion":"cancelled","runner_id":7,"steps":[{},{},{}],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/31"},
  {"id":32,"name":"Web Unit Tests","conclusion":"cancelled","runner_id":0,"steps":[],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/32"}
]}
EOF
cat > "$FAKE/annotations-32.json" <<'EOF'
[{"message":"Canceling since a higher priority waiting request for ci-1486 exists"}]
EOF
status=0
run_retry || status=$?
assert_status 0 "$status" "run-cancel"
assert_log_lacks "/rerun" "run-cancel"
assert_output_has "cancelled at the run level" "run-cancel"
echo "retry_unassigned_jobs_test: run-cancel ok"

# 3. Jobs listing HTTP 404 must not fail the retry check.
setup
echo '404 actions/runs/100/attempts/1/jobs Not Found' > "$FAKE/http"
echo '404 actions/runs/100/jobs Not Found' >> "$FAKE/http"
status=0
run_retry || status=$?
assert_status 0 "$status" "jobs-404"
assert_log_lacks "/rerun" "jobs-404"
assert_output_has "jobs are not available" "jobs-404"
echo "retry_unassigned_jobs_test: jobs-404 ok"

# 4. Re-run HTTP 404/403/422 is logged and does not fail the check.
for code_message in "404 Not Found" "403 Forbidden" "422 Unprocessable"; do
  setup
  cat > "$FAKE/jobs.json" <<'EOF'
{"jobs":[
  {"id":22,"name":"Swift SDK (MxrSDK)","conclusion":"cancelled","runner_id":0,"steps":[],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/22"}
]}
EOF
  cat > "$FAKE/annotations-22.json" <<'EOF'
[{"message":"The job was not acquired by Runner of type hosted even after multiple attempts"}]
EOF
  set -- $code_message
  echo "$1 actions/jobs/22/rerun $2" > "$FAKE/http"
  status=0
  run_retry || status=$?
  assert_status 0 "$status" "rerun-$1"
  assert_output_has "can no longer be re-run" "rerun-$1"
  echo "retry_unassigned_jobs_test: rerun-$1 ok"
done

# 5. Missing annotations skip that job instead of failing the check.
setup
cat > "$FAKE/jobs.json" <<'EOF'
{"jobs":[
  {"id":22,"name":"Swift SDK (MxrSDK)","conclusion":"cancelled","runner_id":0,"steps":[],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/22"}
]}
EOF
echo '404 check-runs/22/annotations Not Found' > "$FAKE/http"
status=0
run_retry || status=$?
assert_status 0 "$status" "annotations-404"
assert_log_lacks "/rerun" "annotations-404"
assert_output_has "annotations are not available" "annotations-404"
echo "retry_unassigned_jobs_test: annotations-404 ok"

# 6. A newer pull_request run on the same branch means this run was superseded.
setup
cat > "$FAKE/newest.json" <<'EOF'
{"workflow_runs":[{"id":200}]}
EOF
cat > "$FAKE/jobs.json" <<'EOF'
{"jobs":[
  {"id":22,"name":"Swift SDK (MxrSDK)","conclusion":"cancelled","runner_id":0,"steps":[],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/22"}
]}
EOF
cat > "$FAKE/annotations-22.json" <<'EOF'
[{"message":"The job was not acquired by Runner of type hosted even after multiple attempts"}]
EOF
status=0
run_retry || status=$?
assert_status 0 "$status" "superseded"
assert_log_lacks "/rerun" "superseded"
assert_output_has "replaced by a newer" "superseded"
echo "retry_unassigned_jobs_test: superseded ok"

# 7. Zero-step concurrency cancellations without a runner-miss annotation stay put.
setup
cat > "$FAKE/run.json" <<'EOF'
{"id":100,"status":"completed","conclusion":"cancelled","run_attempt":1,"event":"pull_request","head_branch":"topic","workflow_id":9}
EOF
cat > "$FAKE/jobs.json" <<'EOF'
{"jobs":[
  {"id":32,"name":"Web Unit Tests","conclusion":"cancelled","runner_id":0,"steps":[],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/32"}
]}
EOF
cat > "$FAKE/annotations-32.json" <<'EOF'
[{"message":"Canceling since a higher priority waiting request for ci-1486 exists"}]
EOF
status=0
run_retry || status=$?
assert_status 0 "$status" "queued-cancel"
assert_log_lacks "/rerun" "queued-cancel"
echo "retry_unassigned_jobs_test: queued-cancel ok"

# 8. An unexpected API error still fails the retry job.
setup
echo '401 actions/runs/100 Unauthorized' > "$FAKE/http"
status=0
run_retry || status=$?
assert_status 1 "$status" "run-401"
assert_output_has "HTTP 401" "run-401"
echo "retry_unassigned_jobs_test: run-401 ok"

# 9. A transient HTTP 502 on the first attempt succeeds on retry.
setup
cat > "$FAKE/jobs.json" <<'EOF'
{"jobs":[
  {"id":22,"name":"Swift SDK (MxrSDK)","conclusion":"cancelled","runner_id":0,"steps":[],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/22"}
]}
EOF
cat > "$FAKE/annotations-22.json" <<'EOF'
[{"message":"The job was not acquired by Runner of type hosted even after multiple attempts"}]
EOF
echo '1 actions/runs/100 502 Server Error' > "$FAKE/flaky"
status=0
run_retry || status=$?
assert_status 0 "$status" "run-502-retry"
assert_log_has "repos/example/mxr/actions/jobs/22/rerun" "run-502-retry"
assert_output_has "retry 1/2" "run-502-retry"
assert_output_has "Started job 22 again." "run-502-retry"
echo "retry_unassigned_jobs_test: run-502-retry ok"

# 10. Exhausted transient 5xx / timeout errors skip cleanly.
for code_message in "500 Internal Server Error" "502 Server Error" "503 Service Unavailable" "504 Gateway Timeout"; do
  setup
  set -- $code_message
  echo "$1 actions/runs/100 $2" > "$FAKE/http"
  status=0
  run_retry || status=$?
  assert_status 0 "$status" "run-$1-exhausted"
  assert_log_lacks "/rerun" "run-$1-exhausted"
  assert_output_has "temporarily unavailable" "run-$1-exhausted"
  echo "retry_unassigned_jobs_test: run-$1-exhausted ok"
done

setup
echo 'actions/runs/100 Get "https://api.github.com/repos/example/mxr/actions/runs/100": i/o timeout' > "$FAKE/net"
status=0
run_retry || status=$?
assert_status 0 "$status" "run-timeout-exhausted"
assert_log_lacks "/rerun" "run-timeout-exhausted"
assert_output_has "temporarily unavailable" "run-timeout-exhausted"
echo "retry_unassigned_jobs_test: run-timeout-exhausted ok"

setup
cat > "$FAKE/jobs.json" <<'EOF'
{"jobs":[
  {"id":11,"name":"Clippy","conclusion":"success","runner_id":7,"steps":[{},{}],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/11"},
  {"id":22,"name":"Swift SDK (MxrSDK)","conclusion":"cancelled","runner_id":0,"steps":[],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/22"},
  {"id":23,"name":"Raycast Typecheck and Tests","conclusion":"cancelled","runner_id":0,"steps":[],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/23"},
  {"id":24,"name":"Build","conclusion":"skipped","runner_id":0,"steps":[],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/24"}
]}
EOF
for id in 22 23; do
  cat > "$FAKE/annotations-$id.json" <<'EOF'
[{"message":"The job was not acquired by Runner of type hosted even after multiple attempts"}]
EOF
done
status=0
run_retry || status=$?
assert_status 0 "$status" "several-unassigned"
assert_log_has "repos/example/mxr/actions/runs/100/rerun-failed-jobs" "several-unassigned"
assert_log_lacks "actions/jobs/22/rerun" "several-unassigned"
assert_output_has "Started jobs 22 23 again." "several-unassigned"
echo "retry_unassigned_jobs_test: several-unassigned ok"

setup
cat > "$FAKE/jobs.json" <<'EOF'
{"jobs":[
  {"id":11,"name":"Clippy","conclusion":"failure","runner_id":7,"steps":[{},{}],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/11"},
  {"id":22,"name":"Swift SDK (MxrSDK)","conclusion":"cancelled","runner_id":0,"steps":[],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/22"},
  {"id":23,"name":"Raycast Typecheck and Tests","conclusion":"cancelled","runner_id":0,"steps":[],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/23"},
  {"id":24,"name":"Build","conclusion":"skipped","runner_id":0,"steps":[],"check_run_url":"https://api.github.com/repos/example/mxr/check-runs/24"}
]}
EOF
for id in 22 23; do
  cat > "$FAKE/annotations-$id.json" <<'EOF'
[{"message":"The job was not acquired by Runner of type hosted even after multiple attempts"}]
EOF
done
status=0
run_retry || status=$?
assert_status 0 "$status" "real-failure"
assert_log_has "repos/example/mxr/actions/jobs/22/rerun" "real-failure"
assert_log_lacks "rerun-failed-jobs" "real-failure"
echo "retry_unassigned_jobs_test: real-failure ok"

echo "retry_unassigned_jobs_test: ok"
