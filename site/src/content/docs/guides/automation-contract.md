---
title: Automation contract
description: What's safe to script. Which commands return JSON, which support --dry-run, which accept piped IDs from stdin. The machine-readable surface, plainly stated.
---

If a script reads mxr output, pass `--format` explicitly. For example,
`mxr search` prints a table in a terminal and JSON in a pipe.

```bash
mxr search 'is:unread' --format json | jq -r '.results[].subject'
mxr replies --format ids
mxr saved --format ids run 'Owed replies'
```

The last example uses a saved search in the [demo](/getting-started/quick-start/).
For `saved`, `drafts`, `deliveries`, `replies` and `snippets`, put
`--format` before the subcommand.

## The four primitives

1. Use `--format` to choose the output. Check the command's supported formats before you pipe its output to another tool.
2. Use `--dry-run` to preview a change when the command supports it.
3. For a command that asks for confirmation, `--yes` skips the prompt. For an `--all` job, pass the [preview token](/guides/recipes/#act-on-every-match-of-a-search) to act on the exact selection you reviewed.
4. For mutations that read message IDs on stdin, pass one per line. `mxr search --format ids` prints message IDs. `mxr thread --format ids` prints thread IDs.

Most mail-facing commands also accept **`--account <selector>`**. Use it
to restrict a read, search, list, draft, delivery, invite, saved-search
run, or mutation to one enabled account. Selectors accept account key,
email address, account id, or an unambiguous display name.

When omitted, commands keep their normal behavior. Search, list, read,
and batch mutation surfaces operate across all enabled accounts by
default. Unknown or ambiguous selectors fail before mxr sends the daemon
request, and direct-ID commands validate that the selected account owns
the target before acting.

MCP profile gates apply to requests identified as MCP or agent IPC origins.
Ordinary CLI requests use CLI origin, including when a shell-capable agent
invokes `mxr`; the profile does not restrict that process's other shell
commands. See [For agents](/guides/for-agents/) for the client and OS boundary.

## Reads (commands that return data)

Check the [CLI reference](/reference/cli/) for the command syntax and [JSON output schemas](/reference/json-output/) for field names.

| Command | Returns | Pipeable formats |
|---|---|---|
| `mxr search` | envelopes (matching messages) | json, jsonl, csv, ids, table |
| `mxr count` | scalar count | json, jsonl, table/text |
| `mxr cat` | full message body | json, jsonl, csv, ids, table (use `--view` for body rendering) |
| `mxr thread` | thread and messages | json, jsonl, csv, ids, table |
| `mxr thread-preview` | up to 100 threads' subject, latest sender, date, snippet, counts, attachments (no bodies) | json, jsonl, csv, ids, table |
| `mxr headers` | RFC 822 headers | json, jsonl, csv, ids, table |
| `mxr labels` | labels with counts | json, jsonl, csv, ids, table |
| `mxr saved list` / `mxr saved run <name>` | saved searches / matches | json, jsonl, csv, ids, table |
| `mxr drafts list` | drafts | json, jsonl, csv, ids, table |
| `mxr replies list` | reply-later queue | json, jsonl, ids, table |
| `mxr snippets list` | snippets | json, jsonl, table |
| `mxr stale` | stale threads (`ids` prints thread IDs) | json, jsonl, csv, ids, table |
| `mxr storage` / `mxr response-time` / `mxr contacts` | analytics summaries | json, jsonl, csv, ids, table |
| `mxr subscriptions` / `mxr wrapped` | subscriptions or mail summary | json, jsonl, table |
| `mxr status` | daemon health | json, jsonl, table |
| `mxr serve status` / `mxr serve pair list` / `mxr serve devices` | local host pairing authority and registrations | plain text at a terminal, json otherwise, jsonl |
| `mxr connect --status` | selected target, connection test and pending deregistration | plain text at a terminal, json otherwise, jsonl |
| `mxr sync --status` | sync state per account | json, jsonl, table |
| `mxr events` / `mxr history` / `mxr logs` | event or log records | json, jsonl, table/text |
| `mxr notify` | unread summary | json, jsonl, text |
| `mxr accounts` | runtime account inventory | json, jsonl, csv, ids, table |
| `mxr config show` | resolved config | json, TOML with `--format table` |
| `mxr config get` | one config value | text |
| `mxr attachments list` | attachments for a message (`ids` prints attachment IDs) | json, jsonl, csv, ids, table |
| `mxr export` | thread export | markdown, json, mbox, llm |

Account-scoped reads:

```bash
mxr search "is:unread" --account work --format ids
mxr cat --search "from:alice@example.com" --account personal --first
mxr deliveries --account work --format json
```

## Creating drafts from an external program

`mxr compose` is the supported interface for a program that wants mxr to create
a draft — including HTML drafts with inline images. It reports structured output
under `--format json`/`jsonl`, so callers read a draft id rather than scraping
a human string:

```bash
mxr compose --account notto --to person@example.com \
  --subject "Product Digest" --html-file message.html \
  --inline notto-logo=logo.png --draft --format json
```

```json
{
  "action": "save_draft",
  "draft_id": "draft_abc123",
  "account_id": "acct_...",
  "subject": "Product Digest",
  "to": ["person@example.com"],
  "content_kind": "html",
  "inline_count": 1,
  "attachment_count": 0,
  "local_message_id": null
}
```

`--draft` cannot send: it conflicts with `--yes` in the parser. Sending stays a
separate reviewed `mxr send DRAFT_ID` call using the revision, exact
`expected_workspace` JSON and operation ID from its preview.

This CLI contract is the supported integration path for external tools such as
[`mxr-mailmerge`](/guides/mail-merge/). The daemon socket exists but is not a
public contract — prefer the CLI unless you have measured a reason not to.

## Mutations (destructive or stateful)

Core mail mutations accept either explicit message IDs as positional args, `--search QUERY` for batch ops, or piped IDs on stdin. Use the generated CLI reference for non-mail lifecycle commands.

| Command | Targets | `--dry-run` | `--search` | stdin IDs |
|---|---|---|---|---|
| `mxr archive` | message(s) | ✓ | ✓ | ✓ |
| `mxr read-archive` | message(s) | ✓ | ✓ | ✓ |
| `mxr trash` | message(s) | ✓ | ✓ | ✓ |
| `mxr spam` | message(s) | ✓ | ✓ | ✓ |
| `mxr star` / `mxr unstar` | message(s) | ✓ | ✓ | ✓ |
| `mxr read` / `mxr unread` | message(s) | ✓ | ✓ | ✓ |
| `mxr label NAME` / `mxr unlabel NAME` | message(s) | ✓ | ✓ | ✓ |
| `mxr move LABEL` | message(s) | ✓ | ✓ | ✓ |
| `mxr snooze` | message(s) | ✓ | ✓ | ✓ |
| `mxr unsnooze` | message(s) or `--all` | ✓ | — | ✓ |
| `mxr unsubscribe` | message(s) | ✓ | ✓ | ✓ |
| `mxr undo MUTATION_ID` | one mutation | ✓ | — | — |
| `mxr send DRAFT_ID` | a draft | ✓ (`--at` conflicts) | — | — |
| `mxr unsend DRAFT_ID` | a scheduled send | — | — | — |
| `mxr drafts delete DRAFT_ID` | one local draft (queues cleanup when provider-linked) | ✓ | — | — |
| `mxr drafts push DRAFT_ID` | one local draft + provider capability | ✓ | — | — |
| `mxr drafts retry DRAFT_ID` | one failed or pending local draft | — | — | — |
| `mxr drafts resolve DRAFT_ID` | one conflicted draft (`--keep-local` / `--keep-remote`, `--expected-revision`) | ✓ | — | — |
| `mxr rules dry-run` | a rule | n/a (always dry-run) | — | — |
| `mxr serve approve` / `mxr serve reject` / `mxr serve devices remove` | one waiting request / one device | yes; asks at a terminal, otherwise previews; commit with `--confirm` | — | — |
| `mxr connect HTTPS_ORIGIN` / `mxr connect --local` | this installation's saved connection | yes; asks at a terminal, otherwise previews; commit with `--confirm` | — | — |

`--search` acts on at most the newest 1,000 matches, found with a lexical
search whatever `search.default_mode` is, so a typo like `--search '*'` cannot
fan out across the whole mailbox. When more than 1,000 match, the dry run, the
confirmation prompt and (with `--yes`) stderr all say so before anything
changes, and JSON output gains `capped: true`
([schema](/reference/json-output/#searches-that-match-more-than-1000-messages)).
Narrow the query to reach the rest, or, for `archive`, `read-archive`, `label` and `unlabel`, pass `--all` (below). Explicit and piped IDs have no cap. `mxr unsubscribe <address>` says the same per address.

### Every match: `--all`

`archive`, `read-archive`, `label` and `unlabel` accept `--all` with `--search`
to act on every match instead of the newest 1,000. It conflicts with message
IDs and `--async`, and the daemon does the work: it resolves the search once,
counts it exactly, and runs it as one background job, so the command never
holds or sends a list of IDs.

An `--all` job cannot be undone. Run the first command, review the counts and sample, then replace `TOKEN` in the second command with the returned `preview_token`. Use it once within ten minutes. If it expires, preview again and review the new selection.

```bash
mxr archive --search 'from:noreply@example.com' --all --dry-run --format json
mxr archive --search 'from:noreply@example.com' --all --preview-token TOKEN --format json
```

The dry run reports `selected_messages`, `selected_threads`, the per-account
counts, a sample of the 20 newest messages, `capped: false` and a
`preview_token`. With that token, the job uses the original selection.
By itself, `--all --yes` makes a fresh selection and can include mail that
arrived since the dry run. The CLI waits for the job and shows progress on
stderr. To return as soon as the daemon accepts the job, add `--no-wait`
and follow it with `mxr jobs JOB_ID`.

`label --all` and `unlabel --all` accept only labels you created in each account they reach: a system label such as `INBOX`, `TRASH` or `SPAM` (which move, trash or spam mail at the provider), a provider folder, an IMAP flag or a name that matches no label is refused. The dry run pins each name to that label, so a rename afterwards does not change which label the job edits, and a label deleted before the job starts refuses the start ("preview again"). Trashing and spamming are not available for `--all` yet. The exit
status is non-zero when the job ends `failed`, whatever it had done by then.
An `--all` job cannot be undone: it keeps no undo, so the dry run is the check,
and `mxr undo JOB_ID` on one refuses and says so. A daemon restart ends a
running job as `failed` ("interrupted") with its persisted counts; running the
same search again finishes what is left. The shapes are in the
[JSON output reference](/reference/json-output/#acting-on-every-match-with-all).

To limit a job to one account, pass the same `--account` on both commands.
The account limits the search. Only the token pins the selection across calls.

## What's _not_ scriptable

- **`mxr` (no args)** — launches the TUI. There is no `--format json` for "the TUI."
- **`mxr daemon`** — is a long-running process; structured output is on `mxr status` / `mxr events` / `mxr logs`.
- **`mxr compose` / `mxr reply` / `mxr reply-all` / `mxr forward`** — open `$EDITOR` by default. For scripts, use `--body`, `--body-stdin`, `--yes`, and `--dry-run`, or use the [HTTP bridge's compose endpoints](/reference/bridge/).
- **`mxr setup`** — interactive first-run account setup. `mxr setup --demo` is legacy; use `mxr demo` for an isolated fake-provider profile.
- **`mxr accounts add`** — interactive _wizard_ by default, but goes non-interactive when you pass enough flags AND set `MXR_IMAP_PASSWORD` / `MXR_SMTP_PASSWORD` / `MXR_GMAIL_CLIENT_SECRET` env vars.

## Safe agent loop

For an ordinary archive, run `mxr archive --search "QUERY" --dry-run --format json`.
Keep `identity.operation_id`. After approval, run `mxr archive-operation OPERATION_ID --submit`.
To check the outcome, omit `--submit`. See [archive recovery](/guides/recipes/#recover-a-mailbox-archive-action).

1. Keep the requested account on each call. Check the active profile with `mxr demo status`.
2. Search once and save the message IDs. Preview the action on those IDs. For an entire search, use the token workflow above.
3. Show the selection and the effect. Check whether the action supports undo.
4. After approval, submit only the reviewed IDs or the one-use token. If you cannot recover the reviewed selection, preview again.
5. Check the result and retain the job or mutation ID. If the response is lost, check the recorded outcome before you retry.

For example, replace `ID1 ID2` with the two IDs you choose from the search.
Review the dry run before you run the last command.

```bash
mxr search 'from:noreply@example.com older_than:30d' --account work --format json
mxr read-archive --account work ID1 ID2 --dry-run
mxr read-archive --account work ID1 ID2 --yes
```

## Idempotency

- `read-archive` / `trash` / `spam` / `star` / `unstar` / `read` / `unread` / `label` / `unlabel` / `move` / `snooze` / `unsnooze` are **idempotent** — re-running with the same target IDs leaves state unchanged after the first call.
- For a mailbox Archive operation with a lost response, query its retained operation ID before acting again. State idempotence does not prove whether the provider received the earlier dispatch; see the [recovery recipe](/guides/recipes/#recover-a-mailbox-archive-action).
- A saved-draft send is bound to its reviewed revision, original `expected_workspace` JSON and operation ID. Keep that exact workspace JSON for `mxr send-outcome`, including after the draft has been removed; do not infer a new owner from the selected daemon. The daemon does not start another send for an existing operation. An `unknown` outcome may have been accepted, so query it and do not resend. A `not_accepted` outcome means that operation was not accepted; review again and use a fresh operation ID for a new attempt.
- `mxr unsubscribe` may hit a provider URL once; re-running on an already-unsubscribed message is harmless but emits no useful new state.
- `mxr undo MUTATION_ID` works within a 60-second window; after that it returns an error.
- An undoable mutation normally returns a `mutation_id`. If that field is absent **and** the result has `"undo_unavailable": true`, the mutation succeeded but its undo entry could not be recorded — it can't be reversed with `mxr undo`. A plain absent `mutation_id` (no `undo_unavailable`) just means nothing was changed that undo could reverse (a dry run, or every message skipped).
- Archive operation results always include `mutation_id`; run `mxr undo` only when that result also has `undo_available: true`.

For a saved draft, preview first and retain both the reviewed revision and the
operation ID. The send command prints the ID and an outcome-query command to
stderr before submission. Query that ID after a lost response rather than
rerunning a one-shot command. `compose`, `reply`, `reply-all`, and `forward`
with `--yes` create and send a new draft on each invocation, so rerunning one
can create a second message even though saved-draft operations are protected.
See [crash-safe drafts](/guides/crash-safe-drafts/) for the review and recovery
steps.

## Failures a script can branch on

A missing or incompatible daemon exits `3`, and an auth failure exits `4`; other errors exit `1`. With JSON output, those two also write one `{"error":{"kind":…}}` line to stderr, so stdout stays results-only. See [exit codes](/reference/cli/concepts/#exit-codes).

## See also

- [CLI reference](/reference/cli/) — every command, every flag, auto-generated
- [JSON output schemas](/reference/json-output/) — field names you can pipe into `jq`
- [Recipes](/guides/recipes/) — copy-pasteable pipelines using these primitives
- [For agents](/guides/for-agents/) — patterns and safe defaults when an LLM is driving
