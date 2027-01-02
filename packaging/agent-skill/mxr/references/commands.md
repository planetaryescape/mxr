# mxr CLI Command Reference

Use `mxr COMMAND --help` to check the flags in the installed version. Pronounce mxr “Mixer”.

## Table of contents

- [Conventions](#conventions)
- [Output formats](#output-formats)
- [Search syntax](#search-syntax)
- [Query / read](#query--read)
- [Compose, drafts, send](#compose-drafts-send)
- [Message mutations](#message-mutations)
- [Snooze, reminders, reply-later](#snooze-reminders-reply-later)
- [Screener (sender triage)](#screener-sender-triage)
- [Snippets](#snippets)
- [LLM-assisted](#llm-assisted)
- [Semantic search](#semantic-search)
- [Analytics & relationship intelligence](#analytics--relationship-intelligence)
- [Saved searches](#saved-searches)
- [Attachments](#attachments)
- [Calendar invites and events](#calendar-invites-and-events)
- [Rules](#rules)
- [Labels](#labels)
- [Accounts](#accounts)
- [Daemon, sync, diagnostics](#daemon-sync-diagnostics)
- [Web bridge](#web-bridge)
- [Config](#config)
- [Reset / burn / undo](#reset--burn--undo)
- [Notes for agents](#notes-for-agents)

---

## Conventions

- Get message IDs from `mxr search "QUERY" --format ids` or `.results[].message_id` in search JSON.
- Get the newest matching thread ID from `mxr thread --search "QUERY" --first --format ids`. Search JSON contains message IDs.
- **Draft ID** = UUIDv7. From `mxr drafts --format json` or printed by `mxr compose`.
- **Mutation ID** = printed by destructive mutations (`archive`, `trash`, `spam`, `read`, `read-archive`). Pass to `mxr undo` within ~60s.
- **`--dry-run`** = preview without mutating. Exercises the same selection path as the real mutation.
- **`--yes`** = skip confirmation. Use it for non-interactive batches of reviewed IDs. A retained archive operation or an `--all` preview token needs no `--yes`. On `compose`/`reply`/`reply-all`/`forward` it is the **send** switch — to save a draft instead, use `--draft` (see [Compose, drafts, send](#compose-drafts-send)).
- **`--search QUERY`** = batch path; resolves to multiple IDs. Mutually exclusive with positional `<id>...`. Most mutations also accept piped IDs on stdin. It takes the newest 1,000 matches at most, found lexically whatever `search.default_mode` is. When more match, the dry run, the confirmation prompt and (with `--yes`) stderr say `More than 1,000 messages match; only the newest 1,000 are selected. Narrow the search to reach the rest.`, and JSON output adds `capped: true`. The daemon gives no exact total, so there is no count of the rest. `mxr unsubscribe <address>` reports it the same way, per address. Explicit and piped IDs have no cap. On `archive`, `read-archive`, `label` and `unlabel` the notice ends `Pass --all to act on every match, or narrow the search.`
- **`--all`** (`archive`, `read-archive`, `label`, `unlabel`; needs `--search`; conflicts with ids and `--async`) = act on every match as one daemon-side job, never sending ids over the socket. `--dry-run` prints `selected_messages`, `selected_threads`, `accounts[]`, a 20-message `messages[]` sample, `capped: false` and a single-use 10-minute `preview_token` (`--format csv|ids` are refused). `--yes` alone creates a fresh selection. To commit an earlier preview, keep the same command and replace `--dry-run` with `--preview-token TOKEN`. The CLI waits for completion and reports progress on stderr. JSON includes `job.job_id`. Use `--format ids` to print only that ID. With `--no-wait`, the command returns when the daemon accepts the job. A failed job exits non-zero naming the counts and the first failure; mail added after the preview is untouched. `label --all`/`unlabel --all` accept only labels the user created in every account they reach (system labels like INBOX/TRASH/SPAM, provider folders, IMAP flags and unknown names are refused); the dry run pins each name to its label, so a later rename does not change what the job edits, and a label deleted before the start refuses it ("preview again"). The search is at most 2,048 bytes; at most 8 labels. An `--all` job cannot be undone: it keeps no undo, so the dry run is the check, and `mxr undo <job_id>` on one says so. The `mxr jobs` listing has empty `undo_ids`/`failures` with `undo_id_count`/`failure_count`; `mxr jobs <job_id>` carries the first 50 failures and every undo id (an `--all` job has none). If `--all --yes` loses the daemon's reply and the job has not appeared after 10 s, it exits non-zero with the job id: the outcome is unknown, so check `mxr jobs <job_id>` before re-running. A daemon restart ends a running job as `failed` ("interrupted") with its persisted counts.
- **`--first` / `--limit N`** (on read-shaped commands with `--search`) = cap how many matches the command iterates over.

---

## Output formats

Choose the output format explicitly in a script. For example, `mxr search`
prints a table in a terminal and JSON in a pipe. For `saved`, `drafts`,
`deliveries`, `replies` and `snippets`, put `--format` before the subcommand.

| Format  | Description |
|---------|-------------|
| `table` | Human-readable table |
| `json`  | Single JSON payload |
| `jsonl` | One JSON object per line (good for streams, `events`, `history`, search) |
| `csv`   | CSV |
| `ids`   | One ID per line. Check the ID type before you pipe it into another command. |

Available on (non-exhaustive): `search`, `count`, `cat`, `thread`, `status`, `saved run`, `snoozed`, `replies list`, `screener list`, `contacts asymmetry|decay`, `subscriptions`, `storage`, `response-time`, `stale`, `wrapped`, `events`, `history`, `notify`, `logs`, `drafts list`, `sync --status`, `accounts`, `labels`, `rules list`, `summarize`, `draft-assist`, `attachments list`.

---

## Search syntax

BM25 lexical search by default (Tantivy). `--mode hybrid` adds dense recall via RRF when semantic is enabled. `--mode semantic` is dense-only.

### Field prefixes

| Prefix | Example | Notes |
|--------|---------|-------|
| `from:` | `from:alice@x.com` | |
| `to:` | `to:bob@x.com` | |
| `cc:` | `cc:legal@x.com` | |
| `bcc:` | `bcc:archive@x.com` | |
| `subject:` | `subject:invoice` | |
| `body:` | `body:deadline` | |
| `filename:` | `filename:contract.pdf` | Attachment names |
| `list:` | `list:newsletter@x.com` | List-ID header |
| `deliveredto:` | `deliveredto:alias@x.com` | |
| `label:` | `label:Important` | Any label, including user labels |
| `category:` | `category:promotions` | Gmail-style: `promotions`, `social`, `updates`, `forums`, `personal`, `purchases`, `reservations` |

`from:`, `to:`, `cc:`, `bcc:` and `deliveredto:` match the **whole address**,
case-insensitively. There is no partial or domain matching: `from:alice` and
`from:x.com` both return nothing — pass `from:alice@x.com`.

### State filters

| Filter | Meaning |
|--------|---------|
| `is:unread` / `is:read` | |
| `is:starred` | |
| `is:important` | Maps to `IMPORTANT` label |
| `is:muted` | Maps to `MUTED` label |
| `is:draft` / `is:drafts` | |
| `is:sent` | |
| `is:trash` / `is:deleted` | |
| `is:spam` / `is:junk` | |
| `is:answered` / `is:replied` | |
| `is:inbox` | |
| `is:archived` / `is:archive` | |

### Location

| `in:` value | Box |
|-------------|-----|
| `inbox` | Inbox |
| `anywhere` / `all` / `allmail` / `all_mail` | All mail |
| `drafts` | Drafts |
| `sent` | Sent |
| `trash` / `deleted` | Trash |
| `spam` / `junk` | Spam |
| `archived` / `archive` | Archive |
| `snoozed` | Snoozed |

### Has / attachments

| `has:` value | Match |
|--------------|-------|
| `attachment` / `attachments` | Any attachment |
| `drive` | Google Drive link |
| `document` / `spreadsheet` / `presentation` | Specific Drive types |
| `youtube` | YouTube link |
| `inline` / `image` / `inline-image` / `inline-images` | Inline image |
| `userlabels` / `nouserlabels` | Has any / no user labels |
| `yellow-star`, `red-star`, `orange-star`, `green-star`, `blue-star`, `purple-star`, `red-bang`, `yellow-bang`, `green-check`, `blue-info`, `purple-question` | Gmail superstars |

### Time

| Form | Example |
|------|---------|
| `after:` / `before:` | `after:2026-01-01`, `before:2026/03/15` |
| `older:Nd|Nw|Nm|Ny` | `older:30d`, `older:2w`, `older:6m` |
| `newer:` (same units) | `newer:7d` |
| `newer_than:` / `older_than:` | Same as above |
| `date:` | Specific date |
| Presets | `today`, `yesterday`, `this-week`, `this-month` |

### Size

| Form | Example |
|------|---------|
| `larger:` / `smaller:` | `larger:5M smaller:7M` |
| `size:` | `size:10MB` |

Units: `b`, `kb`, `mb`/`m`, `gb`. Time units: `d`, `w`, `m` (months), `y`.

### Combining

- Space = AND: `from:alice@x.com subject:meeting`
- `OR`: `subject:meeting OR subject:standup`
- Mix freely: `from:alice@x.com subject:invoice is:unread after:2026-01-01 has:attachment`

---

## Query / read

### `mxr search [QUERY] [OPTIONS]`
Search messages. For a local lexical read, use `mxr --local-read search "QUERY" --format json`. The daemon refuses hybrid or semantic search and `--triage` in this mode. Daemon autostart can still trigger independent background sync.

```
--format <FORMAT>         table | json | jsonl | csv | ids
--account <ACCOUNT>       Restrict the search to one enabled account
--limit <N>               Page size (defaults to search.max_results)
--offset <N>              Skip this many results
--mode <MODE>             lexical | hybrid | semantic
--sort <SORT>             date | relevance
--group-by <FIELD>        from | list | category
--triage                  Show cached ACTION, FYI or ROUTINE verdicts
--explain                 Print scoring breakdown
```

### `mxr count <QUERY> [OPTIONS]`
Count matching messages. Returns a single number.

```
--mode <MODE>             lexical | hybrid | semantic
--format <FORMAT>
```

### `mxr cat [MESSAGE_ID] [OPTIONS]`
Display a message. ID can be positional, piped on stdin, or resolved via `--search`.

```
--search <QUERY>          Iterate matches with separators
--first                   Most recent match only
--limit <N>               Cap matches (multi-message output)
--view <VIEW>             reader (default) | raw | html | headers
--assets                  Include inline images
--raw                     Shortcut for --view raw
--html                    Shortcut for --view html
--format <FORMAT>
```

### `mxr thread [THREAD_ID] [OPTIONS]`
Display a full thread.

```
--search <QUERY>          Dedupe by thread
--first / --limit <N>
--format <FORMAT>
```

### `mxr thread-preview <THREAD_ID>... [OPTIONS]`
Up to 100 threads at a glance, no bodies: subject, latest sender, latest date (`latest_at`, unix seconds), snippet, `message_count`, `unread_count`, `has_attachments`. Unknown ids are left out.

```
--format <FORMAT>         json, jsonl, csv, ids, table
```

### `mxr headers [MESSAGE_ID] [OPTIONS]`
Raw RFC 5322 headers. Same `--search` / pipe semantics as `cat`. With `--format json`, the response also includes `auth_results` parsed only from `Authentication-Results` headers above the first `Received:` boundary.

### `mxr keywords <MESSAGE_ID> [OPTIONS]`
Read or update custom IMAP keywords on a message:

```
mxr keywords <id> --format json           # Read current keywords
mxr keywords <id> --add '$Important'      # Add one or more keywords
mxr keywords <id> --remove '$Important'   # Remove one or more keywords
mxr keywords <id> --set '$Label1' '$Label2' # Replace all keywords
mxr keywords <id> --clear                 # Clear all keywords
```

### `mxr export [THREAD_ID] [OPTIONS]`
Export thread(s) or search results.

```
--search <QUERY>
--format <FORMAT>         markdown (default) | json | mbox | llm-context
--output <PATH>
```

### `mxr labels`
List labels with unread/total counts.

### `mxr status [--watch] [--format <FMT>]`
Daemon status: uptime, accounts, message count, sync state. `degraded: true`
means the DB-backed part of the snapshot was skipped (reader pool saturated,
typically mid-sync) — accounts, message count, and sync rows are absent, not
zero. Poll again rather than concluding the mailbox is empty.

---

## Compose, drafts, send

All compose commands open `$EDITOR` (markdown + YAML frontmatter) unless `--body` or `--body-stdin` is provided. Inline `;snippet` expansions are resolved at parse time.

**Save-vs-send — read before scripting compose/reply/reply-all/forward.** Each command's action is:

- `--draft` → **saves a draft, never sends.** Prints the saved draft identity. Review it with `mxr send <id> --dry-run` before sending. Use this to create a draft of any kind (new, reply, reply-all, forward). Threading is preserved.
- `--yes` → **sends now.** (Confusingly, `--yes` reads as "skip confirmation" but it is the send switch.)
- neither → interactive: opens `$EDITOR`, then saves a draft.
- `--dry-run` → preview only; reports the action (`save draft` / `send`) it would take.

`--draft` and `--yes` are mutually exclusive (clap rejects both), so once you pass `--draft` no added flag can turn a save into a send. **When you want a draft, always pass `--draft` — do not rely on omitting `--yes`, and never add `--yes` to a command you previewed as a draft.**

### `mxr compose [OPTIONS]`
```
--to <EMAILS>             Comma-separated
--cc <EMAILS>
--bcc <EMAILS>
--subject <SUBJECT>
--body <STRING>
--body-stdin              Read body from stdin
--attach <PATH>           Repeatable
--from <ACCOUNT_OR_ADDRESS>
                           Account to send from, or a registered owned
                           address to use as the per-message From
--account <ACCOUNT>        Disambiguate an address owned by multiple accounts
--draft                    Save as a draft (never sends; conflicts with --yes)
--yes                      Send now
--dry-run
--format <FORMAT>
```

### `mxr reply <MESSAGE_ID> [OPTIONS]`
```
--body <STRING> | --body-stdin
--from <OWNED_ADDRESS> / --account <ACCOUNT>
--attach <PATH>            Repeatable
--draft                    Save as a draft (never sends; conflicts with --yes)
--yes / --dry-run / --format
```

### `mxr reply-all <MESSAGE_ID> [OPTIONS]`
Same flags as `reply` (including `--draft`). Replying to a message you sent goes to its original recipients, not back to you (unless you were its only recipient).

### `mxr forward <MESSAGE_ID> [OPTIONS]`
```
--to <EMAILS>
--body <STRING> | --body-stdin
--draft                    Save as a draft (never sends; conflicts with --yes)
--yes / --dry-run / --format
```

### `mxr drafts [SUBCOMMAND]`
```
mxr drafts                # list (default)
mxr drafts list
mxr drafts scheduled      # Pending scheduled sends, soonest first (--format json before the subcommand)
mxr drafts recover        # List Sending drafts whose outcome needs checking
mxr drafts resume <id>    # Cannot clear an unknown send outcome; query it first
mxr drafts edit <id>      # Edit a markdown draft in $EDITOR
mxr drafts edit <id> --subject "New subject" --body "Updated text" --dry-run
mxr drafts edit <id> --to a@example.com --cc b@example.com --bcc c@example.com --from me@example.com --attach ./file.pdf --body-stdin
mxr drafts --format json sync-status [id] # Inspect provider sync state, errors, and conflicts
mxr drafts retry <id>     # Retry syncing a failed or pending draft (inspect sync-status first)
mxr drafts --format json resolve <id> --keep-local --dry-run
mxr drafts --format json resolve <id> --keep-remote --dry-run
mxr drafts resolve <id> --keep-local --expected-revision <N>
mxr drafts resolve <id> --keep-remote --expected-revision <N>
mxr drafts delete <id> --dry-run
mxr drafts delete <id>    # Permanently delete (`discard` is an alias)
mxr drafts push <id> --dry-run
mxr drafts push <id>      # Explicitly push/update provider draft on Gmail or IMAP
```

mxr's local store is canonical. Saving or editing a draft commits to SQLite
immediately and queues automatic background sync on Gmail and IMAP when the
server exposes or allows `\Drafts` (including iCloud Mail). Normal `mxr sync`
pulls clean remote edits and removes a clean local row after a remote discard
or send; concurrent edits mark the draft `conflicted`, preserve both copies,
and block sending until resolved with `mxr drafts resolve` (pass `revision`
from the JSON dry-run preview as `--expected-revision`). Local deletion removes
the local row immediately and queues remote deletion for provider-linked drafts
so offline discards clean up the server copy on reconnect. Accounts without
server-draft support stay `local_only` (explicit `push` refuses without
changing the local draft). CLI, TUI, web, and MCP share this lifecycle.

### `mxr send <DRAFT_ID> [OPTIONS]`
```
--expected-revision <N>  Required from the reviewed preview
--expected-workspace <JSON> Required, unchanged from the reviewed preview
--operation-id <ID>      Retain before submitting; defaults to draft ID/revision
--account <ACCOUNT>
--at <TIME>               Schedule (same forms as snooze --until)
--dry-run                 Show what would be sent
--override-safety <TOKEN> Use the single-use token from --check
--format <FORMAT>
```

Preview a saved draft and retain its revision and operation ID before sending
or scheduling it:

```bash
mxr send DRAFT_ID --dry-run --format json
mxr send DRAFT_ID --expected-revision REVISION_FROM_PREVIEW \
  --expected-workspace '<OWNER_JSON_FROM_PREVIEW>' \
  --operation-id OPERATION_ID_FROM_PREVIEW
mxr send-outcome OPERATION_ID_FROM_PREVIEW --account ACCOUNT_ID \
  --expected-workspace '<OWNER_JSON_FROM_ORIGINAL_PREVIEW>' --format json
```

Keep the exact `expected_workspace` JSON from the preview and pass it unchanged,
shell-quoted, on saved-draft sends and outcome queries. `--at` requires both
`--expected-revision` and `--expected-workspace` from the preview. The scheduler
assigns a separate operation identity. Query its latest outcome with
`mxr send-outcome 'draft:DRAFT_ID' --account ACCOUNT_ID --expected-workspace '<OWNER_JSON_FROM_SCHEDULE_PREVIEW>' --format json`; the ordinary send preview's operation ID does not identify a scheduled attempt.
`unknown` means do not resend; only explicit `not_accepted` evidence allows a
newly reviewed operation.

### `mxr send-outcome <OPERATION_ID> --account <ACCOUNT_ID>`
Inspect a retained send after a disconnect, including after draft cleanup.
Results distinguish `accepted`, `not_accepted`, and `unknown`; a missing result
means no submission was claimed. Keep both the operation ID and exact workspace
JSON printed by the original preview; do not infer a new owner after a daemon
change.

One-shot `compose`, `reply`, `reply-all`, and `forward` commands with `--yes`
print their operation ID and query command to stderr before submission. If the
response is lost, query that ID; rerunning the command creates a new draft.

### `mxr unsend <DRAFT_ID>`
Cancel a scheduled send. Draft itself is preserved. `mxr drafts scheduled`
lists what is still waiting to go out.

---

## Message mutations

All accept a positional `<MESSAGE_ID>...`, piped IDs on stdin, OR `--search <QUERY>`. All support `--yes` and `--dry-run`. Destructive ones print a mutation ID for `mxr undo`.

| Command | Effect |
|---------|--------|
| `mxr archive <id>` | Remove from inbox |
| `mxr read-archive <id>` | Mark read + archive |
| `mxr trash <id>` | Move to trash |
| `mxr spam <id>` | Report as spam |
| `mxr star <id>` / `mxr unstar <id>` | |
| `mxr read <id>` / `mxr unread <id>` | |
| `mxr label "<name>" <id>` / `mxr unlabel "<name>" <id>` | |
| `mxr move "<label>" <id>` | Move to label/folder |
| `mxr unsubscribe <id>` | Use List-Unsubscribe header |
| `mxr unsubscribe <address>` | One request per address, from its newest message with a usable List-Unsubscribe method (date first); `--dry-run` shows it |

### `mxr archive-operation [OPERATION_ID]`

For an ordinary archive, keep `identity.operation_id` from the JSON dry run.
After review, submit that exact selection with `mxr archive-operation OPERATION_ID --submit`.
For `archive --all`, use the preview token instead.

After a lost Archive response, query the retained operation ID before taking
another action. Submitting the same ID resumes only `pending` items; an
`unknown` provider effect is never repeated. With no ID, the command lists
retained operations. Output formats are table, json, jsonl, and ids; CSV is
rejected. See the [Archive recovery recipe](https://mxr.sh/guides/recipes/#recover-a-mailbox-archive-action).

### `mxr open [MESSAGE_ID] [OPTIONS]`
Open in browser (provider web UI).
```
--search <QUERY> --first | --limit <N> --yes   # Multi-tab requires --yes
```

### `mxr undo <MUTATION_ID> [OPTIONS]`
Undo a recent destructive op. ~60s window.
```
--dry-run / --format
```

---

## Snooze, reminders, reply-later

### `mxr snooze [MESSAGE_ID]... --until <TIME> [OPTIONS]`
Time forms: presets (`tomorrow`, `tonight`, `monday`..`sunday`, `weekend`), conversational (`in 2h`, `tomorrow 9am`, `monday 5pm`), RFC3339 (`2026-06-01T15:00:00Z`).
```
--search <QUERY> / --yes / --dry-run / --format
```

### `mxr unsnooze [MESSAGE_ID]... [OPTIONS]`
```
--all                     Unsnooze everything
--dry-run / --format
```

### `mxr snoozed [--format <FMT>]`
List snoozed with snooze + wake times.

### `mxr remind <MESSAGE_ID> [OPTIONS]`
Follow-up reminder on an outbound message — fires only if no reply arrives.
```
--when <TIME>             Same forms as snooze --until
--cancel                  Cancel an existing reminder
```

### `mxr replies [SUBCOMMAND]`
This queue contains messages the user flagged for later. To find
unanswered threads, use `mxr search 'is:owed-reply'`. For the ranked
queue of replies the user owes, run `mxr owed`.
```
mxr replies               # list (default)
mxr replies list
mxr replies --format ids
mxr replies walk
mxr replies add <message_id>
mxr replies remove <message_id>
```

---

## Screener (sender triage)

Inspect the queue before you change a sender decision. Put `--account`
and `--format` before the subcommand. For senders older than 14 days
or in other folders, include `--all-senders`.

```
mxr screener --format json queue
mxr screener --format json queue --all-senders --limit 20
mxr screener list
mxr screener allow EMAIL
mxr screener deny EMAIL
mxr screener feed EMAIL
mxr screener paper-trail EMAIL
mxr screener clear EMAIL
```

These decisions are local. For new mail, `deny` marks the message read
and moves it from Inbox to Trash in mxr. `feed` and `paper-trail` keep
the sender off the desk. To add a local label, append `--label NAME`
to `allow`, `deny`, `feed` or `paper-trail`.

---

## Snippets

`;name` expansions resolved during compose.

```
mxr snippets                          # list (default)
mxr snippets --format json list
mxr snippets set update "The {project} review is on {day}." --vars project,day
mxr snippets remove <name>
```

---

## LLM-assisted

Requires `[llm] enabled = true` in config. Local (Ollama/LM Studio) and cloud (OpenAI, etc.) providers supported.

### `mxr summarize [THREAD_ID] [OPTIONS]`
Summarise a thread. Multi-summary output separated by `--- THREAD_ID ---`.
```
--search <QUERY>
--first                   Only most recent matching thread
--limit <N>               Cap threads summarized (mind metered endpoints)
--format <FORMAT>
```

### `mxr draft-assist [THREAD_ID] [INSTRUCTION] [OPTIONS]`
Generate a draft reply. Output goes to **stdout** — never auto-sends. Pipe into `$EDITOR` or use in `--body`.
```
mxr draft-assist <thread_id> "decline politely"
mxr draft-assist --search "from:sales@acme.com" --first --instruct "schedule a call"

--search <QUERY>
--first
--limit <N>
--instruct <TEXT>         Long form; required when --search is used
--format <FORMAT>
```

### `mxr compose assist (--draft <ID> | --reply-to <MSG> [--all] | --forward <MSG> --to <ADDR> | --new --account <A> --to <ADDR> --subject <S>) [OPTIONS]`
Writing help that builds on what is typed. Prints a **proposal** and changes nothing; `mxr compose apply <PROPOSAL_ID> --draft <ID>` writes it into a stored draft's text region (refuses if that text changed since). Empty text writes the message, text finishes it keeping every sentence, `--select` rewrites only that part. Unknowns come back as `[[?: ...]]` gaps and a draft with a gap cannot be sent (no override). The typed text is data, not instructions.
```
mxr compose assist --reply-to <message_id> --text - <<< "Thursday works. numbers by wed"
mxr compose assist --draft <draft_id> --instruction "mention the invoice" --format json
mxr compose apply <proposal_id> --draft <draft_id>

--text <PATH|->          Your typed text (without signature); --draft reads the stored draft
--select <START..END>    Byte offsets on character boundaries
--write | --finish | --polish   Override the action picked from the text
--instruction <TEXT>
--revise <PROPOSAL_ID>   Apply the instruction to an earlier proposal (your text stays --text)
--shorter --warmer --formal --proofread
--format <FORMAT>        json prints the proposal; otherwise {+added+} [-removed-] and the gaps
```
Stage lines print to stderr. `draft-assist` and `draft refine` still work.

### `mxr llm status [--format <FMT>]`
Show configured LLM provider, model and, per feature, the model, route order and route health (`ok`, `cooling until`, `broken`, `no key`). Never probes the endpoint.

### `mxr llm key status|set <anthropic|openai|openrouter>|remove <provider> [--dry-run] [--format <FMT>]`
Manage the API keys behind routed models (`claude-*` via Anthropic then OpenRouter, `gpt-*` via OpenAI then OpenRouter) and `[llm.fallback]`. `set` reads the key from stdin only (`printf %s "$KEY" | mxr llm key set openrouter`); `status` shows presence and source, never the key. Additional OpenAI-compatible fallback endpoints live under `[[llm.fallback.endpoints]]` in `config.toml`.

### `mxr briefing gists THREAD_ID... [--generate [--automated]] [--format <FMT>]`
The one-line gist the desk and inbox rows show, for up to 100 conversations. Answers from the cache; `--generate` queues missing gists for conversations from people, and `--automated` (needs `--generate`) also queues receipts, alerts and other automated mail, which sends that mail's text to the configured model. A gist is kept only if every number in it is in the mail. `mxr events --type gist` shows each as it lands.

---

## Semantic search

Local dense retrieval layered on top of lexical BM25. Embeddings stay local.

```
mxr semantic status
mxr semantic enable
mxr semantic disable
mxr semantic reindex                  # Resumable; skips what is already embedded
mxr semantic reindex --force          # Re-embed everything (corrupt/half-migrated index)
mxr semantic profile list
mxr semantic profile install multilingual-e5-small
mxr semantic profile use multilingual-e5-small
```

Use modes via `mxr search --mode hybrid` (RRF: lexical + dense) or `--mode semantic`.

Fielded dense queries respect chunk source kinds: `subject:` → header chunks, `body:` → body chunks, `filename:` → attachment-origin chunks. Scanned PDFs need `pdftoppm` and `tesseract`; images are not read.

---

## Analytics & relationship intelligence

### `mxr sender <EMAIL> [OPTIONS]`
Per-sender aggregates: volume, response cadence, open threads.
```
--account <NAME>          Restrict to a specific account
--format <FORMAT>
```

### `mxr contacts <SUBCOMMAND>`
Materialized contacts table.
```
mxr contacts --format json asymmetry --min-inbound 3 --limit 50 --account NAME
  # Rank by reply imbalance (|inbound - outbound| / max)

mxr contacts --format json decay --threshold-days 30 --max-lookback-days 1095 --limit 50 --account NAME
  # Contacts where last inbound is older than last outbound by > threshold-days

mxr contacts refresh
  # Force full refresh of the materialized contacts table
```

### `mxr subscriptions [OPTIONS]`
Senders with `List-Unsubscribe` support.
```
--limit <N>               Default 200
--rank                    Sort by ROI: lowest open-rate first, archived-unread DESC
--format <FORMAT>
```

### `mxr storage [OPTIONS]`
Disk consumption rollup.
```
--by <DIM>                sender (default) | mimetype | label | message
                          (`message` returns biggest emails with IDs — pipe into trash/search)
--limit <N>               Default 50
--account <NAME>
--format <FORMAT>
```

### `mxr response-time [OPTIONS]`
Reply-latency percentiles (clock + business-hours).
```
--theirs                  Their reply latency (default: mine)
--counterparty <EMAIL>    Restrict to one counterparty
--since-days <N>
--account <NAME>
--format <FORMAT>
```

### `mxr stale [OPTIONS]`
Stale threads waiting for a reply.
```
--mine                    Last message is inbound — I owe a reply (default)
--theirs                  Last message is outbound — they owe me
--older-than-days <N>     Default 14 (excludes more recent activity)
--within-days <N>         Default 365 (excludes ancient threads)
--limit <N>               Default 100
--account <NAME>
--format <FORMAT>
```

### `mxr wrapped [OPTIONS]`
Year-in-review: volume, time patterns, top contacts, reply discipline, storage, newsletters, superlatives.
```
--ytd                     Jan 1 → now (default)
--year <YYYY>             Full calendar year UTC
--since-days <N>          Last N days (quarterly / ad-hoc)
--account <NAME>
--format <FORMAT>
```

---

## Saved searches

```
mxr saved                                                   # list (default)
mxr saved list
mxr saved add owed 'is:owed-reply' --mode lexical
mxr saved run <name>
mxr saved --format ids run owed
mxr saved delete <name>
--format <FORMAT>
```

---

## Attachments

```
mxr attachments list MESSAGE_ID --format json
mxr attachments list --search 'has:attachment' --first --format json
mxr attachments download MESSAGE_ID 1 --dir ./evidence
mxr attachments open MESSAGE_ID 1
```

The index starts at 1. Omit it to download all attachments. `open`
uses the system viewer.

---

## Calendar invites and events

```bash
mxr invites list --limit 20 --format json
mxr invite show MESSAGE_ID --format json
mxr invite reply MESSAGE_ID accept --dry-run --format json
mxr invites events --limit 20 --format json
mxr invites ics MESSAGE_ID --out event.ics
mxr invites caldav status --format json
mxr invites caldav events --limit 50 --format json
mxr invites caldav connect --url URL --username USER
mxr invites caldav push MESSAGE_ID --dry-run --format json
mxr invites caldav delete MESSAGE_ID --dry-run --format json
mxr invites caldav disconnect
```

`invites events` and `invites ics` need v0.6.382 or later. `invites caldav` adds opt-in CalDAV write-back (password is read via hidden prompt or stdin, never stored in `config.toml`). Always run `caldav push` and `caldav delete` with `--dry-run` first and confirm before writing. `events` also lists bookings, appointments and tickets found in ordinary mail. `--since-utc UNIX_SECONDS` drops past events and sorts the soonest first. Entries with `source_kind: "classified"` come from wording and can be wrong; read the message before relying on one.

An RSVP sends email to the organizer. Show the `--dry-run` preview and get approval before you run `invite reply` without it. Use `--out` for `.ics` files: piped output is JSON by default. `--out` overwrites an existing file.

---

## Rules

Deterministic-first rule engine. Rules are data: inspectable, replayable, idempotent, dry-runnable.

```
mxr rules                             # list (default)
mxr rules list
mxr rules show <name>
mxr rules add NAME --when 'from:billing@example.com' --then 'label:receipts' --priority 100
mxr rules edit <name>                 # Opens in $EDITOR
mxr rules validate --when '<COND>' --then '<ACTION>'
mxr rules enable NAME
mxr rules disable NAME
mxr rules delete <name>
mxr rules dry-run NAME
mxr rules dry-run --all --after 2026-01-01
mxr rules history
--format <FORMAT>
```

---

## Labels

```
mxr labels                            # list with counts (default)
mxr labels create <name>
mxr labels rename <old> <new>
mxr labels delete <name>
--format <FORMAT>
```

---

## Other mxr apps

```
mxr apps                              # Apps for the computer that runs mxr, and which are installed
mxr apps install email-todos          # Downloads and installs; ask the user first
mxr apps install raycast              # Opens the Raycast Store page
```

## Accounts

Supported providers: `gmail`, `imap`, `imap-smtp`, `smtp`, `outlook`, `outlook-work`.

```
mxr accounts                          # list (default)
mxr accounts discover <email>          # Find the provider and mail servers; adds nothing
mxr accounts add <provider>           # Interactive wizard, or pass flags below
mxr accounts show <account>
mxr accounts test <account>           # Connectivity check
mxr accounts repair <account>         # Re-save IMAP/SMTP passwords to secrets.toml
mxr accounts disable <account>
mxr accounts remove <account>         # Cached mail kept unless purged
```

### `accounts add` non-interactive flags
```
--account-name <KEY>
--email <EMAIL>
--display-name <NAME>
--gmail-bundled <true|false>          # Use bundled OAuth or custom
--gmail-client-id <ID>
--gmail-client-secret <SECRET>        # Or set MXR_GMAIL_CLIENT_SECRET
--imap-host <HOST>                    # Omit to look up the servers from --email
--imap-port <PORT>                    # Default 993
--imap-no-auth                        # Default: auth required
--imap-username <USER>
--imap-password <PASS>                # Or set MXR_IMAP_PASSWORD
--smtp-host <HOST>
--smtp-port <PORT>                    # Default 587
--smtp-no-auth
--smtp-username <USER>
--smtp-password <PASS>                # Or set MXR_SMTP_PASSWORD
```

### `mxr accounts addresses <SUBCOMMAND>`
Manage owned addresses (aliases). They drive direction inference and define
which From addresses the account may use.
```
mxr accounts addresses list --account <account>
mxr accounts addresses add --account <account> <email>
mxr accounts addresses add --account <account> <email> --primary
mxr accounts addresses remove --account <account> <email>   # refuses the primary; set-primary first
mxr accounts addresses set-primary --account <account> <email>
mxr accounts addresses add --account <account> <email> --dry-run   # also valid on remove
```

Add and remove reclassify the account's stored mail against the new owned set
in the same command. A message is sent when its From is owned or the provider
marks it as sent (Gmail's SENT label, or an English Sent folder over IMAP).
Arrival history is not rewritten. Each prints the counts as `to_outbound` (inbound mail that now reads as
sent) and `to_inbound` (sent mail that now reads as received); `--format json`
returns them with a `dry_run` field. `add` and `remove` take `--dry-run`, which
reports the same counts and changes nothing. Set-primary has no dry run. It
changes only the primary marker, so it never changes which addresses are owned,
but it runs the account-wide reconciliation, so its counts can be non-zero when
rows from an earlier change were stale.

`mxr compose --from <owned-address>` selects both the account and that sender
identity. Replies and forwards also accept `--from <owned-address>`. Dry-run
output reports the effective From that the real send path will use.

The account's configured `email` remains the default From when compose selects
an account by key. `set-primary` and `add --primary` change the address
inventory's `is_primary` marker; in mxr 0.6.12 they do not rewrite that
configured account email.

---

## Daemon, sync, diagnostics

### `mxr setup [OPTIONS]`
First-run wizard for demo / Gmail / IMAP / SMTP.
```
--demo                    Drop a fake-provider account in (legacy; prefer `mxr demo`)
--key <KEY>               Account key for demo (default `demo`)
--force                   Overwrite existing account
```

### `mxr demo [OPTIONS] [SUBCOMMAND]`
Isolated demo profile (`mxr-demo` instance). Does not touch your real config.
Sticky: once it finishes, every other `mxr` command targets the demo profile
until `mxr demo stop`. Changing the message count or seed version rebuilds the demo profile. Use `mxr` to reopen the active demo without changing its size.
```
--messages <N>            Synthetic messages to seed (default 50000)
--no-tui                  Seed and sync without opening the TUI
--reset                   Wipe the profile first (same as `reset` then start)

mxr demo status
mxr demo stop
mxr demo reset
```

`status` shows the active profile and its files. `stop` shuts down
the demo daemon. `reset` deletes the demo configuration and data.

Seeding a large mailbox takes minutes. The CLI waits on the daemon with no
wall-clock deadline and prints progress; it gives up only if nothing advances
for ten minutes. The demo is marked active as soon as the mailbox is seeded —
the analytics / Wrapped / semantic prewarms that follow are best-effort and
interruptible. Semantic indexing is watched for 90s and then left to finish in
the background (`mxr semantic status`); it never blocks the demo.

### `mxr daemon [--foreground]`
Start the daemon explicitly. Usually auto-started by other commands.

### `mxr restart`
Restart the daemon with the current binary.

### `mxr sync [OPTIONS]`
```
--account <NAME>
--status                  Show sync state instead of triggering
--wait                    Wait until the account itself reports idle
--wait-timeout-secs <N>   Bounds --wait only, not the sync. Default 60
--format <FORMAT>         For --status output
```
Triggering starts a sync in the daemon and returns as soon as it has started;
the account keeps syncing afterwards, through the rest of a backfill and any
queued tick. A second trigger while one is running joins it. `--wait` polls
until the account itself reports idle, printing a progress line on stderr
(`personal: 3,000/50,000 — Stored 3000 messages`) and exiting non-zero on a
sync failure newer than the trigger. `--status --format json` carries the same
counter as a `progress` object per account.

### `mxr doctor [OPTIONS]`
```
--reindex                 Drop search index (rebuilds on restart)
--reindex-semantic        Drop semantic index
--check                   Health check only
--semantic-status
--verbose
--index-stats / --store-stats
--rebuild-analytics       Reclassify Unknown directions, backfill list_ids, refresh contacts, business-hours latency
--refresh-contacts        Just the contacts table
--format <FORMAT>
```

### `mxr logs [OPTIONS]`
Tails by default.
```
--no-follow
--level <error|warn|info|debug|trace>
--since <DURATION|TIMESTAMP>
--purge
--format <FORMAT>         json/jsonl parses log lines into {timestamp, level, message}
```

### `mxr events [OPTIONS]`
Stream daemon events.
```
--type <EVENT_TYPE>
--format <FORMAT>
```

### `mxr history [OPTIONS]`
Persisted event history.
```
--category <CATEGORY>
--level <LEVEL>
--limit <N>               Default 50
--format <FORMAT>
```

### `mxr notify [--watch] [--format <FMT>]`
Unread summary tailored for status bars (tmux, polybar, etc.).

### `mxr bug-report [OPTIONS]`
Sanitized diagnostic bundle.
```
--edit                    Open in $EDITOR
--stdout
--clipboard
--github                  Open prefilled GitHub issue
--output <PATH>
--verbose
--full-logs
--no-sanitize
--since <DURATION>
```

---

## Web bridge

### `mxr web [OPTIONS] [COMMAND]`
Open `http://mxr.localhost:42829`, reusing the daemon bridge when healthy or starting a detached local bridge. Auto-authenticates via same-machine handshake.
```
stop                      Stop the detached local bridge
--host <ADDR>             Default 127.0.0.1
--port <N>                Default 42829; fixed local URL port
--auto-port               Try next available port on conflict
--print-url               Print URL instead of opening browser
--no-open                 Print URL, don't launch browser
--strict-port             Explicit fail-fast compatibility flag (default behavior)
--foreground              Run bridge in the current terminal for debugging
```

## Remote mailbox

One host computer keeps the mail; other devices connect to it over Tailscale. At a terminal these commands print plain text and ask before a change. Without a terminal they print JSON, never ask, and change nothing without `--confirm`. `mxr serve link` and `mxr serve key create` print a new credential at once, in a script too.

```
mxr serve                             # Address, waiting requests, devices (on the host)
mxr serve setup [--dry-run|--confirm] # Share this computer's mail; finds the address and port
mxr serve link                        # Single-use sign-in link and QR code, valid 2 minutes
mxr serve approve [CODE|ID]           # Let in a waiting computer or browser
mxr serve reject [CODE|ID]            # Turn it away
mxr serve devices                     # Everything that can use the mail (alias: clients)
mxr serve devices remove <NAME|ID>    # End its access (alias: revoke)
mxr serve devices grant <NAME|ID> --allow-triage
mxr serve stop [--all]                # Stop sharing; --all also stops mxr on this computer
mxr serve start                       # Share again
mxr connect <host.tailnet.ts.net>     # On the other computer: ask, wait, finish
mxr connect --status                  # Saved host, and whether it answers
mxr connect --local                   # Back to this computer's own mail
```

Never approve a request, print a sign-in link or grant access unless the user asked for that device. The user compares the check code on both screens; do not infer that it matches. `mxr serve link` output is a credential: whoever opens it gets full mail and device access for up to 30 days, so do not store or repeat it. With `--confirm`, `approve` and `reject` need the check code or request id, not a name. `--allow-admin` lets a device manage devices, keys and mail accounts, choose who answers in Ask, and run semantic indexing; it comes only from the host, for a device the user fully trusts.

To sign in a browser that cannot open a link, create an access key with `mxr serve key create`. The user can also manage passkeys, codes and devices in the web app under `Settings` → `Devices & passkeys`.

---

## Config

```
mxr config                            # show resolved config (default)
mxr config show
mxr config path                       # File path
mxr config edit                       # Open in $EDITOR
mxr config get <key>
mxr config set <key> <value>
```

---

## Reset / burn / undo

### `mxr reset --hard [OPTIONS]`
Destroys local runtime state after stopping the daemon. Preserves config.toml and credentials by default.
```
--hard                                                  Required scope marker
--dry-run                                               Preview
--including-config                                      Also delete config.toml (creds still kept)
--yes-i-understand-this-destroys-local-state            Required for non-interactive
```

### `mxr burn`
Alias for `mxr reset --hard`. Same flags.

### `mxr undo <MUTATION_ID> [--dry-run] [--format <FMT>]`
Reverse a recent destructive mutation. ~60s window.

---

## Misc

```
mxr version
mxr completions zsh
```

Other shells include `bash`, `fish`, `powershell` and `elvish`.

---

## Notes for agents

1. Preview destructive and batch operations with `--dry-run`. Show the selection to the user before committing.
2. Commit only the reviewed IDs, retained archive operation or `--all` preview token. A new search can include mail that arrived after review.
3. `mxr search "QUERY" --format ids` prints one page of message IDs for `cat` or `attachments list`. For `thread`, get thread IDs with `mxr thread --search "QUERY" --format ids`.
4. **`mxr undo` is short-lived.** Capture the mutation ID from any destructive output if you might need it.
5. **`draft-assist` never sends.** Output is stdout. Review the text before saving it with `mxr reply MESSAGE_ID --draft --body-stdin`.
6. **Reader mode is default for `cat`.** Use `--raw` or `--html` only if you specifically need them.
7. **`mxr web` for human handoff.** When the user wants to do something visual (lots of images, complex compose), launch the web UI rather than fighting the terminal.
8. **`mxr screener` before mass cleanup.** Triaging unknown senders avoids re-archiving the same noise next week.
9. **Aliases matter for analytics.** If `stale`, `response-time`, `contacts`, or `sender` produce odd results, check `mxr accounts addresses list --account <account>` — direction inference depends on knowing the user's addresses.
10. **`mxr reset --hard` preserves config and credentials by default.** Only suggest `--including-config` if the user explicitly wants a from-scratch reinstall.


## MCP setup

Run `mxr mcp serve` as a stdio server. Configure the profile on the selected daemon host. Keep the same table name throughout the file. If the existing configuration uses `agents` instead of `agent_surfaces`, keep that spelling. Mixing both names defines the setting twice.

For a read-only profile, replace `ACCOUNT_ID` with the intended account ID. If the table exists, edit it in place.

```toml
[agent_surfaces.profiles.mcp]
safety_policy = "read-only"
allowed_accounts = ["ACCOUNT_ID"]
allow_send = false
allow_destructive = false
```

After an authorised configuration change, restart the host daemon and reconnect the MCP client. Check `mxr_status` and its `sync_statuses[].account_id` before reading mail. Use `tools/list` for the installed schemas. If the user requires drafts, follow the [draft-only setup](https://mxr.sh/getting-started/agent-quick-start/). Saving a draft can sync it to the provider. See the [MCP reference](https://mxr.sh/reference/mcp/) for each tool's confirmation and workspace requirements.
