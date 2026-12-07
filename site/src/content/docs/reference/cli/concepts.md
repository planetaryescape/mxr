---
title: CLI concepts
description: Query operators, search modes, JSON output, IPC buckets. The parts that are shared across commands.
---

The CLI is one client for mxr's daemon-backed mailbox; the web app, TUI
and authorized agent surfaces use the same runtime with client-specific
authority. Start from [Now and the five modes](/guides/your-day/) for the
human workflow, or see [how an existing agent connects](/getting-started/agent-quick-start/).

The per-command pages are auto-generated. The shared parts live here: query syntax, search modes, output formats, the IPC contract.

## The one line that does most of it

```bash
mxr search '<query>' --format ids | xargs -I{} <command> {}
```

That is the common composition pattern. `mxr search --format ids`
writes one ID per line. Commands that support `--format ids` use the
same shape. The core mail mutations accept those IDs as positional
arguments or from stdin. Anything can sit where `<command>` is: your
own script, fzf, jq, or GNU parallel. The
[automation contract](/guides/automation-contract/) lists which
commands accept piped IDs.

Two equivalent forms exist for read commands that take an ID:

```bash
# Option A: shell pipeline (works with any partner tool)
mxr search 'from:alice@example.com newer_than:7d' --format ids \
  | xargs -I{} mxr cat {} --view reader

# Option B: --search flag (daemon-native, snapshot-consistent,
# no client-side fanout, plus --first / --limit modifiers)
mxr cat --search 'from:alice@example.com newer_than:7d'
mxr cat --search 'from:alice@example.com' --first         # latest match only
mxr cat --search 'from:alice@example.com' --limit 10      # top 10 by date desc
```

`--search` lives on the read commands that resolve a target by ID
(`cat`, `thread`, `headers`, `summarize`, `draft-assist`, `open`,
`attachments list`) and on the core mail mutations
(`archive`, `trash`, `label`, `snooze`, and the rest of the mutation
table in the [automation contract](/guides/automation-contract/)).
`unsnooze`, `undo`, `send`, and `remind` have no `--search`; their
generated reference pages list the selectors they accept. When you're
chaining mxr-on-mxr, prefer
`--search`: it resolves once inside the daemon, with the same view
the daemon mutators see. When you're piping into a non-mxr tool, use
the `--format ids | xargs` form.

For real recipes (`fzf` interactive pickers, `jq` digests, parallel
`xargs`, cron / systemd, `watch` dashboards, agent prompts), see the
[Recipes guide](/guides/recipes/).

## Account selection

```bash
mxr accounts --format table
mxr search "is:unread" --account work --format ids
mxr archive --search "from:noreply@example.com older_than:30d" --account work --dry-run
```

What you get: the available account selectors, IDs from one account, and
a dry-run mutation preview for that same account.

Mail-facing commands that can operate on stored mail accept
`--account <selector>`.

Selectors can be:

- account key
- email address
- account id
- display name, when it is unambiguous

Examples:

```bash
mxr search "is:unread" --account work --format ids
mxr cat --search "from:alice@example.com" --account personal --first
mxr archive --search "from:noreply@example.com older_than:30d" --account work --dry-run
mxr reply MESSAGE_ID --account work --body "Thanks." --dry-run
```

When omitted, the command keeps its normal multi-account behavior.
Search, counts, lists, reads, saved-search runs, exports, and batch
mutations default to all enabled accounts. Commands that are inherently
single-account, such as `mxr sync --account`, `mxr accounts show`, or
compose sender selection, keep their own selection rules.

Unknown or ambiguous selectors fail before mxr sends the daemon request.
For direct IDs, mxr also checks that the selected account owns the target
message, draft, delivery, or invite before reading or mutating it.

```bash
mxr accounts --format json
```

## Query operators

The query parser accepts Gmail-style operators. The same grammar drives `mxr search`, `mxr count`, `mxr saved add`, the TUI `/`, and the `--search` flag on core batch mutations.

As in Gmail, a query leaves out Trash and Spam unless it asks for them with `in:trash`, `in:spam`, `in:anywhere` or `label:TRASH`/`label:SPAM`. Each is let in on its own and only for the part of the query that asks: `in:trash OR from:alice@example.com` finds everything in Trash and Alice's mail outside Trash and Spam. A query with more than 32 OR-alternatives keeps Trash and Spam out unless every alternative asks for them; wrap it as `in:anywhere (...)` to search them. A batch mutation's `--search` follows the same rule, so acting on mail already in Trash needs `in:trash` in its query.

| Operator | Example | Notes |
|---|---|---|
| bare text | `invoice receipt` | full-text across subject, sender name/email, snippet, body text, and attachment filenames |
| quoted phrase | `"quarterly review"` | phrase search across text fields |
| `+` | `+unicorn` | exact word, case-insensitive. Matches the whole token only, so `+unicorn` does not match "unicorns". The text fields are not stemmed, so plain words already match the same way. |
| `from:` / `to:` / `cc:` / `bcc:` | `from:alice@example.com` | whole address, case-insensitive; no partial or domain match |
| `subject:` | `subject:"quarterly review"` | quoted phrase, exact within tokens |
| `body:` | `body:reimbursement` | full-text body |
| `label:` | `label:inbox` | matches by `provider_id` (case-insensitive) |
| `in:` | `in:sent`, `in:anywhere`, `in:archive`, `in:snoozed` | folder/system-label shortcut |
| `category:` | `category:promotions` | provider category mapped to labels where available |
| `list:` | `list:<newsletter.example.com>` | List-Id header |
| `deliveredto:` | `deliveredto:alias@example.com` | Delivered-To header, whole address |
| `rfc822msgid:` | `rfc822msgid:abc@example.com` | RFC 822 Message-ID header |
| `is:` | `is:unread`, `is:starred`, `is:answered`, `is:important`, `is:muted`, `is:$forwarded` | flags, labels, and registered custom filters. `is:answered` works on both IMAP (`\Answered`) and Gmail API (derived from sent replies). IMAP keywords use `is:$keyword`. |
| `has:` | `has:attachment`, `has:calendar`, `has:link`, `has:link-heavy`, `has:link-none`, `has:drive`, `has:document`, `has:spreadsheet`, `has:presentation`, `has:youtube`, `has:inline` | attachment/body metadata where indexed. `has:calendar` (aliases `has:invite`, `has:invites`) matches email calendar invites. `has:link` matches any external link (excludes trackers/unsubscribe URLs). `has:link-heavy` matches newsletter-shaped mail. Gmail rich-content filters search indexed body/html/attachment hints. |
| `has:userlabels` / `has:nouserlabels` | `has:userlabels` | messages with or without non-system labels |
| star variants | `has:yellow-star`, `has:purple-question` | normalized to starred because mxr stores a boolean star, not Gmail's per-color star variant |
| `before:` / `after:` / `date:` | `after:2026-01-01`, `before:04/18/2004`, `date:today` | `YYYY-MM-DD`, `YYYY/MM/DD`, `MM/DD/YYYY`, plus `today`, `yesterday`, `this-week`, `this-month` |
| `older_than:` / `newer_than:` | `older_than:30d`, `newer_than:2w` | relative durations with `d`, `w`, `m`, or `y` |
| `older:` / `newer:` | `older:30d`, `newer:7d` | aliases for `older_than:` / `newer_than:` |
| `size:` / `larger:` / `smaller:` | `larger:10m` | message size filters |
| `filename:` | `filename:invoice.pdf` | attachment names |
| `OR`, `{...}` | `from:amy@example.com OR from:david@example.com`, `{from:amy@example.com from:david@example.com}` | match any term |
| `AND`, `NOT`, `-`, `(...)` | `from:vendor@example.com AND (label:bills OR label:travel)`, `dinner -movie` | `AND` is implicit between adjacent terms |
| field groups | `subject:(dinner movie)` | applies the field to each grouped term |
| `AROUND` | `holiday AROUND 10 vacation` | word proximity where supported by the lexical index |

The parser lives in the public `mail-query` crate. mxr re-exports its AST and maps that AST onto local Tantivy/SQLite/semantic execution. That means parser parity and execution parity are related, but not identical: some Gmail vocabulary maps exactly, some maps to mxr's local model, and some future Gmail/custom filters intentionally fail closed unless registered.

## Search modes

`mxr search` accepts `--mode lexical|hybrid|semantic`. Default is whatever `config.search.default_mode` is set to.

- `lexical`: Tantivy BM25 only. Exact, fast, deterministic.
- `hybrid`: lexical + dense retrieval, fused with reciprocal-rank fusion. Best recall.
- `semantic`: dense retrieval only. Useful when you don't know the keywords.

Field prefixes route to chunk types under hybrid/semantic:

- `subject:` → header chunks
- `body:` → body chunks
- `filename:` → attachment-origin chunks

```bash
mxr search "body:house of cards" --mode hybrid --explain
mxr search "subject:quarterly report" --mode hybrid --explain
mxr search "filename:roadmap" --mode hybrid --explain
```

## Output formats

Most reads accept `--format <FORMAT>`. Available values per command live in the auto-generated CLI pages; the union is:

| Format | Use it for |
|---|---|
| `table` | human reading; default for terminals |
| `json` | one full record per call (single-payload commands) |
| `jsonl` | line-delimited JSON, one record per line (streaming-friendly) |
| `ids` | one ID per line; pipe into `xargs`, `fzf`, etc. Most commands print message ids; `mxr desk` prints thread ids, which is what `mxr desk done` takes. |
| `csv` | spreadsheet ingest |

For canonical field names per command, see [JSON output schemas](/reference/json-output/). For what's safe to script and which mutations accept piped IDs, see the [automation contract](/guides/automation-contract/).

## Times in words

Every flag that takes a time reads the same phrases: `snooze --until`,
`send --at`, `--remind-after`, `remind --when`, `send-time --at` and
`commitments add --due`. Phrases such as `fri 3`, `tomorrow 9am` and `in 2d`
resolve in your local time zone. Preview one before a flag uses it:

```bash
mxr time "fri 3"
```

The [time phrases reference](/reference/time-phrases/) lists every phrase.

## IPC buckets

The CLI is a thin wrapper around daemon IPC. Conceptually, every subcommand falls into one of three buckets:

- **`core-mail`**: stable mail/runtime capabilities. Search, read, mutate, sync, send.
- **`mxr-platform`**: accounts, rules, saved searches, subscriptions, semantic runtime.
- **`admin-maintenance`**: status, events, logs, doctor, bug reports, local reset, repair.

Client-specific shaping (TUI panes, web view models) is _not_ a daemon concern. The daemon serves reusable truth; clients shape it for their UI.

This matters when reading the auto-generated pages: most flags fall cleanly within their bucket and don't surprise across them.

## Daemon lifecycle

`mxr` autostarts the daemon. You don't need to manage it yourself unless debugging.

- `mxr daemon`: starts it explicitly (use `--foreground` to see logs)
- `mxr restart`: reaps the running daemon and starts a fresh one against the current binary
- `mxr status`: health check
- `mxr reset --hard` / `mxr burn`: destroy local runtime state (preserves config + credentials by default)

## Exit codes

| Code | Meaning | Error kinds |
| --- | --- | --- |
| `0` | Success | |
| `1` | General error | |
| `2` | Usage error: bad flags or arguments | |
| `3` | Daemon not running or unusable | `daemon_unavailable`, `daemon_incompatible` |
| `4` | Auth error | `daemon_auth`, `auth` |

Exit `3` means no request reached a usable daemon. The daemon is not running, could not be reached after an autostart attempt, or speaks a protocol this build cannot use. With `MXR_DAEMON_AUTOSTART=off`, the daemon is never started for you, so a missing daemon always exits `3`.

Exit `4` means the daemon rejected the token the client presented (`daemon_auth`), or answered a request with an auth error (`auth`). Any auth error from the daemon exits `4`, whichever command asked. So does an account whose provider rejected its credentials, such as a revoked Gmail grant or an IMAP or SMTP login refusal; the message says what to do, usually to sign the account in again.

Other failures exit `1`.

### Error output for scripts

When a command prints JSON or JSONL, either because you passed `--format json` or `--format jsonl`, or because stdout is not a terminal, a failure with exit code `3` or `4` also writes one line to stderr:

```json
{"error":{"kind":"daemon_unavailable","message":"MXR_DAEMON_AUTOSTART=off and no compatible daemon is available; ...","exit_code":3}}
```

Stdout only ever carries results. The human-readable error on stderr is the same text as without JSON output.

## See also

- [CLI command index](/reference/cli/): every subcommand, alphabetical
- [Automation contract](/guides/automation-contract/): `--format`, `--dry-run`, stdin support per command
- [JSON output schemas](/reference/json-output/): canonical field names
- [HTTP bridge](/reference/bridge/): same surface over HTTP
