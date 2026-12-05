# Minimal repo instructions tied full context at 9/10

All nine runs fixed the OpenAPI CI trigger and passed all eight automated probes. The blinded judge awarded each run one of two points. Neither larger bundle met the two-point threshold in the [registered protocol](protocol.md) at commit `48818896f`.

| Repo text | Scores | Median | First request message bytes | Median input tokens over the turn |
| --- | --- | ---: | ---: | ---: |
| A · Full | 9, 9, 9 | 9 | 40,802 | 136,993 |
| B · Domain | 9, 9, 9 | 9 | 34,431 | 98,617 |
| C · Minimal | 9, 9, 9 | 9 | 33,069 | 99,284 |

The full bundle added 7,733 bytes to the first request and 37,709 median input tokens over a turn compared with C. Turn totals include tool exchanges and cached inputs. B's first request was larger than C's, and B used 667 fewer median input tokens over the turn. These are measurements from three runs per bundle. [Per-run probes and judge reasons](scorecard.json)

## Only one skill body reached the model

The runner made nine clean commits from `origin/main` at `bfddb0d08f8316f3bf7490ec9da9f34ce884ed86`. All nine executable trees matched. The runner removed the issue that describes the fix from every checkout and captured each session's requests, command transcript, and file-open events. The skill catalogs matched their assigned checkout. Four bundled Codex skill descriptions appeared in every condition. No user-level skills, previous sessions, or scored answers reached the sessions.

The initial request carried the root file and listed eight repo skill descriptions in A, two in B, and zero in C. All three A runs then read the `mxr-development` skill body. They also attempted a Cargo build that the workflow-only sandbox could not run. The other seven skill bodies and all skill reference files stayed out of tool output. No architecture or spec Markdown appeared in tool output.

Of the 503 paths in the tested text set, 25 had no observed file open. One A run used a broad `rg` query that opened most of the documents without returning their prose. The file exposure log records both the host file-open events and matched text in command output. A dash marks an empty column. A skill listed in the request can affect a run even if the model leaves its body unopened. [File-by-file exposure](file-exposure.tsv)

The judge received anonymous diffs, parsed workflow artifacts, and probe results. The judge saw neither transcripts nor condition labels. The judge's recurring deduction was that each regression test listed today's schema crates. Every patch passed with compose covered, and every test failed when either event lost that coverage.

## CI owns the converted rules

- The OpenAPI workflow watches compose on both events. The regression derives direct workspace schema dependencies from Cargo metadata. It rejects missing push coverage, missing PR coverage, and a new schema dependency without a trigger. [Workflow](../../../.github/workflows/openapi-conformance.yml) · [Regression test](../../../scripts/openapi-freshness.test.mjs)
- The Rust module check rejects file overrides, including conditional ones. The existing Cargo gate owns workspace dependency boundaries. [Module check](../../../scripts/check-rust-module-paths.mjs) · [Cargo gate](../../../scripts/check_architecture_boundaries.sh)
- Playwright reads its main suite from the journey registry. Web lint rejects unlisted files, duplicate capability IDs, and temporary spec names. Review still decides whether a new journey exercises a core workflow. [Registry](../../../apps/web/e2e/journeys.json) · [Web lint](../../../apps/web/scripts/check-e2e-journeys.mjs)

The root tested in condition C was 112 bytes, down from 4,667. The shipped root keeps the mail trust boundary explicit and retains the rule to commit the previewed selection. The test suite covers only some preview paths. The repo no longer auto-loads any skills. The installable mail skill still has a public installation path for users who explicitly add it to their own projects. The architecture and data-model pages point to the Cargo graph, Rust types, tests, and migrations in place of copied declarations. Decisions, research, open issues, and public reference keep their role as source records. [Root instructions](../../../AGENTS.md) · [Public install guide](../../../site/src/content/docs/guides/agent-skill.md)

## The inventory records each classification and its basis

The inventory lists 603 tracked files and two members of the legacy skill archive by byte size at the baseline. It includes every tracked Markdown and MDX file, skill, skill alias, public agent guide, and identified rule file. The baseline contains no Cursor rules.

The ledger records 42,758 claim groups with source line spans. Each row says whether the passage restates code or types, can be checked by a machine, or needs judgment. Named reviews support the cuts above. The bulk pass uses text patterns for possible checks and defaults unresolved passages to judgment. A candidate label alone did not justify deletion. [File inventory](files.tsv) · [Compressed claim ledger](claims.tsv.gz)

This experiment tested one workflow fix. It supports removing the larger instructions as default context for that task. The value of separate documents or skills on release, mail, design, and product work remains open. The safety boundary appeared in every condition. This report records the original runs. Those runs shared the host network namespace. The current runner isolates each session network and routes model requests through a Unix socket.

## Reproduce the inventory and scores

Run these commands from the repository root. The eval runner needs Linux Bubblewrap, the Codex CLI distribution, Node, Actionlint, and an available account for the configured gateway. The grader also needs PyYAML.

```bash
python3 scripts/agent-context-eval/inventory.py /path/to/inventory
python3 scripts/agent-context-eval/run.py /path/to/new-run \
  --codex /path/to/codex/bin/codex --node /path/to/node/bin/node \
  --actionlint /path/to/actionlint
python3 scripts/agent-context-eval/audit.py /path/to/new-run
python3 scripts/agent-context-eval/grade.py /path/to/new-run \
  --codex /path/to/codex/bin/codex --node /path/to/node/bin/node \
  --actionlint /path/to/actionlint
```
