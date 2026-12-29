---
title: Pre-send safety
description: Catch wrong recipients, missing attachments, leaked secrets, and unaddressed asks before the send button does. Runs on every send; gated, never silent.
---

mxr runs a deterministic safety pipeline against every draft before it
hits the provider. Seven checks total — six run with zero LLM calls; one
(answer-coverage) uses your configured LLM. Each check produces an
issue with a severity:

- **Info** — the check ran but found nothing surprising (e.g. LLM
  disabled).
- **Warning** — worth a look; press send anyway if you mean it.
- **Blocker** — refuses to send until you fix it or supply a one-shot
  override token.

The pipeline runs on `mxr send`, `mxr compose --yes`, the TUI confirm
modal, and the scheduled-send flusher. The same `mxr send --check`
command runs it WITHOUT sending so you can dry-run any draft (or wire
it into a CI step / pre-commit hook).

:::tip[The one-line mental model]
Safety is a **gate**, not a rewriter. mxr will refuse to send a Blocker,
but it never edits your recipients or your body. You either fix the
draft, supply an override token, or kill the draft.
:::

## The seven checks

| Code | Severity | Reads | LLM? |
|---|---|---|---|
| `WrongRecipient` | Warning or Blocker | `contacts`, `account_addresses`, your `internal_domains`/`sensitive_domains` config | No |
| `MissingAttachment` | Warning | subject + body regex | No |
| `ReplyAll` | Warning (never blocks) | thread participants, draft body | No |
| `PiiSecret` | Warning (cards/SSNs) or Blocker (private keys, common API tokens) | draft body | No |
| `ToneMismatch` | Warning | `contact_style` baseline (>= 3 prior messages) | No |
| `AnswerCoverage` | Warning (or `Info` if LLM disabled) | parent thread | Yes |
| `UnfilledGap` | Blocker, no override | subject + body, quoted text and signature included | No |

## Quick start

```bash
# Check a stored draft without sending. Exit 0 = ok / warnings only,
# Exit 2 = at least one Blocker.
mxr send DRAFT_ID --check --format json

# Check a draft built from CLI args (no daemon-side row created).
# Useful in scripts and CI: pipe a body in and assert the JSON.
mxr compose --to alice@example.com --body "see attached" --check

# Preview a saved draft and retain the revision and operation ID it shows.
mxr send DRAFT_ID --dry-run --format json

# Send a draft that hit a Blocker with the token printed by --check.
mxr send DRAFT_ID --expected-revision REVISION_FROM_PREVIEW \
  --expected-workspace '<OWNER_JSON_FROM_PREVIEW>' \
  --operation-id OPERATION_ID_FROM_PREVIEW --override-safety TOKEN_FROM_CHECK

# Skip the LLM-backed answer-coverage check (e.g. rate-limited model).
mxr send DRAFT_ID --check --no-llm
```

## Wrong recipient

Two failure modes:

1. **Typo distance** — you typed `alcie@example.com` but you have a
   strong history with `alice@example.com`. mxr warns and names the
   suggested address. Triggered only when the typed recipient has zero
   or weak prior history (`total_inbound + total_outbound < 3`).
2. **Sensitive / internal-leak domains** — recipients on a configured
   `sensitive_domains` list trigger a **Blocker**. So does an internal
   marker in the body (e.g. `INTERNAL`, `CONFIDENTIAL`) paired with an
   external recipient domain.

Configure in `config.toml`:

```toml
[safety.recipients]
internal_domains = ["company.com"]
sensitive_domains = ["competitor.com"]
warn_on_first_time_external = true   # warn on never-seen-before domains
```

The daemon reads `[safety]` when it starts, so run `mxr restart` after editing it.

**Use it like this:**

```bash
# Catch typos in a single ad-hoc send before it goes out.
mxr compose \
  --to alcie@example.com \
  --subject "Friday plan" \
  --body "$(cat plan.md)" \
  --check --format json | jq '.issues[] | select(.code == "wrong_recipient")'
```

```bash
# Block every send to competitor.com unless explicitly approved.
mxr send DRAFT_ID --check
# Reports:  [BLOCK] WrongRecipient: recipient ceo@competitor.com is on the
#                  configured sensitive-domain list
#           Override token: 01HXYZ-...

mxr send DRAFT_ID --dry-run --format json
mxr send DRAFT_ID --expected-revision REVISION_FROM_PREVIEW \
  --expected-workspace '<OWNER_JSON_FROM_PREVIEW>' \
  --operation-id OPERATION_ID_FROM_PREVIEW --override-safety TOKEN_FROM_CHECK
```

## Missing attachment

Pure regex over subject + body. Matches `attached`, `see attached`,
`attachment`, `enclosed`, `I've attached`, `attaching`. Won't fire on
negations (`not attached`, `without attachment`) or quoted reply
context.

```bash
# Send only when the draft has actual files attached.
mxr compose --to alice@example.com --body "see attached for Q1" --check
# [warn] MissingAttachment: body mentions an attachment but the draft has none
```

**Use it like this:**

```bash
# CI / pre-commit hook: refuse to commit a draft that says "attached"
# without an actual file. Combine with --format json + jq -e.
mxr send DRAFT_ID --check --format json | jq -e '
  [.issues[].code] | contains(["missing_attachment"]) | not
'
```

## Reply-all sanity

Only fires when the intent is reply-all AND the visible recipient list
has more than two people. Reads the first paragraph of the draft body
and checks for:

- A single-person vocative greeting (`Hi Alice,`, `Hey Alice -`).
- The absence of group language (`Hi team`, `Hi everyone`, `Hi all`).

If exactly one person is named and they are not on the parent thread's
participant list (so it's not just quoted context), mxr warns. This
check is always a Warning, never a Blocker — the cost of a false
positive on a real group reply is too high.

**Use it like this:**

```bash
mxr send DRAFT_ID --check
# [warn] ReplyAll: draft body addresses only Alice, but reply-all sends
#        to 6 recipients
```

## PII and secrets

Local-only detectors. Nothing leaves the machine; raw secret material
is never written to logs, JSON output, or the audit table.

| Pattern | Severity |
|---|---|
| PEM private key header (`-----BEGIN ... PRIVATE KEY-----`) | Blocker |
| OpenAI-style key (`sk-...`) | Blocker |
| GitHub personal token (`ghp_...`) | Blocker |
| Slack bot token (`xoxb-...`) | Blocker |
| `AWS_ACCESS_KEY_ID=` / `AWS_SECRET_ACCESS_KEY=` | Blocker |
| `api_key=` / `client_secret=` | Blocker |
| Luhn-valid credit card number | Warning |
| SSN-shaped value (`###-##-####`) | Warning |

JSON output is always **redacted** — only a preview like `sk-...abcd`
or `**** **** **** 4242` ever appears.

**Use it like this:**

```bash
# Pre-commit hook: refuse to send any draft containing a private key.
mxr send "$DRAFT_ID" --check --format json | jq -e '
  [.issues[] | select(.severity == "blocker") | .code]
  | contains(["pii_secret"]) | not
'
```

```bash
# One-shot: check a tooling email you're about to send.
printf '%s\n' \
  "Here is the key to deploy:" \
  "<example PEM private key marker>" \
  "<redacted key bytes>" | \
  mxr compose --to deploys@example.com --body-stdin --check
# Exit 2.
# [BLOCK] PiiSecret: PEM private key detected in draft
#         redacted: -----BEGIN ... PRIVATE KEY-----
```

## Tone mismatch

Reads `mxr_relationship::contact_style` — the recipient's writing
baseline that the relationship engine maintains from prior outbound
mail. Triggers a Warning only when:

- The recipient has **>= 3 prior messages** to baseline against.
- The voice-match confidence is medium or high.
- The formality delta between draft and baseline exceeds the
  configured threshold.

```toml
[safety.tone]
formality_delta_threshold = 0.4    # default; 0.0 = always warn, 1.0 = never
```

The warning names the direction: "Tone is more formal than usual with
alice@example.com" or "more casual than usual". Useful when you'd
normally write breezily but the draft slipped into corporate-speak (or
vice versa).

This check **never calls the LLM**. The metrics are pure stylometry
(sentence length, contractions, opener tokens, formality score) and
live in the local `contact_style` table.

## Answer coverage

This is the only LLM-backed check. Runs against the parent thread when
the draft is a reply:

1. Loads inbound messages from the thread (reader-cleaned).
2. Asks the LLM to extract explicit asks and judge whether the draft
   addresses each one.
3. Requires the LLM to cite an `evidence_msg_id` from the loaded set —
   any ask citing an unknown message id is rejected (no hallucinated
   citations).
4. Warns on unaddressed asks, naming the first missing one.

If the LLM is disabled or unreachable, the check degrades to an `Info`
issue with the reason — never silently absent.

**Use it like this:**

```bash
# Compose a reply, then verify you didn't drop a question.
mxr reply MSG_ID --body "Yes — Q3, and we'll loop in legal."
mxr drafts --format json | jq -r '.[-1].id' | xargs -I{} \
  mxr send {} --check --format json | \
  jq '.issues[] | select(.code == "answer_coverage")'
# [warn] AnswerCoverage: draft does not address: ownership of rollout
```

```bash
# Skip the LLM (e.g. cloud rate limits, deterministic CI runs).
mxr send DRAFT_ID --check --no-llm
```

Configure the LLM in `[llm]`. Per-feature overrides:

```toml
[llm.overrides.answer_coverage]
model = "gpt-5-mini"
```

## Unfilled gap

[Writing help](/guides/llm-features/#draft-for-me-builds-on-what-you-typed) marks
what only you can decide as `[[?: the date]]`. A draft that still has one
cannot be sent: the check finds `[[?:` anywhere in the subject or body and
names each gap.

```bash
mxr send DRAFT_ID --check
# [BLOCK] UnfilledGap: 2 gaps left: the date, the price
```

Fill them in and send again. This blocker mints no override token and no
token covers it, because nobody means to send `[[?: the date]]`. Someone who
writes `[[?:` on purpose can't send it either. A scheduled send with a gap
is handled like any other blocker (see below): the draft stays, the
schedule is cleared.

## The override flow

When a check fires a Blocker, mxr mints a single-use override token. You
do **not** need a separate `--check` run to get one: a saved-draft send
with its required reviewed identity can be refused with the token and
the preview-bound arguments needed for a reviewed send, e.g.

```text
draft safety blocked send: PEM private key detected in draft — to send anyway after review, use the preview's --expected-revision and --operation-id, then --override-safety {token}
```

Replace `{token}` with the token printed by the refusal. Use the revision
and operation ID from the saved-draft preview; do not reuse a token after
editing the draft or retry an operation whose outcome is unknown.

`--check` still mints and stamps the token onto each blocker issue when
you want to inspect the report first (or in the TUI/web pre-send modal).
The token has these properties:

- **Single use.** Consumed on first send attempt; subsequent attempts
  with the same token are rejected.
- **Scoped.** Only valid for the draft it was minted against, and only
  bypasses the exact blocker kinds it was issued for. Editing the
  draft and adding a NEW blocker kind invalidates the token.
- **Auditable.** Every check run AND every override consumption is
  recorded in `draft_safety_runs` / `draft_safety_overrides`.

```bash
# Step 1: preview the saved draft and retain its revision and operation ID.
mxr send DRAFT_ID --dry-run --format json
# Step 2: inspect the blocker and copy its token.
mxr send DRAFT_ID --check
# [BLOCK] PiiSecret: PEM private key detected in draft
#         Override token: OVERRIDE_TOKEN_FROM_CHECK

# Step 3: send with the preview identity and token. mxr verifies it covers every active
# blocker before any provider call.
mxr send DRAFT_ID --expected-revision REVISION_FROM_PREVIEW \
  --expected-workspace '<OWNER_JSON_FROM_PREVIEW>' \
  --operation-id OPERATION_ID_FROM_PREVIEW \
  --override-safety OVERRIDE_TOKEN_FROM_CHECK
```

```bash
# JSON workflow: preview first; retain its revision, operation ID and owner JSON.
mxr send "$DRAFT_ID" --dry-run --format json
# Set these values from the preview output before running the send below.
read -r REVIEWED_REVISION OPERATION_ID
# Copy expected_workspace from that preview without changing it.
REVIEWED_WORKSPACE='<OWNER_JSON_FROM_PREVIEW>'
TOKEN=$(mxr send "$DRAFT_ID" --check --format json | \
  jq -r '.issues[] | select(.severity == "blocker") | .override_token | select(. != null)' | head -1)
[ -z "$TOKEN" ] && exit 0  # nothing to override; safe to send
mxr send "$DRAFT_ID" --expected-revision "$REVIEWED_REVISION" \
  --expected-workspace "$REVIEWED_WORKSPACE" \
  --operation-id "$OPERATION_ID" --override-safety "$TOKEN"
```

## Scheduled sends

When the scheduler fires a draft and the safety pipeline produces a
Blocker, mxr:

1. **Refuses the send.** No provider call is made.
2. **Clears the schedule.** Without this the scheduler would retry
   indefinitely on every tick.
3. **Logs an event.** Visible in `mxr events --type send --format jsonl`
   and the daemon log.
4. **Keeps the draft.** It stays in your drafts list for you to inspect.

Recover with:

```bash
mxr drafts --format json | jq -r '.[] | select(.status == "draft") | .id'
mxr send DRAFT_ID --dry-run --format json
mxr send DRAFT_ID --check       # see the blocker
mxr send DRAFT_ID --expected-revision REVISION_FROM_PREVIEW \
  --expected-workspace '<OWNER_JSON_FROM_PREVIEW>' \
  --operation-id OPERATION_ID_FROM_PREVIEW \
  --override-safety TOKEN_FROM_CHECK
```

## TUI flow

The send-confirmation modal shows the verdict header (`Safety: SAFE` /
`WARN` / `BLOCKED`), each issue with its severity, and the override
token when present. Press `e` to edit the draft (which re-runs the
pipeline on save), or `s` to send. The `s` key is greyed out when the
verdict is BLOCKED and no override is in scope.

## Web and desktop send protection

In the web and desktop apps, the browser warns before closing or reloading
(`beforeunload`) while the pre-send safety check runs or a send is locked.
After confirmation, the daemon holds the message during the undo countdown.
Selecting **Undo** stores the cancellation request in the browser and keeps
asking the daemon until it confirms **Send cancelled** or reports **Too late to
stop it**, warning before page unload while unconfirmed and retrying on reload
or reopen if needed.

In the daemon, the scheduled-sends loop monitors a 2-second heartbeat. If the
daemon pauses or the machine sleeps for 5 seconds or more, the loop resets its
wait to the 45-second startup grace period before sending due drafts, giving
pending Undo retries time to reach the daemon first.

## In real life

- **Slack-paste audit.** You copied an env file into a thread by
  mistake. The PEM-key blocker and `sk-...` blocker stop the send
  before you can hit `Cmd-Enter`.
- **First-time-external check.** You're inside a regulated org with
  `internal_domains = ["company.com"]`. mxr warns when a recipient is
  not on company.com OR a known external counterparty you have a
  history with.
- **Reply-all on a 40-person list.** You started with "Hi Alice," and
  forgot to switch to reply. mxr warns, you switch to `mxr reply
  MSG_ID`, you're done.
- **Pre-commit hook for an autoresponder.** Your nightly job composes
  a digest and sends it; gate the send on `mxr send --check --format
  json` so a Luhn-valid card number in a digest never escapes.

## Agent prompts that work

```text
"Before sending DRAFT_ID, preview it with `mxr send DRAFT_ID --dry-run
--format json` and retain the revision, operation ID and exact
`expected_workspace` JSON. Run
`mxr send DRAFT_ID --check --format json` and show me any Blocker issues.
If there are none, send with the retained `--expected-revision`,
`--expected-workspace` and `--operation-id`. If there is a Blocker for missing
attachment, stop and ask me what file to attach. For other Blockers, show me
the token and ask whether I want to use it with that same reviewed identity."
```

```text
"For every draft in `mxr drafts --format json`, run --check and report
a one-line summary: ID, verdict, top issue. Skip Info-only entries."
```

## See also

- [Compose](/guides/compose/) — the draft lifecycle the pipeline runs
  against
- [Crash-safe drafts](/guides/crash-safe-drafts/) — what happens to a
  draft when the daemon dies mid-send
- [LLM features](/guides/llm-features/) — configure the LLM that
  answer-coverage uses
- [Config](/reference/config/) — `[safety.recipients]`, `[safety.tone]`,
  `[llm.overrides.answer_coverage]`
- [CLI — `mxr send`](/reference/cli/send/) and [`mxr compose`](/reference/cli/compose/)
