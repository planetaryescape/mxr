# Contributing to mxr

Start with [Check a fresh clone](README.md#check-a-fresh-clone) for Git and
Node 24 checks. For Rust work, install stable Rust with rustfmt and Clippy,
cargo-deny and Python 3.11 or later. On Ubuntu, CI also installs
`libasound2-dev`, `libdbus-1-dev` and `pkg-config`.
[Cargo configuration](.cargo/config.toml)
sets `SQLX_OFFLINE=true` by default so builds use the checked-in query metadata.

Read [how mxr handles mail](ARCHITECTURE.md) before adding a crate, provider
or IPC request. Run `scripts/check_architecture_boundaries.sh --layers` to see
where your crate fits. Keep rules deterministic, prefer plain text for reading
and respect `$EDITOR` for terminal composition.

### Run the two-file Linux CLI locally

Cargo builds only the selected executable for `cargo run`. To try the Linux
package layout, build both executables together and run the CLI directly.

```sh
cargo build --locked -p mxr --bins --features split-runtime
target-cli/debug/mxr --version
```

Keep `mxr-runtime` beside `mxr`. For the default single executable, use
`cargo run --locked -p mxr -- --version`.

## Required checks

Run checks for the surface you changed. For Rust changes, update the floating
stable toolchain, inspect the affected packages, and run the scoped gate:

```bash
rustup update stable
scripts/pre-pr-rust-gate --list
scripts/pre-pr-rust-gate
scripts/cargo-test -p mxr --test integration cli_help::
cargo build -p mxr
```

The example tests CLI help. For other changes, run
`scripts/cargo-test -p <changed-crate> --tests` for each affected package.
Do not export `CARGO_TARGET_DIR` for local builds. sccache puts every `CARGO_*`
variable in its key, so a folder name that differs in each checkout stops it
from sharing third-party crates. Pass `--config build.target-dir=<folder>`.
The gate checks formatting, Clippy for touched crates, architecture boundaries
and dependency policy. CI runs the workspace checks, tests, SQLx offline check,
Rustdoc and builds when the changed paths require them. Use `--full` only to
reproduce a CI failure that cannot be narrowed to one crate.

When you edit `.github/workflows/`, run the workflow contract tests before pushing:

```bash
bash scripts/ci_workflow_test.sh
bash scripts/retry_unassigned_jobs_test.sh
bash scripts/release_workflow_test.sh
```

`scripts/release_workflow_test.sh` also runs `scripts/blood_todos_build_test.sh`, which checks that `clients/blood-todos/build.sh --no-web` skips the wasm32 bundle and that `.github/workflows/blood-todos-dmg.yml` passes that flag.

`.cargo/config.toml` sets `target-dir = "target-cli"`, so every root-workspace
cache step uses `./.github/actions/rust-cache`. It points at `target-cli` (set
`workspaces` for a folder inside it), saves only on `main`, and leaves mxr's
own version out of the key, so a release keeps the caches. Jobs that compile
the same dependencies share one cache with `shared-key`. `release.yml` and `desktop-signed.yml` must not use `Swatinem/rust-cache` or
`cache: npm` (both run on new tags and on the self-hosted Mac runner where
`~/.npm` is already warm on disk), and `Test (fast / no semantic)` reuses
`target-cli/debug/mxr` from `cargo nextest` instead of running `cargo build`.

When adding an MCP tool, register its authority in
`core/assistant/src/gate.rs` and its step wording in
`core/daemon/src/assistant/titles.rs`. Run
`scripts/cargo-test -p mxr --lib assistant::` as well as the MCP crate tests;
the host checks that every exposed tool has both entries.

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

### Check web changes and test quality

For test-quality and web-facing changes, run:

```bash
npm --prefix clients/web ci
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

The same CI job runs `node scripts/check-rust-module-paths.mjs` (and its test `scripts/check-rust-module-paths.test.mjs`) to reject `#[path]` overrides in Rust code. Web lint runs `clients/web/scripts/check-e2e-journeys.mjs` so Playwright specs stay registered in `clients/web/e2e/journeys.json`. OpenAPI CI runs `node --test scripts/openapi-freshness.test.mjs` to verify that `.github/workflows/openapi-conformance.yml` watches every direct workspace schema dependency from Cargo metadata.

## Verify the user workflow

With the fake daemon running, use the same shell and binary as the TUI setup.
Check the account and search results before trying the workflow you changed.

```bash
"$target_dir/debug/mxr" status
"$target_dir/debug/mxr" search "label:inbox"
"$target_dir/debug/mxr" doctor --check
```

Preview batch and destructive actions. Commit only the selection you inspected.
If you need a clean mailbox, stop the fake daemon and repeat the setup with a
new temporary profile.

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

Use a separate shell without the fake daemon environment. Changing the demo
message count resets the demo mailbox.

```bash
mxr demo --no-tui
mxr classify eval --set quick
mxr classify eval --set full
mxr classify eval --set full --format json    # every mismatch
mxr demo stop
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
`Row::from_asks` in `core/daemon/src/handler/classify_eval_asks.rs` builds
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

The asks facet uses a separate `asks-r2c-18` policy in the
assessment table. Its records include sent mail; home assessments remain
inbound-only under `r3-1`. Inspect the stored facet and pending message IDs
in `mxr modes why MESSAGE_ID --format json`. Todos, Your turn, Waiting on and relationship commitments read the stored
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
`core/provider-fake/src/fixtures/scenarios/held_out.rs`. If held-out accuracy
falls behind the overall figure, the change taught a judge the generator's
wording, not the mail. Do not read `held_out.rs` while you change a judge, and
do not tune against it.

### Change what sorts mail into Messages, Notices and Newsletters

The `mail-judge` crate weighs named signs and wording. A
script fits the weights to invented emails, so do not edit `weights.rs` or
`words.bin` by hand. [Its training guide](https://github.com/planetaryescape/mail-judge/blob/main/training/README.md) has the
steps: change a sign or a phrase, cross-validate, write the weights, run the
tests. The test
`mail_by_an_author_the_fit_never_saw_is_sorted_above_the_floors` grades the
result on emails that the fit never sees.

### Where the labels live

They are in `core/provider-fake/src/fixtures/scenarios/`:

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

The full evaluation generates 50,000 messages as of noon UTC on 14 December
2026. Keep that date fixed. Changing it changes the days and months in the
email text, which can change the classifier's answers.

The test uses `#[ignore]` so the workspace jobs skip it. CI runs "Classifier
Eval (full set)" on manual runs and when a pull request or a push to `main`
changes the generator, detectors, post-sync classification, evaluation or
the locked version of `mail-judge`, `mail-signs`, `mail-codes` or `mail-parcels`.
See `scripts/ci_change_scope.sh` for the exact list. Run it locally after
changes to the store, sync or other dependencies that can affect the answers.
The snapshot records accuracy by question, held-out accuracy, counts and
groups of mismatches. The full run takes several minutes.

```bash
scripts/cargo-test -p mxr --lib -- --ignored \
  handler::tests::classify_eval_full::the_full_set_is_graded_on_the_whole_demo --nocapture
```

Accept a changed snapshot with `INSTA_UPDATE=always` on that run, and read the
diff first: it is the list of answers your change moved.

### The per-kind floor

`core/daemon/src/handler/tests/classify_eval_floor.json` holds the precision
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
MXR_RAISE_CLASSIFY_FLOOR=1 scripts/cargo-test -p mxr --lib -- --ignored \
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

## Open a pull request

The repository requires no Git hook setup. CI runs the checks above.
Branch from a freshly fetched `origin/main`. Keep the change focused and add
a regression test for the behaviour you changed. Prefer an integration test
when a workflow crosses clients or providers. Use `type: description` for the
commit subject. Track follow-up issues in [docs/issues](docs/issues/).

Describe what users saw before and after, the checks you ran and how to
reproduce the result on an isolated profile. Wait for required CI checks
before merging. When changing a shared workflow, check each affected client.

## Adapter work

Adapter crates are replaceable by design.

When adding or changing an adapter:

1. Keep provider-specific code inside the adapter crate.
2. Map into the mxr internal model, not the other way around.
3. Validate against fake/conformance coverage.
4. Document any provider semantic mismatch honestly.

## Update the docs with the code

Keep the README focused on getting started. Update the affected site guides,
sidebar links and [architecture notes](ARCHITECTURE.md) when behaviour changes.
Run `node scripts/check-readmes.mjs` from the repository root.

### Regenerate brand icons and social images

All platform icons share one Terminal Mail Primitive geometry in
[scripts/generate-brand-icons.mjs](scripts/generate-brand-icons.mjs). Install
`rsvg-convert`, edit that generator instead of individual PNGs, and regenerate
every target together:

```bash
node scripts/generate-brand-icons.mjs
npm --prefix site run generate:social
```

`generate-brand-icons.mjs` writes the iOS asset catalogs (`AppIcon-Any.png`,
`AppIcon-Dark.png`, `AppIcon-Tinted.png`, `AppIconEclipse.png`, and
`AppIconPaper.png`), the macOS desktop PNGs and `icon.icns`, the Raycast
`extension-icon.png`, the web `favicon.svg` and PWA icons, and the site
`favicon.svg` and `apple-touch-icon.png`. `npm --prefix site run generate:social`
rebuilds `site/public/og.png` and `site/public/apple-touch-icon.png`. When
`og.png` changes, bump the `?v=` query parameter in `site/astro.config.mjs`.

Keep the inline vector geometry aligned in
`clients/ios/Sources/MXDesign/MXMailMark.swift`,
`site/src/components/Header.astro`, and `site/src/layouts/legal.astro`.
Verify the regenerated `.icns` on macOS with `iconutil -c iconset`, then run
`npm --prefix site run validate` and `npm --prefix site run build`.

### Regenerate and verify the docs site

Use Node 24 from the repository root. If you changed command help, review
the snapshots under `core/daemon/tests/integration/snapshots/` first.

```bash
npm --prefix site ci
npm --prefix site run validate
npm --prefix site run build
```

The build regenerates CLI pages from committed help snapshots, runs tests
and validation, builds the site and exports text for tools. Edit
[CLI examples](site/scripts/cli-reference-examples.json) or the
[generator](site/scripts/generate-cli-reference.mjs). The build overwrites
generated pages under `reference/cli/`.

The OpenAPI generator uses Cargo when available and otherwise retains
`site/public/openapi.json`. For prose-only work, that committed spec is enough.
When changing HTTP routes or transported protocol types, regenerate the OpenAPI
spec and `sdks/typescript/src/generated.ts`, then run the SDK and web
crate contract tests:

```bash
site/scripts/dump-openapi-spec.sh
npm --prefix clients/web ci
npm --prefix clients/web run gen:types
bash scripts/check-mxr-sdk.sh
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

Add user guides to `site/astro.config.mjs`.
`npm --prefix site run validate` checks known content errors and schema
invariants. Check rendered links and anchors separately.

### Deploy the site

[mxr.sh](https://mxr.sh) uses Cloudflare Pages Direct Upload. A push to
`main` does not publish the site. Build from the merged commit and upload
the assets from `site/dist` to the `mxr-mail` project.

`cf` creates the deployment but cannot upload the files, so Wrangler uploads
them first as a preview. The preview has its own public address and does not
change the live site. `cf` then needs a
[manifest of uploaded files](https://developers.cloudflare.com/api/resources/pages/subresources/projects/subresources/deployments/methods/create/),
which the [manifest helper](site/scripts/pages-assets.py) makes from the build.

Use Node 24, `cf`, `wrangler` and `uv`. Sign in to `cf` and `wrangler` with an
account that can edit Pages, and set `CLOUDFLARE_ACCOUNT_ID`.

```sh
set -e
COMMIT="$(git rev-parse HEAD)"
MANIFEST="$(mktemp)"
wrangler pages deploy site/dist --project-name mxr-mail \
  --branch "preview-$(git rev-parse --short HEAD)" --commit-hash "$COMMIT"
uv run --with blake3 site/scripts/pages-assets.py > "$MANIFEST"
cf pages deployments create mxr-mail --branch main \
  --commit-hash "$COMMIT" --file site/dist/_headers \
  --manifest "$(cat "${MANIFEST:?set MANIFEST to the uploaded asset map}")" --dry-run
```

Check the preview at the address that Wrangler prints. To go back to an older
version, you need its deployment ID. Get the current one before you publish:

```sh
cf pages deployments list --project-name mxr-mail
```

With an API token that has Pages edit access, the helper can upload the files
itself. Set `CLOUDFLARE_API_TOKEN` and add `--upload`. You then do not need the
Wrangler step.

The manifest excludes `_headers`. The `--file` flag passes it as a separate part of the upload.
Check the project, commit and manifest before removing `--dry-run`. Verify
the changed pages, links and response headers on [mxr.sh](https://mxr.sh).

Each deployment replaces the whole site. A page that is live but missing from
your build disappears. Before you remove `--dry-run`, list those pages:

```sh
comm -23 \
  <(curl -fsS https://mxr-mail.pages.dev/sitemap-0.xml | grep -o '<loc>[^<]*' | sort) \
  <(grep -o '<loc>[^<]*' site/dist/sitemap-0.xml | sort)
```

The command prints nothing when your build has every live page. If it prints a
page, find the branch that holds it and merge that branch first. Deploy only a
clean checkout of a commit on `main`: the recorded commit hash is the value you
pass, so Pages accepts a build that does not match it.

Check for missing pages on `https://mxr-mail.pages.dev`, which serves the current
deployment. [mxr.sh](https://mxr.sh) can return a cached copy of a removed page,
with status 200 and an `age` header, for up to seven days.

If a page describes an option that is not in a release yet, publish the release
before you deploy the page.

Files under `/videos/` are cached for seven days
([`_headers`](site/public/_headers)). To replace a video, add it under a new
filename, update the source and the fallback link in the
[homepage](site/src/content/docs/index.mdx), then remove the old file. Pages
rejects a file larger than 25 MiB.

### Release the binary

A site update can ship independently. For a binary release, review and merge
the release-please PR. Let release-please manage versions, changelogs and
tags. A release-please PR changes only versions and changelogs, so
[the change filter](scripts/ci_change_scope.sh) can skip its Rust checks. A skipped
check counts as passed. Before you merge it, confirm that the full checks passed on
the commits it releases. Check the
[release workflow](.github/workflows/release.yml) for the
new tag, then verify the published binaries and Homebrew update.

A change that touches only `clients/ios/`, `site/` or `docs/` opens no
release-please PR ([release scope](scripts/release_change_scope.sh)).

### Ship the iPhone app

The iPhone app ships to TestFlight separately. Merge to `main`, then run
[the release script](clients/ios/scripts/release.mjs) from a clean checkout of
that commit. The [iOS README](clients/ios/README.md#ship-to-testflight) lists the
credentials and options.

```bash
node clients/ios/scripts/release.mjs "Specific notes for testers."
```
