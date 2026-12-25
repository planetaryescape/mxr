#!/usr/bin/env bash
set -euo pipefail

workflow=".github/workflows/ci.yml"

secret_scan_block="$(sed -n '/^  secret-scan:/,/^  architecture:/p' "$workflow")"
if ! grep -Fq 'echo "${GITLEAKS_SHA256}  ${archive}" | sha256sum -c -' <<<"$secret_scan_block"; then
  echo "CI must check the gitleaks download against a pinned checksum." >&2
  exit 1
fi

sqlx_block="$(sed -n '/name: SQLx Offline/,/  docs:/p' "$workflow")"
if ! grep -Fq 'libasound2-dev libdbus-1-dev pkg-config' <<<"$sqlx_block"; then
  echo "SQLx Offline must install ALSA, DBus, and pkg-config deps before workspace checks." >&2
  exit 1
fi

concurrency_block="$(sed -n '/^concurrency:/,/^env:/p' "$workflow")"
if ! grep -Fq 'group: ci-${{ github.event.pull_request.number || github.sha }}' <<<"$concurrency_block"; then
  echo "CI must group main pushes by commit so a later push never cancels a main run." >&2
  exit 1
fi

changes_block="$(sed -n '/^  changes:/,/^  deny:/p' "$workflow")"
if ! grep -Fq 'scripts/ci_change_scope.sh "${EVENT_NAME}" "${base}" "${head}" > "${scope}"' <<<"$changes_block"; then
  echo "CI must execute the tested change-scope classifier." >&2
  exit 1
fi
if ! grep -A1 -F 'if [[ "${EVENT_NAME}" == "push" ]]; then' <<<"$changes_block" |
  grep -Fq 'scripts/ci_reuse_pr_run.sh "${base}" "${head}" "${scope}" >> "${GITHUB_OUTPUT}"'; then
  echo "Only a push to main may reuse a pull request's results, through scripts/ci_reuse_pr_run.sh." >&2
  exit 1
fi
if grep -Fq 'git diff --name-only' <<<"$changes_block"; then
  echo "CI must not keep a second inline change classifier." >&2
  exit 1
fi

release_gates_block="$(sed -n '/^  release-gates:/,/^  fmt:/p' "$workflow")"
if ! grep -Fq 'bash scripts/ci_change_scope_test.sh' <<<"$release_gates_block"; then
  echo "Release Gate Scripts must run the classifier regression test." >&2
  exit 1
fi
if ! grep -Fq 'bash scripts/ci_reuse_pr_run_test.sh' <<<"$release_gates_block"; then
  echo "Release Gate Scripts must test when main may reuse a pull request's results." >&2
  exit 1
fi
if ! grep -Fq 'bash scripts/ci_workflow_test.sh' <<<"$release_gates_block"; then
  echo "Release Gate Scripts must run the workflow regression test." >&2
  exit 1
fi
if ! grep -Fq 'bash scripts/retry_unassigned_jobs_test.sh' <<<"$release_gates_block"; then
  echo "Release Gate Scripts must run the unassigned-job retry regression test." >&2
  exit 1
fi

retry_workflow=".github/workflows/retry-unassigned-jobs.yml"
if ! grep -Fq 'bash scripts/retry_unassigned_jobs.sh' "$retry_workflow"; then
  echo "Retry Unassigned Jobs must execute the tested retry script." >&2
  exit 1
fi
if ! grep -Fq 'contents: read' "$retry_workflow"; then
  echo "Retry Unassigned Jobs must grant contents: read so the retry script can be checked out." >&2
  exit 1
fi
if grep -Fq 'gh api -X POST' "$retry_workflow"; then
  echo "Retry Unassigned Jobs must not keep an inline job re-run API call." >&2
  exit 1
fi

sdk_conformance_block="$(sed -n '/^  sdk-conformance:/,/^  raycast:/p' "$workflow")"
if ! grep -Fq 'bash scripts/check-sdk-conformance.sh' <<<"$sdk_conformance_block"; then
  echo "SDK Conformance Suite job must run scripts/check-sdk-conformance.sh." >&2
  exit 1
fi

raycast_block="$(sed -n '/^  raycast:/,/^  web-tests:/p' "$workflow")"
if ! grep -Fq 'runs-on: macos-26' <<<"$raycast_block"; then
  echo "Raycast Typecheck and Tests must run on macos-26 so ray build can compile the AppKit Swift package." >&2
  exit 1
fi
if ! grep -Fq 'npm run typecheck' <<<"$raycast_block" || ! grep -Fq 'npm test' <<<"$raycast_block"; then
  echo "Raycast Typecheck and Tests must install, typecheck, and test the extension." >&2
  exit 1
fi

blood_sdk_block="$(sed -n '/^  blood-sdk:/,/^  raycast:/p' "$workflow")"
if ! grep -Fq "if: needs.changes.outputs.blood == 'true' || needs.changes.outputs.expensive == 'true'" <<<"$blood_sdk_block"; then
  echo "Blood SDK must use the blood change-scope output." >&2
  exit 1
fi
if ! grep -Fq 'f2189452575967f00d754e8a9c67dc6a915f9d8e8110b65514dcf52547e20b7b' <<<"$blood_sdk_block"; then
  echo "Blood SDK CI must verify the Blood release archive SHA256 before unpacking." >&2
  exit 1
fi
if ! grep -Fq 'bash scripts/check-blood-sdk.sh' <<<"$blood_sdk_block"; then
  echo "Blood SDK CI must run scripts/check-blood-sdk.sh." >&2
  exit 1
fi

web_tests_block="$(sed -n '/^  web-tests:/,/^  web-e2e:/p' "$workflow")"
if ! grep -Fq "if: needs.changes.outputs.web == 'true' || needs.changes.outputs.expensive == 'true'" <<<"$web_tests_block"; then
  echo "Web Unit Tests must use the web change-scope output." >&2
  exit 1
fi
if ! grep -Fq 'node-version: 24' <<<"$web_tests_block"; then
  echo "Web Unit Tests must use Node 24." >&2
  exit 1
fi
if ! grep -Fq 'id: install' <<<"$web_tests_block"; then
  echo "Web Unit Tests must identify the shared install prerequisite." >&2
  exit 1
fi

independent_condition="if: \${{ !cancelled() && steps.install.outcome == 'success' }}"
condition_count="$(grep -Fc "$independent_condition" <<<"$web_tests_block")"
if [[ "$condition_count" -ne 4 ]]; then
  echo "Audit, typecheck, lint, and unit tests must run independently after install." >&2
  exit 1
fi
for command in \
  'npm audit --audit-level=moderate' \
  'npm run typecheck' \
  'npm run lint' \
  'npm run test'; do
  if ! grep -Fq "run: $command" <<<"$web_tests_block"; then
    echo "Web Unit Tests must run $command." >&2
    exit 1
  fi
  command_line="$(grep -nF "run: $command" <<<"$web_tests_block" | cut -d: -f1)"
  if ! sed -n "$((command_line - 1))p" <<<"$web_tests_block" | grep -Fq "$independent_condition"; then
    echo "$command must use the independent post-install guard." >&2
    exit 1
  fi
done
if grep -Fq 'continue-on-error:' <<<"$web_tests_block"; then
  echo "Web Unit Tests failures must retain their normal failure outcomes." >&2
  exit 1
fi

classifier_block="$(sed -n '/^  classifier-eval:/,/^  test-quality-audit:/p' "$workflow")"
if ! grep -Fq "if: needs.changes.outputs.classifier == 'true' && (github.event_name != 'pull_request' || github.event.pull_request.draft == false)" <<<"$classifier_block"; then
  echo "Classifier Eval must run only for classifier changes (and manual runs), never on every push to main." >&2
  exit 1
fi
if ! grep -Fq 'handler::tests::classify_eval_full::the_full_set_is_graded_on_the_whole_demo' <<<"$classifier_block"; then
  echo "Classifier Eval must run the ignored full-set test." >&2
  exit 1
fi
if ! grep -Fq -- '--ignored' <<<"$classifier_block"; then
  echo "Classifier Eval must run the full-set test with --ignored." >&2
  exit 1
fi

keymap_block="$(sed -n '/^  keymap:/,/^  classifier-eval:/p' "$workflow")"
if ! grep -Fq "needs.changes.outputs.rust != 'true'" <<<"$keymap_block" || ! grep -Fq 'cargo test -p mxr-keymap' <<<"$keymap_block"; then
  echo "Key definition must run mxr-keymap's tests whenever the Rust suites are skipped, so a release bump is checked against the moves it expires." >&2
  exit 1
fi
if ! grep -Fq 'cargo run --quiet -p mxr-keymap --example expired_key_moves' <<<"$keymap_block" || grep -Fq -- '--prune' <<<"$keymap_block"; then
  echo "Key definition must list expired key moves as warnings, and never prune or fail on them." >&2
  exit 1
fi

prune_workflow=".github/workflows/prune-key-moves.yml"
if ! grep -Fq 'workflow_dispatch:' "$prune_workflow" || ! grep -Eq 'cron: "[1-9][0-9]? ' "$prune_workflow"; then
  echo "The key-move prune must run on an off-minute schedule and on demand." >&2
  exit 1
fi
if ! grep -Fq 'token: ${{ secrets.RELEASE_PLEASE_TOKEN }}' "$prune_workflow" || ! grep -Fq 'GH_TOKEN: ${{ secrets.RELEASE_PLEASE_TOKEN }}' "$prune_workflow"; then
  echo "The key-move prune must push and open its PR with RELEASE_PLEASE_TOKEN; a GITHUB_TOKEN PR runs no CI." >&2
  exit 1
fi
if ! grep -Fq 'run: scripts/prune_expired_key_moves' "$prune_workflow"; then
  echo "The key-move prune must run scripts/prune_expired_key_moves." >&2
  exit 1
fi
# A prune that breaks a test tied to a real move must fail the run, not
# open a red PR: the TUI and web tests run between the prune and the PR.
prune_line="$(grep -n 'run: scripts/prune_expired_key_moves' "$prune_workflow" | head -1 | cut -d: -f1 || true)"
tui_line="$(grep -n 'cargo test --quiet -p mxr-tui --lib' "$prune_workflow" | head -1 | cut -d: -f1 || true)"
web_line="$(grep -n 'npx vitest run' "$prune_workflow" | head -1 | cut -d: -f1 || true)"
pr_line="$(grep -n 'gh pr create' "$prune_workflow" | head -1 | cut -d: -f1 || true)"
if [[ -z "$tui_line" || -z "$web_line" || -z "$pr_line" ]] \
  || (( tui_line < prune_line || web_line < prune_line || tui_line > pr_line || web_line > pr_line )); then
  echo "The key-move prune must run the TUI and web tests after pruning and before it opens the PR." >&2
  exit 1
fi

# The workspace runs once in full, with the feature release.yml ships; the
# no-feature job tests only the crates the feature changes.
test_block="$(sed -n '/^  test:/,/^  test-semantic:/p' "$workflow")"
semantic_block="$(sed -n '/^  test-semantic:/,/^  keymap:/p' "$workflow")"
if ! grep -Fq 'name: Test (fast / no semantic)' <<<"$test_block" || ! grep -Fq 'run: cargo nextest run -p mxr -p mxr-semantic' <<<"$test_block"; then
  echo "Test (fast / no semantic) must keep its required-check name and test only mxr and mxr-semantic without the feature." >&2
  exit 1
fi
if grep -v '^[[:space:]]*#' <<<"$test_block" | grep -Eq '(^|[[:space:]])cargo[[:space:]]+build([[:space:]]|$)'; then
  echo "Test (fast / no semantic) must reuse target-cli/debug/mxr built by nextest instead of running cargo build." >&2
  exit 1
fi
if ! grep -Fq 'run: cargo nextest run --workspace --features semantic-local' <<<"$semantic_block"; then
  echo "Test (semantic-local) must run the whole workspace with semantic-local." >&2
  exit 1
fi
for block in "$test_block" "$semantic_block"; do
  if ! grep -Fq "github.event.pull_request.draft == false" <<<"$block"; then
    echo "Both test jobs must skip draft PRs." >&2
    exit 1
  fi
done

# Clippy type-checks every target, so there is no separate check job to need.
if grep -Eq '^  check:|needs:.*\bcheck\b' "$workflow"; then
  echo "CI must not bring back the cargo check job or a dependency on it; Clippy covers it." >&2
  exit 1
fi

# One browser engine in CI: Chromium. WebKit runs by hand (npm run e2e:webkit).
if grep -Fq 'e2e:webkit' "$workflow" || grep -Fq 'mxr-builder' "$workflow"; then
  echo "CI runs Web E2E on Chromium only; WebKit is a manual run." >&2
  exit 1
fi

# Every workflow must parse. An unquoted ": " in a `run:` line (a test filter
# such as `cli_journey:: daemon_lifecycle::`) makes the whole file invalid, and
# GitHub then runs nothing from it: release.yml stopped building tagged
# releases this way for 0.6.190-0.6.192.
for file in .github/workflows/*.yml .github/workflows/*.yaml; do
  [ -e "$file" ] || continue
  if ! ruby -ryaml -e 'YAML.load_file(ARGV[0])' "$file" 2>/dev/null \
    && ! python3 -c 'import sys, yaml; yaml.safe_load(open(sys.argv[1]))' "$file" 2>/dev/null; then
    echo "$file is not valid YAML; GitHub would run none of its jobs." >&2
    exit 1
  fi
done

if ! grep -Fq 'range="$(scripts/secret_scan_range.sh "${EVENT_NAME}" "${BASE}" HEAD)"' <<<"$secret_scan_block" ||
  ! grep -Fq 'gitleaks git . --redact=20 --verbose --log-opts="${range}"' <<<"$secret_scan_block"; then
  echo "Secret Scan's history step must scan the range from scripts/secret_scan_range.sh, never every fetched branch." >&2
  exit 1
fi

# .cargo/config.toml sets target-dir = "target-cli", so every root-workspace
# rust-cache step must point at target-cli and save only on main.
if python3 -c 'import yaml' 2>/dev/null; then
  python3 - <<'PY'
import glob, sys, yaml

for path in sorted(glob.glob(".github/workflows/*.yml") + glob.glob(".github/workflows/*.yaml")):
    with open(path, "r", encoding="utf-8") as fh:
        doc = yaml.safe_load(fh) or {}
    for job_id, job in (doc.get("jobs") or {}).items():
        if not isinstance(job, dict):
            continue
        for step in job.get("steps") or []:
            if not isinstance(step, dict):
                continue
            uses = str(step.get("uses") or "")
            if uses != "./.github/actions/rust-cache" and not uses.startswith("Swatinem/rust-cache"):
                continue
            wrapped = uses.startswith("./")
            with_cfg = step.get("with") or {}
            raw_workspaces = str(with_cfg.get("workspaces") or (". -> target-cli" if wrapped else "")).strip()
            entries = [line.strip() for line in raw_workspaces.splitlines() if line.strip()]
            if not entries:
                sys.stderr.write(f"{path} ({job_id}): Swatinem/rust-cache must set with.workspaces\n")
                sys.exit(1)
            for entry in entries:
                parts = [p.strip() for p in entry.split("->")]
                ws = parts[0]
                if ws.startswith(("examples/", "clients/", "packages/")):
                    continue
                if len(parts) != 2 or ws != "." or not (parts[1] == "target-cli" or parts[1].startswith("target-cli/")):
                    sys.stderr.write(f"{path} ({job_id}): root rust-cache must target target-cli or target-cli/..., got {entry!r}\n")
                    sys.exit(1)
                if not wrapped:
                    sys.stderr.write(f"{path} ({job_id}): the root workspace must use ./.github/actions/rust-cache, so a release keeps its caches\n")
                    sys.exit(1)
PY
else
  ruby -ryaml -e '
    Dir.glob(".github/workflows/*.{yml,yaml}").sort.each do |path|
      doc = YAML.load_file(path) || {}
      (doc["jobs"] || {}).each do |job_id, job|
        next unless job.is_a?(Hash)
        (job["steps"] || []).each do |step|
          next unless step.is_a?(Hash)
          uses = step["uses"].to_s
          wrapped = uses == "./.github/actions/rust-cache"
          next unless wrapped || uses.start_with?("Swatinem/rust-cache")
          with_cfg = step["with"] || {}
          entries = (with_cfg["workspaces"] || (wrapped ? ". -> target-cli" : "")).to_s.lines.map(&:strip).reject(&:empty?)
          abort "#{path} (#{job_id}): Swatinem/rust-cache must set with.workspaces" if entries.empty?
          entries.each do |entry|
            parts = entry.split("->").map(&:strip)
            ws = parts[0]
            next if ws.start_with?("examples/", "clients/", "packages/")
            dst = parts[1].to_s
            unless parts.length == 2 && ws == "." && (dst == "target-cli" || dst.start_with?("target-cli/"))
              abort "#{path} (#{job_id}): root rust-cache must target target-cli or target-cli/..., got #{entry.inspect}"
            end
            abort "#{path} (#{job_id}): the root workspace must use ./.github/actions/rust-cache, so a release keeps its caches" unless wrapped
          end
        end
      end
    end
  '
fi

rust_cache_action=".github/actions/rust-cache/action.yml"
if ! grep -Fq "save-if: \${{ inputs.save == 'true' && github.ref == 'refs/heads/main' }}" "$rust_cache_action"; then
  echo "The rust-cache action must save only on main." >&2
  exit 1
fi
if ! grep -Fq 'scripts/hide_workspace_version.sh hide' "$rust_cache_action" ||
  ! grep -A3 -F 'if: always()' "$rust_cache_action" | grep -Fq 'scripts/hide_workspace_version.sh restore'; then
  echo "The rust-cache action must hide the workspace version from the key, and always put it back." >&2
  exit 1
fi

echo "ci_workflow_test: ok"
