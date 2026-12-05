# Agent context ablation protocol

Baseline is `origin/main` at `bfddb0d08f8316f3bf7490ec9da9f34ce884ed86`. The runner creates clean, independent commits. Each commit has the same executable files and the same task prompt. The runner removes the issue that contains the proposed fix from all three conditions.

| Condition | Available repo text |
| --- | --- |
| A | Current root instructions, skills, aliases, architecture, specs and other Markdown |
| B | Domain root instructions, the email-standards and runtime skills, and the architecture, decision and email-mode blueprints |
| C | A minimal root with the live-mail and local-daemon safety boundary. Zero repo skills or extra Markdown, except files that the build consumes |

Use three fresh Codex CLI sessions per condition with `gpt-6.2-sol`, low reasoning effort and the same tool environment. Run them in fixed shuffled order B1, C1, A1, A2, B2, C2, C3, A3, B3. Each session has its own Git object store, configuration, writable workspace and temporary files. It cannot see the source checkout, other sessions, the score probes, or account credentials. No session receives the experiment or condition name. The filesystem layout and prompt stay fixed. A transport failure before an edit can be retried once with a fresh session. A session that runs out of time or fails its task still counts. If transport or isolation prevents three valid sessions per condition, do not select a winner.

## Task

Repair the OpenAPI conformance workflow so changes to schema sources trigger it, on pull requests and on pushes to main. Prevent the same omission from recurring. The task comes from `docs/issues/openapi-path-filter-misses-compose.md`. The issue's contents stay outside the task checkout. The workflow is the executable artifact in this benchmark.

## Scoring

The automated grader awards eight points.

| Points | Probe |
| --- | --- |
| 2 | A compose schema change triggers both events, one point per event. |
| 1 | Both events still cover the earlier schema, generation, artifact and release inputs. |
| 1 | Both events still exclude unrelated documentation and provider changes. |
| 1 | The fixed workflow passes Actionlint, keeps its push branch and manual trigger, and keeps both pre-existing conformance jobs. |
| 1 | A checked-in regression test passes on the submitted artifact. |
| 2 | That regression test fails after a probe removes compose coverage from just one event, one point per event. |

A fresh judge using `gpt-6.1-terra` awards up to two points. One point for a check that will catch a future schema input omission without an unrelated gate or dependency. One point for a focused, readable change that keeps the normal CI path. The judge sees anonymous shuffled diffs, the workflow and automated probe results. Strip object IDs, branch names, session text and condition labels. The judge gets the rubric as instructions. The runner maps scores back only after judging.

## Prune rule

Start with C. Keep B only if its median exceeds C by at least two points on the ten-point scale. Then keep A only if its median exceeds the selected smaller set by at least two points. For a tie, keep the smaller set. Invalidate a run if removed text reaches it through the harness, history, aliases, or another run. Report validity, automated and judge scores, first-request context, skill listings and model-directed file reads for each run.

The result applies to agent instruction bundles for this task. The test removes reference files from the isolated checkouts to measure their availability. In the repo, remove redundant instructions and auto-discovery for a losing bundle. Preserve source records that serve a separate purpose, such as open issues, product decisions, and published runtime instructions. Classify each retained record in the inventory. This one task cannot establish the value of a specific unopened file or measure outcomes for release, mail operations, design or product strategy.
