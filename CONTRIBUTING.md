# Contributing to mxr

## Dev setup

```bash
git clone https://github.com/planetaryescape/mxr
cd mxr
cargo build -p mxr
scripts/cargo-test -p mxr --test integration cli_help::
```

If you need the docs site too:

```bash
cd site
npm ci
npm run build
```

## Non-negotiables

- local-first first
- SQLite is canonical state
- search index is rebuildable
- daemon is the system
- TUI and CLI are both clients
- web is also a client of daemon IPC
- provider-specific logic stays in adapter crates
- compose uses `$EDITOR`
- rules are deterministic before they are clever
- plain-text-first rendering wins over flashy rendering
- semantic search is an `mxr-platform` feature, not a core mail primitive
- semantic embeddings stay local
- semantic indexing uses real text extraction only; do not casually reintroduce OCR
- lexical exactness and semantic recall are different layers; do not blur them

## IPC boundaries

Classify every IPC addition before you add it:

1. `core-mail`
2. `mxr-platform`
3. `admin-maintenance`
4. `client-specific`

Rules:

- Core mail/runtime should stay boring and stable.
- mxr platform capabilities are first-class. Do not bury them as misc.
- Admin surfaces stay in IPC, but separate them mentally and in code from the mail contract.
- Client-specific shaping stays in clients.
- The daemon serves reusable truth/workflows, not screen payloads.

## Crate boundaries

Keep these intact:

1. `mxr-core` depends on nothing internal.
2. `mxr-protocol` depends only on `mxr-core`.
3. Provider crates depend on `mxr-core` plus shared mail utility crates only (`mail-parse`, `outbound`).
4. `mxr-store` and `mxr-search` depend only on `mxr-core`.
5. `mxr-sync` depends on `core + store + search`.
6. `mxr` (daemon crate) is the integration point.
7. `mxr-tui` and `mxr-web` are client crates. They may use local utility crates (`config`, `compose`, `reader`, `mail-parse`), but never daemon/store/search/sync/provider crates.
8. Do not use `#[path]` includes to simulate crate boundaries.

Semantic boundary:

- `mxr-semantic` is the local dense-retrieval/runtime layer
- sync may persist semantic chunk data even when semantic retrieval is disabled
- embeddings are generated only when semantic is enabled or explicitly reindexed
- field-aware hybrid search semantics are intentional
- OCR is out of scope for active semantic indexing

Lifecycle guardrails:

- sync itself guarantees SQLite persistence + lexical freshness
- daemon post-sync work ingests semantic chunks for changed messages
- lexical startup repair is mandatory and rebuilds from SQLite
- semantic readiness is optional derived state; do not make core mail depend on it

Repo reality:

- The product/install/package surface is the repo-root package `mxr`.
- Internal crates under `crates/` are real workspace crates and are private by default (`publish = false`).
- The IMAP adapter depends on the published `mxr-async-imap` fork from crates.io; vendored source is not part of the workspace boundary model.
- Provider paths are `provider-gmail`, `provider-imap`, `provider-outlook`, `provider-smtp`, and `provider-fake`.
- `crates/web` is a current client/bridge surface.

## Required checks

Run checks for the surface you changed. For Rust changes, update the floating
stable toolchain, inspect the affected packages, and run the scoped gate:

```bash
rustup update stable
scripts/pre-pr-rust-gate --list
scripts/pre-pr-rust-gate
scripts/cargo-test -p <changed-crate> --tests
cargo build -p mxr
```

The gate checks formatting, Clippy for touched crates, architecture boundaries
and dependency policy. CI runs the workspace checks, tests, SQLx offline check,
Rustdoc and builds when the changed paths require them. Use `--full` only to
reproduce a CI failure that cannot be narrowed to one crate.

When you edit `.github/workflows/`, run the workflow contract tests before pushing:

```bash
bash scripts/ci_workflow_test.sh
bash scripts/release_workflow_test.sh
```

`.cargo/config.toml` sets `target-dir = "target-cli"`, so every root-workspace
`Swatinem/rust-cache@v2` step must set `workspaces: ". -> target-cli"` (or
`". -> target-cli/llvm-cov-target"` for `coverage`) and restrict writes with
`save-if: ${{ github.ref == 'refs/heads/main' }}`. `release.yml` and
`desktop-signed.yml` must not use `Swatinem/rust-cache`, and `Test (fast / no semantic)`
reuses `target-cli/debug/mxr` from `cargo nextest` instead of running `cargo build`.

When adding an MCP tool, register its authority in
`crates/assistant/src/gate.rs` and its step wording in
`crates/daemon/src/assistant/titles.rs`. Run
`scripts/cargo-test -p mxr --lib assistant::` as well as the MCP crate tests;
the host checks that every exposed tool has both entries.

On a shared agent workstation, queue heavy commands with
`agent-work run -- <command>` and keep workers at five or fewer. The dotfiles
Cargo wrapper already queues Cargo; do not nest another queue around it.
Use a separate target directory for each worktree.

### Run the TUI against a development daemon

For UI-only edits, build the standalone client. It uses the same Ratatui
entry point and HTML worker as the shipped TUI. The daemon stays running
between edits. Rebuild the daemon when you change its implementation or
the protocol.

Start a fake mailbox once in a shell at the workspace root:

```bash
profile=$(mktemp -d)
export MXR_INSTANCE=mxr-ui-dev MXR_CONFIG_DIR="$profile/config"
export MXR_DATA_DIR="$profile/data" MXR_SOCKET_PATH="$profile/mxr.sock"
export MXR_FAKE_DATASET=small MXR_FAKE_SPOOL_DIR="$profile/spool"
export MXR_DAEMON_ADDR="unix://$MXR_SOCKET_PATH" MXR_KEYCHAIN=off MXR_ACTIVITY=off
mkdir -p "$MXR_CONFIG_DIR" "$MXR_DATA_DIR" "$MXR_FAKE_SPOOL_DIR"
cat > "$MXR_CONFIG_DIR/config.toml" <<'TOML'
[llm]
enabled = false
[accounts.synthetic]
name = "Synthetic"
email = "synthetic@example.com"
[accounts.synthetic.sync]
type = "fake"
[accounts.synthetic.send]
type = "fake"
TOML
cargo build --locked --bin mxr
target_dir=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
"$target_dir/debug/mxr" daemon --foreground --no-bridge >"$profile/daemon.log" 2>&1 &
daemon_pid=$!
for _ in $(seq 1 100); do
  [ -S "$MXR_SOCKET_PATH" ] && break
  kill -0 "$daemon_pid" 2>/dev/null || { cat "$profile/daemon.log"; exit 1; }
  sleep 0.1
done
[ -S "$MXR_SOCKET_PATH" ] || { echo "daemon did not bind $MXR_SOCKET_PATH"; cat "$profile/daemon.log"; exit 1; }
"$target_dir/debug/mxr" sync --wait
```

Once the daemon is ready, use the same shell for each UI edit:

```bash
cargo build --locked -p mxr-tui --features dev-runner --bin mxr-tui-dev
"$target_dir/debug/mxr-tui-dev"
```

The standalone client connects only to an isolated daemon whose
`$MXR_DATA_DIR/daemon.identity` matches the client's `MXR_INSTANCE`,
`MXR_CONFIG_DIR`, `MXR_DATA_DIR`, and PID, and whose stored and configured
accounts all use the `fake` provider. If the daemon is unavailable or rejected,
check `$profile/daemon.log`. To stop the daemon, run `kill -INT "$daemon_pid"`.

For test-quality and web-facing changes, also run:

```bash
scripts/pre-pr-test-gate
```

That gate validates the test-quality audit script, runs strict test-quality
audit, and runs the web typecheck/lint/unit test suite.

Test helpers may use narrow `#[expect(clippy::...)]` annotations when
panic/unwrap/default-mutation keeps fixture failures clearer. Keep the
annotation on the smallest test module or function that needs it, and include
the reason.

Comments are ratcheted: CI fails when a file gains a comment, and when a file
loses one without the baseline being lowered. Say it in code instead (a name, a
type, a test). Put a code decision and its reason in `docs/code-decisions/`,
a product or architecture decision in `docs/blueprint/15-decision-log.md`, and
a workaround's fix in `docs/issues/`.
Keep license headers, tool directives, and comments that explain a verified
external constraint. Keep doc comments that define public contracts or supply
generated CLI help or API descriptions. Doc comments and tool directives
(`// SAFETY:`, lint suppressions) are not counted. After deleting comments, lock the lower count in:

```bash
node scripts/comment-ratchet.mjs --update
node scripts/comment-ratchet.mjs
```

`node scripts/comment-ratchet.mjs --list <path>` lists counted comments. `--stats` shows the totals.

The same CI job runs `node scripts/check-rust-module-paths.mjs` (and its test `scripts/check-rust-module-paths.test.mjs`) to reject `#[path]` overrides in Rust code. Web lint runs `apps/web/scripts/check-e2e-journeys.mjs` so Playwright specs stay registered in `apps/web/e2e/journeys.json`. OpenAPI CI runs `node --test scripts/openapi-freshness.test.mjs` to verify that `.github/workflows/openapi-conformance.yml` watches every direct workspace schema dependency from Cargo metadata.

If you touch the docs site:

```bash
cd site
npm ci
npm run build
```

## Real-system verification

Green unit tests are not enough. For user-facing work, also test the real flow:

```bash
cargo run -- daemon --foreground
mxr status
mxr search "label:inbox"
mxr doctor --check
```

If you changed rules, exports, labels, notify, events, or logs, exercise the matching CLI surface too.

If local dev state gets messy, prefer the built-in reset flow over manual file hunting:

```bash
mxr reset --hard --dry-run
mxr burn --dry-run
```

That wipes rebuildable local runtime state only. It does not delete `config.toml` or system credentials by default.

## Measuring local navigation

```sh
python3 scripts/perf-mail-views.py --repeat 3 --budget-ms 250
```

Use [Measure local mail views](docs/contributing/mail-view-performance.md) to
separate migration, startup, fact reuse, response-cache hits and browser
costs. The sweep changes no mail and prints timings only. Run restart and
invalidation tests on isolated profiles, never on real mail.

## Measuring the classifier

`mxr classify eval` grades how mxr sorts mail against labelled scenarios
(blueprint 32). It is read-only and local, and changes no classification.
There are two sets:

| Set | Grades | Takes | Run it |
|---|---|---|---|
| `--set quick` (the default) | the 185 labelled emails of the hand-written demo mail and the near-miss twins | seconds | after every change to sorting |
| `--set full` | every labelled email in the mailbox: on the 50,000-message demo, the hand-written mail plus all of the generated mail (about 38,700 emails across both accounts) | tens of seconds once the demo is seeded | before you open a PR that can move an answer; CI runs it |

```bash
mxr demo
mxr classify eval --set quick
mxr classify eval --set full
mxr classify eval --set full --format json    # every mismatch
```

For every stored email that a scenario labels, it compares three answers with
the label: who sent it (`person`, `list`, `machine`, `screened_out`), its home
(`messages`, `updates`, `reading`, `spam`, `screened_out`) and whether a record
was made. It prints the accuracy per question.

What an email asks of you is not a yes or no, and it has no accuracy line:
nearly every email asks nothing, so accuracy would measure the true negatives.
Each label (label schema v3) lists the items the email should make, each with a
kind of ask from blueprint 37 (`pay`, `fix_payment`, `sign`, `verify`, `reply`,
`send`, `provide`, `upload`, `book`, `attend`, `renew_or_cancel`, `register`,
`contact`, `other`), a direction (`asks_you`, or `you_promised` for your sent
mail), the counterparty, the amount and the due words, plus whether a reply is
owed. Annotated items also grade the exact source quote, actor and state.
`Row::from_asks` in `crates/daemon/src/handler/classify_eval_asks.rs` builds
measured items from stored asks and their linked task rows. The eval matches
these to expected items by kind and direction.

The read-only packet takes assessments and task rows from one SQL snapshot.
An ask counts as a delivered task only when its current fingerprint and unit
provenance link to a stored row. Amount, currency, due date and counterparty
come from that row; action, actor, state and exact quote come from the stored
ask. Incomplete bodies and unsettled projection retries remain pending. A
missing task after projection has settled counts as a miss; user-corrected
rows are excluded from classifier measurement, including after later mail
changes their source fingerprint. Correction authority is read in the same SQL
snapshot as the current automatic projection links.

The historical `attend` reporting bucket includes RSVP response tasks. Calendar
asks retain their stored `Reply` action, owner and pending state; reporting an
RSVP in this bucket does not assert a promise to attend. Ordinary reply asks
retain `reply`. The packet excludes tasks born expired, as the product does.

- true positives, false positives, false negatives, precision and recall per
  kind of ask, and for all kinds together;
- exact match for the amount (value and currency), the due date and the
  counterparty on the matched items, split into missing, wrong and spurious.
  A due date is graded by its value: a label states it as hours after the
  email's own date (`Due::AfterSent`), because dates in the corpus follow the
  seed clock, and the eval compares that day with the day the row resolved to
  (in the daemon's time zone, `handler/todos.rs` `pass_config`). Weekday words
  (`Due::Words("Friday")`) are read by the to-do code's own date reader from the
  email's date, so they grade the row against that reader. A value the eval
  cannot resolve is reported as `present`, never as exact;
- duplicates (two rows for one expected item) and merges (one row standing for
  two accounts of one sender, which today's dedup key does);
- twin-pair accuracy, where both members of a pair must be right: no missed
  item, no extra row, every matched field exact, and the reply owed as
  labelled. The same is reported over the pairs whose members ask different
  things (an item, a reply owed, or both);
- reply owed, graded as its own question against Your turn as the desk reads
  it for one message: `mail_kind::requires_reply` (a request directed to you from
  a sender that classifies as a person, `mail_kind.rs:408-418`, the call at
  `desk_lanes.rs:483`) with nothing you sent after it in the thread
  (`desk_lanes.rs:438`: a latest message of yours is Waiting). The lane's other
  gates (copied threads, decay, snoozes, the screener) are not mirrored;
- slices by sender kind (person, organisation, platform, list), locale (en-GB,
  en-ZA, en-US), template family and visible against held-out phrasing.

The quick set lists every mismatch with the scenario id, provider id, expected
answer, actual answer and the rule that decided it. The full set can be wrong
thousands of times, so its table groups mismatches into clusters (same
scenario, question, expected and actual answer), biggest first, with one
example each; `--format json` has every one. Home is the stored assessment used by the modes, arrivals and Inbox chips,
including historical mail with no arrivals row. Evaluation never creates or
repairs assessments: missing or stale answers count as `not_placed` and are skipped
for both who and home accuracy. Startup and ingest
reconcile historical mail in bounded thread pages. Unit fixtures that bypass
ingest must explicitly call `assessments::reconcile_account` before grading.

Sync materializes only the upserted messages' threads. SQLite input triggers
advance account-scoped sender generations for history dependants and mail
whose sender you just wrote to. These tokens participate in thread CAS immediately,
without rewriting all of a common sender's threads during ingest. Each dirty page
selects at most 100 threads; saving a batch acknowledges their observed sender
generations. A newer sender mutation keeps earlier pages eligible for the next
sweep. Aliases and teaching-rule changes can invalidate
many threads. The background reconciler drains bounded dirty pages and retries
pending arrivals; startup also covers historical mail. Read flags, inbox changes,
arrival placement and contact refresh timestamps do not change a home. Changes
to Spam/Trash boundaries still do.

Assessment batches compare local and sender generations and commit atomically.
An empty, settled batch checks generations in one reader snapshot without taking
the writer; dirty acknowledgements still use the same writer CAS as new answers.
After three input races, projections show pending: Inbox and arrivals retain the
email as sorting, while modes wait for a stored answer. The single-message kind
request returns retryable `classification_pending` rather than guessing a kind.
Database failures remain errors. Keep the concurrent-mutation regressions in
`handler/tests/arrivals.rs` green when changing inputs or projection loaders.

Bump `mxr_core::assessment::CLASSIFIER_POLICY_VERSION` whenever a judge or the
resolver changes its answer. Matching policy and input fingerprints deliberately
reuse the stored answer without judging again. Activation selects that version
and bounded startup/ingest reconciliation; evaluation never repairs it. Old
version rows remain available for explicit comparisons.

The asks facet uses a separate `asks-r2c-17` policy in the
assessment table. Its records include sent mail; home assessments remain
inbound-only under `r2-1`. Inspect the stored facet and pending message IDs
in `mxr modes why MESSAGE_ID --format json`. To do, Your turn, Waiting on and relationship commitments read the stored
answer; item projection retries persist across restart. See the
[implementation contract](docs/implementation/r2c-asks/README.md) before
connecting another consumer or changing replay, correction or freshness rules.

`mxr classify report --limit 1000 --format json` counts stored fallbacks by
home, sender kind, deciding rule and observed address/header/body facts. `mxr classify eval --compare POLICY`
compares homes only when that policy version is retained locally. Coverage names compared emails, missing previous answers and pending current assessments. An
unavailable pre-R2 version is reported as unavailable; source snapshots are
not executed runtime history. Labels state what mxr should do, not what it does today, so a
gap shows up as a mismatch.

The full set also reports held-out accuracy on its own line, per question.
Each family of generated mail (below) keeps a fixed share of its phrasings out
of the mail you read while changing a judge, in
`crates/provider-fake/src/fixtures/scenarios/held_out.rs`. If held-out accuracy
falls behind the overall figure, the change taught a judge the generator's
wording, not the mail. Do not read `held_out.rs` while you change a judge, and
do not tune against it.

### Where the labels live

They are in `crates/provider-fake/src/fixtures/scenarios/`:

- `curated.rs` states the outcome the hand-written demo fixtures describe in
  prose.
- `twins.rs` builds near-miss pairs that differ in the one fact that should
  change the answer, and `twins_asks.rs` the pairs for every shape blueprint 37
  lists (marketing with pay words against an invoice, a Direct Debit offer
  against a notice, a decline resolved against a current one, a credit note
  against a balance, a final reminder with and without money owed, a platform
  announcement against a personal invitation, your request against your
  promise, a forwarded letter against a direct request, two accounts from one
  sender, pounds, euros and rand, a group ask against a copied one against an
  ask to you alone, a conditional ask against an unconditional one, a
  pleasantry against a question, an answered ask against an open one) and
  en-ZA phrasings. `held_out.rs` also holds two whole template families
  (a school's consent form, a vet's balance) that no other scenario shares,
  reported apart as held-out. The twins are not in the 50,000-email demo,
  because they would shift its message numbering and the counts its tests
  read, so the daemon test grades them (below).
- `leak_guard.rs` is the leak guard: a baseline that reads only the surface of
  an email (its subject words with digits masked, its sender and a length
  bucket), trained on every other labelled email, must not get both members of
  more than 40% of the twin pairs whose answers differ (an item, a reply owed,
  or both). If it does, the corpus
  gives its answer away and a judge could score well without reading the mail.
- `bulk/` builds the rest of the generated demo from scenario families. A
  family is a kind of mail (a colleague's thread, a thread you were only copied
  on, an order, a bill, a booking, a newsletter, spam...). It says who writes
  at each message position of its thread and what the answers are there, so one
  thread can mix answers, and it has several phrasings of the same mail. Which
  family and phrasing a thread uses is a function of its number alone, so a
  page, a fetch and a label for any of the 50,000 emails are all recomputed
  from the index and nothing is held in memory.

An item's counterparty, amount and due words are what the email says, never
what the code finds: Review any label that rests on a judgement call. A date
written from the seed clock cannot be a label, so an item says only that a
dated deadline is stated as hours after the email's own date
(`Due::AfterSent`), or names clock-free words (`Due::Words("Friday")`).

Dated asks need care. A to-do is shown only while its deadline is open, so a
family that asks for something by a date puts one thread in thirty in the last
hours (the ask is live: a to-do) and the rest at least two months back (the
deadline passed before the mail was found: no to-do, as
`todo-event-already-over` says). The label follows the dating.

### Tests

```bash
scripts/cargo-test -p mxr-provider-fake --lib scenarios       # labels, families, seed clock
scripts/cargo-test -p mxr --lib -- handler::tests::classify_eval
```

The second runs the quick-set snapshot and a few full-set checks on a small
generated demo. It syncs the mail, runs the post-sync classification
(to-dos, records, deliveries, arrivals placement) and snapshots the
per-question counts and the sorted mismatch list. A change to sorting shows up
as a snapshot diff: review it and accept it only when every changed answer is
intended. The demo instance also seeds screener decisions and rules, so its
numbers can differ slightly from the snapshot.

The whole 50,000-message demo is one more test, marked `#[ignore]` so the
workspace test jobs skip it. CI runs it in the "Classifier Eval (full set)"
job when a pull request or a push to `main` changes the code that decides a
graded answer (the demo generator, the detectors, the daemon's post-sync
classification or the eval; the list is in `scripts/ci_change_scope.sh`), and
on a manual CI run. Other changes skip it, including store, sync and
dependency changes that could still move an answer; run it locally after one
of those. It snapshots the summary: per-question accuracy,
held-out accuracy, counts and the mismatch clusters (never one line per
email). Run it locally only when you need to, because it takes a few minutes
and a lot of CPU:

```bash
agent-work run -- scripts/cargo-test -p mxr --lib -- --ignored \
  handler::tests::classify_eval_full::the_full_set_is_graded_on_the_whole_demo --nocapture
```

Accept a changed snapshot with `INSTA_UPDATE=always` on that run, and read the
diff first: it is the list of answers your change moved.

### The per-kind floor

`crates/daemon/src/handler/tests/classify_eval_floor.json` holds the precision
and recall each kind of ask reached, for the quick and the full set. The quick
snapshot test and the full-set test (which CI runs) fail when any kind falls
below its floor, so a change cannot lose recall on one kind behind a gain on
another. A kind with no expected items, or nothing found, has no floor for the
number that is undefined. A kind that found nothing when the floor was set may
gain true positives, but a false positive in it fails, so a new wrong row
cannot hide behind a gain elsewhere.

The floor only goes up. After a change that improves a kind, raise it:

```bash
MXR_RAISE_CLASSIFY_FLOOR=1 scripts/cargo-test -p mxr --lib -- handler::tests::classify_eval::
MXR_RAISE_CLASSIFY_FLOOR=1 agent-work run -- scripts/cargo-test -p mxr --lib -- --ignored \
  handler::tests::classify_eval_full::the_full_set_is_graded_on_the_whole_demo
```

That rewrites the file with the better of the old and the measured value for
every kind. Review the diff. To lower a floor on purpose (a label was wrong, a
kind was retired), edit the file by hand and say why in the commit.

### Recorded model responses

No eval question reads a language model yet: the LLM is off by default. When
one does, every model call the eval makes goes through
`mxr_llm::recorded::RecordedProvider`, which wraps any `LlmProvider` and keys a
call by model, prompt version, schema version and a hash of the request
(messages, `max_tokens`, temperature). It is for evals and tests; the daemon
never builds it.

- Replay is the default, and what CI always does. A call with no recording is an
  error that names the key (`no recording for model / prompt p / schema s /
  input hash`); it never reaches a live model.
- Record is opt-in and never runs in CI: when the `CI` environment variable is
  set, replay wins whatever `MXR_LLM_RECORD` says. Set `MXR_LLM_RECORD=1`
  locally and build the provider with
  `RecordedProvider::from_env`, which then calls the live provider you give it
  and writes one file per key, in a fixed field order, into the recordings
  directory the test names. The same inputs give the same files.

Re-record only when a prompt, a schema or a model changes, and review the claim
diff: the recording holds the request beside the answer, so the diff shows which
claims moved. Check in the recordings with the change that needed them.

### Adding a scenario

State the answer a person would want, not today's answer, and never shape a
label to match what the code does. Put the reasoning in a `Review` if the
label is a judgement call. Change `LABEL_SCHEMA_VERSION` when the questions
themselves change. A new family needs a phrasing for each message position,
at least two held-out phrasings in `held_out.rs`, and no date written into its
text: write `{date}` or `{due}`, which come from the email's own date, because
`bulk_dates_follow_the_seed_clock` fails a date that stays fixed.

## Running the daemon

`mxr daemon --foreground` is the canonical manual-test entrypoint. Keep it running in one terminal, then use a second terminal for CLI smoke tests like `mxr status`, `mxr sync --status`, `mxr search`, and the mutation flow you changed.

## PR process

1. Fork the repo.
2. Create a focused branch from `main`.
3. Keep the diff surgical.
4. Run the required checks.
5. Open a PR with enough context to reproduce and verify.

CI must pass before review or merge.

## Rules for changes

- Keep blast radius small.
- Do not refactor adjacent code unless the task requires it.
- Add tests for new behavior.
- Prefer integration coverage over mock-heavy unit tests.
- Do not wire a daemon feature for only one client surface when both TUI and CLI need it.
- If you touch semantic search, update both code and docs. The behavior is subtle enough that stale docs become bugs.

## Adapter work

Adapter crates are replaceable by design.

When adding or changing an adapter:

1. Keep provider-specific code inside the adapter crate.
2. Map into the mxr internal model, not the other way around.
3. Validate against fake/conformance coverage.
4. Document any provider semantic mismatch honestly.

## Docs and release hygiene

- Update `README.md` for changed user-facing behavior.
- Update `site/` docs and sidebar navigation for new commands or workflows.
- Update architecture/blueprint docs when code changes invalidate older assumptions.
- Keep `.github/workflows/` aligned with the actual build and release process.
- Keep issue templates and bug-report flow current.

### Regenerate and verify the docs site

Use Node 24, matching the Docs Build CI job:

```bash
cd site
npm ci
npm run build
```

The build generates CLI pages from committed help snapshots, runs the docs
validator tests and content checks, builds the site, then creates `llms.txt`
exports. Edit `site/scripts/generate-cli-reference.mjs` for handwritten CLI
examples; never edit generated pages under `reference/cli/`.

The OpenAPI generator uses Cargo when available and otherwise retains
`site/public/openapi.json`. For prose-only work, that committed spec is enough.
When changing HTTP routes or transported protocol types, regenerate both clients
and run the web crate's contract tests:

```bash
site/scripts/dump-openapi-spec.sh
(cd apps/web && npm run gen:types)
scripts/cargo-test -p mxr-web --tests
```

The dump script runs the built exporter separately so queue status text never
enters the JSON. New schema types also change the separate
`openapi_spec_summary` test snapshot. Regenerate it with
`INSTA_UPDATE=always scripts/cargo-test -p mxr-web --lib openapi_spec_snapshot`,
review the expected schema-name additions, then rerun the tests without update
mode. Regenerating the public spec alone does not update that snapshot.

Check `info.version` against the workspace version in `Cargo.toml` even when
the routes have not changed. A successful Node-only build can retain an older
spec. Reference generation also preserves handwritten examples: run those
against an isolated profile, including their selection semantics. For example,
`from:alice@example.com` matches that full address; `from:alice` does not search
sender display names.

Add user guides to `site/astro.config.mjs` and check their rendered links and
anchors. `npm run validate` checks known content errors and schema invariants;
it is not a general broken-link checker.

Production `mxr.sh` runs as a Direct Upload Cloudflare Pages project (`mxr-mail`)
and does not auto-deploy on git push. After merging a docs change to `main`,
build `site/` locally and upload `site/dist` with Wrangler from inside `site/`
(running inside `site/` keeps Wrangler's temporary directory out of `$HOME/.wrangler`):

```bash
cd site
npm run build
npx wrangler pages deploy dist --project-name mxr-mail --branch main \
  --commit-hash "$(git rev-parse HEAD)" --commit-dirty=false
```

Cloudflare's `cf` CLI (v1.0.0-rc.5) does not support static directory uploads
for legacy Pages projects, so `wrangler pages deploy` handles the upload. After
deploying, verify the changed pages and any updated external links live on
`https://mxr.sh`. A docs-only deploy ships the site without a binary release.

## Architecture pointer

Start with [ARCHITECTURE.md](ARCHITECTURE.md), then use the blueprint and [implementation journey](docs/implementation-journey.md) for phased history and maintainer context.

## Good first issues

Look for the [`good first issue`](https://github.com/planetaryescape/mxr/labels/good%20first%20issue) label if you want a bounded starting point.

## Useful references

- [ARCHITECTURE.md](ARCHITECTURE.md)
- `docs/blueprint/`
- `docs/implementation-journey.md`
- `docs/blueprint/15-decision-log.md`
- `docs/blueprint/17-release-pipeline.md`
- `docs/blueprint/18-bug-reporting.md`
