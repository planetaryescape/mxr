#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
parent="${TMPDIR:-$repo/dist/codesign-retry-tests}"
mkdir -p "$parent"
fixture="$(mktemp -d "$parent/codesign-retry.XXXXXX")"
trap 'rm -rf "$fixture"' EXIT
mkdir -p "$fixture/bin"

cat > "$fixture/bin/codesign" <<'FAKE'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >> "$CODESIGN_CASE/calls"
count="$(cat "$CODESIGN_CASE/count")"
read -r -a statuses <<< "$CODESIGN_CODES"
echo "$((count + 1))" > "$CODESIGN_CASE/count"
status="${statuses[$count]:-90}"
message="$(sed -n "$((count + 1))p" "$CODESIGN_CASE/messages")"
if [[ -n "$message" ]]; then
    printf '%s\n' "$message"
fi
if [[ "$status" -eq 0 ]]; then
    printf '%s\n' "${*: -1}: replacing existing signature"
fi
exit "$status"
FAKE
cat > "$fixture/bin/sleep" <<'FAKE'
#!/usr/bin/env bash
set -euo pipefail
[[ $# -eq 1 && ( "$1" == 10 || "$1" == 20 ) ]] || exit 93
echo "$1" >> "$CODESIGN_CASE/delays"
FAKE
chmod +x "$fixture/bin/codesign" "$fixture/bin/sleep"

run_retry_case() {
    local name="$1" codes="$2" messages="$3" expected_status="$4"
    local expected_calls="$5" expected_delays="$6"
    shift 6
    local status=0
    export CODESIGN_CASE="$fixture/$name" CODESIGN_CODES="$codes"
    export CODESIGN_BIN="$fixture/bin/codesign"
    mkdir "$CODESIGN_CASE"
    echo 0 > "$CODESIGN_CASE/count"
    : > "$CODESIGN_CASE/calls"
    : > "$CODESIGN_CASE/delays"
    printf '%s' "$messages" > "$CODESIGN_CASE/messages"
    PATH="$fixture/bin:$PATH" bash "$repo/scripts/codesign_retry.sh" "$@" > "$CODESIGN_CASE/output" 2>&1 || status=$?
    if [[ "$status" -ne "$expected_status" ]]; then
        cat "$CODESIGN_CASE/output" >&2
        echo "$name: expected exit $expected_status, got $status" >&2
        exit 1
    fi
    printf '%s' "$expected_calls" > "$CODESIGN_CASE/expected-calls"
    printf '%s' "$expected_delays" > "$CODESIGN_CASE/expected-delays"
    diff -u "$CODESIGN_CASE/expected-calls" "$CODESIGN_CASE/calls"
    diff -u "$CODESIGN_CASE/expected-delays" "$CODESIGN_CASE/delays"
    echo "codesign_retry_test: $name ok"
}

timestamp_msg='mxr-engine: A timestamp was expected but was not found.'
service_msg='The timestamp service is not available.'
other_msg='errSecInternalComponent'

run_retry_case first-success '0' '' 0 $'--force -s DeveloperID mxr-engine\n' '' \
    --force -s DeveloperID mxr-engine
run_retry_case timestamp-then-success '1 0' "$timestamp_msg"$'\n' 0 \
    $'--force -s DeveloperID mxr-engine\n--force -s DeveloperID mxr-engine\n' $'10\n' \
    --force -s DeveloperID mxr-engine
run_retry_case third-attempt-success '1 1 0' "$timestamp_msg"$'\n'"$service_msg"$'\n' 0 \
    $'--force --timestamp --sign DeveloperID mxr-engine\n--force --timestamp --sign DeveloperID mxr-engine\n--force --timestamp --sign DeveloperID mxr-engine\n' $'10\n20\n' \
    --force --timestamp --sign DeveloperID mxr-engine
run_retry_case exhausted-timestamp '1 1 1' "$timestamp_msg"$'\n'"$timestamp_msg"$'\n'"$timestamp_msg"$'\n' 1 \
    $'--force -s DeveloperID mxr-engine\n--force -s DeveloperID mxr-engine\n--force -s DeveloperID mxr-engine\n' $'10\n20\n' \
    --force -s DeveloperID mxr-engine
run_retry_case nonretry-error '1' "$other_msg"$'\n' 1 \
    $'--force -s DeveloperID mxr-engine\n' '' \
    --force -s DeveloperID mxr-engine
run_retry_case verify-timestamp '1' "$timestamp_msg"$'\n' 1 \
    $'--verify --strict mxr-engine\n' '' \
    --verify --strict mxr-engine
run_retry_case cancelled-130 '130' "$timestamp_msg"$'\n' 130 \
    $'--force -s DeveloperID mxr-engine\n' '' \
    --force -s DeveloperID mxr-engine
run_retry_case terminated-143 '143' "$timestamp_msg"$'\n' 143 \
    $'--force -s DeveloperID mxr-engine\n' '' \
    --force -s DeveloperID mxr-engine

wrapper_case="$fixture/wrapper-timestamp"
mkdir "$wrapper_case"
echo 0 > "$wrapper_case/count"
: > "$wrapper_case/calls"
: > "$wrapper_case/delays"
export CODESIGN_CASE="$wrapper_case" CODESIGN_CODES='1 0'
export CODESIGN_BIN="$fixture/bin/codesign"
printf '%s\n' "$timestamp_msg" > "$wrapper_case/messages"
cat > "$fixture/invoke-codesign" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
codesign --force -s DeveloperID mxr-engine
EOF
chmod +x "$fixture/invoke-codesign"
PATH="$fixture/bin:$PATH" bash "$repo/scripts/with_codesign_retry.sh" "$fixture/invoke-codesign" \
    > "$wrapper_case/output" 2>&1
printf '%s' $'--force -s DeveloperID mxr-engine\n--force -s DeveloperID mxr-engine\n' > "$wrapper_case/expected-calls"
printf '%s' $'10\n' > "$wrapper_case/expected-delays"
diff -u "$wrapper_case/expected-calls" "$wrapper_case/calls"
diff -u "$wrapper_case/expected-delays" "$wrapper_case/delays"
echo "codesign_retry_test: wrapper-timestamp ok"

wrapper_fail="$fixture/wrapper-other"
mkdir "$wrapper_fail"
echo 0 > "$wrapper_fail/count"
: > "$wrapper_fail/calls"
: > "$wrapper_fail/delays"
export CODESIGN_CASE="$wrapper_fail" CODESIGN_CODES='1'
printf '%s\n' "$other_msg" > "$wrapper_fail/messages"
status=0
PATH="$fixture/bin:$PATH" bash "$repo/scripts/with_codesign_retry.sh" "$fixture/invoke-codesign" \
    > "$wrapper_fail/output" 2>&1 || status=$?
if [[ "$status" -ne 1 ]]; then
    cat "$wrapper_fail/output" >&2
    echo "wrapper-other: expected exit 1, got $status" >&2
    exit 1
fi
printf '%s' $'--force -s DeveloperID mxr-engine\n' > "$wrapper_fail/expected-calls"
: > "$wrapper_fail/expected-delays"
diff -u "$wrapper_fail/expected-calls" "$wrapper_fail/calls"
diff -u "$wrapper_fail/expected-delays" "$wrapper_fail/delays"
echo "codesign_retry_test: wrapper-other ok"

echo 'codesign_retry_test: ok (fake codesign/sleep only)'
