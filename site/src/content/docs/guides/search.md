---
title: Search workflow
description: Search local mail, page through results and preview actions on every match.
---

```sh
mxr search 'subject:invoice newer_than:30d' --limit 10 --format ids
```

This prints up to ten message IDs from the daemon's local index. If a
new invoice appears at your provider but the search misses it, [check
the last successful sync](/guides/observability/#is-my-mail-current)
before rebuilding the index.

[Compare Gmail searches](#gmail-message-search) or
[check the local timing on 200,000 sample messages](#local-search-timing).

## Ask Records for a receipt or a reference

Search returns emails. When what you want is a fact from a receipt, order
or booking (a booking reference, what you paid, the invoice PDF), ask
[Records](/guides/records/) instead: it answers with the field from the
record, one row per order rather than one per email, and searches all mail
only when no record matches.

```bash
mxr records ask "dell receipt"
```

## What a search matches

A search matches the words in a message's text. HTML markup, styles and scripts
are not indexed. Quoted replies and signatures are searchable, so a phrase you
only find inside an earlier message in the thread still matches.
`has:youtube`, `has:link` and the other `has:` filters still read the raw
message, so they keep finding links inside HTML.

At startup, mxr rebuilds the index if its text format has changed or if
the number of indexed messages differs from the count in a nonempty store.
During a rebuild, mxr reports when it uses limited search. If the rebuild
fails, restart the daemon or retry from the local store.

```bash
mxr doctor --reindex
```

## Common patterns

```bash
mxr search "from:alice@example.com is:unread"
mxr search "label:work has:attachment"
mxr search "subject:\"quarterly review\" after:2026-01-01"
mxr search "unsubscribe"
mxr search "label:inbox" --format ids
mxr search "adrian in:inbox" --limit 1000
mxr search "{from:amy@example.com from:david@example.com} subject:(dinner movie)"
mxr search "holiday AROUND 10 vacation"
mxr search "body:\"house of cards\"" --mode hybrid --explain
mxr search "is:owed-reply"
mxr search "has:calendar newer_than:30d"
mxr search "is:unread" --account work
```

Use `is:answered` for replies. It matches the IMAP `\Answered` flag and
replies in sent mail. mxr checks `In-Reply-To` first, then `References`.
For providers with native threads, such as Gmail, it uses message order
when neither header is available.

`is:owed-reply` and `is:owed` find messages in threads where the latest
inbound mail has no later reply from you. mxr excludes mailing lists and
senders you denied in the screener. A thread can have several matching
messages. The usual spam and trash filters still apply.
Use [`mxr owed --all`](/guides/forgotten-work/) to rank unanswered
threads, or `mxr owed` for the shorter You owe list on your desk.

```bash
mxr count 'is:owed-reply'
mxr search 'is:owed-reply newer_than:14d' --format json
```

Gmail-style operators are parsed by the `mail-query` crate, then executed
against mxr's local index. The important practical consequence: syntax
parity is separate from storage parity. For example, Gmail's color-star
operators parse, but mxr currently stores starred as a boolean, so
`has:yellow-star` and `has:purple-question` both mean "starred" locally.
`+word` matches the word exactly, case-insensitively, and never its
inflections: `+running` finds "running" but not "run" or "runs". Plain words
already behave this way, because the text fields are not stemmed, so `+word`
only matters once a stemmed field exists. Rules use the same whole-word
meaning for `+word`; see [Rules](/guides/rules/#word-matching).

The same gap applies to address operators, and it bites harder because the
query still parses and simply returns nothing: `from:`, `to:`, `cc:`, `bcc:`
and `deliveredto:` are indexed as whole addresses, so `from:alice` and
`from:github.com` match nothing where Gmail would match on the local part or
the domain. Pass the whole address (`from:alice@example.com`).

`rfc822msgid:` matches exact RFC 5322 Message-IDs after trimming ASCII header
whitespace, stripping surrounding `<` and `>`, and lowercasing ASCII characters:

```bash
mxr search 'rfc822msgid:abc123@example.com'
```

Messages whose `Date` header is more than 24 hours ahead of ingest time clamp
their persisted `messages.sort_date` to `0`, so future-dated spam sorts to the
bottom of store-backed newest-first lists instead of pinning to the top.

## Search modes

The default `lexical` mode searches the local text index. With semantic
search enabled, `semantic` ranks by meaning and `hybrid` combines that
ranking with text matches. If semantic search cannot run or finds no
candidates, mxr can fall back to text matches. Use `--explain` to check
which mode ran. Embeddings stay local. Scanned PDFs are included when
[Poppler and Tesseract](/guides/semantic-search/#scanned-pdfs-need-poppler-and-tesseract)
are installed.

```bash
mxr search 'release checklist' --mode hybrid --explain --format json
```

## Account-scoped search

```bash
mxr search "from:notifications@github.com is:unread" --account work --format json
mxr search "subject:invoice newer_than:30d" --account billing@example.com --format ids
mxr count "has:calendar" --account personal
```

What you get: search and count results limited to the selected account.

By default, `mxr search` searches all enabled accounts. Add
`--account <selector>` when you want one account only.

Selectors accept account key, email address, account id, or an
unambiguous display name. Unknown or ambiguous selectors fail before the
search runs.

Without `--limit` or `--sort`, `mxr search` uses the `[search]` settings in your config: `max_results` is the page size and `default_sort` the order. Explicit flags win. The daemon reads these settings at startup, so run `mxr restart` after changing them.

Account filtering happens before pagination and applies to lexical,
hybrid, and semantic modes. That means `--limit 50 --account work`
returns up to 50 work-account hits, not "50 global hits, then filter to
work".

```bash
mxr search "from:notifications@github.com is:unread" --account work --limit 50 --format json
```

## Dedicated search page

The TUI has two distinct search tools:

- `/` from Mailbox opens Search and hits the full local index
- `Ctrl-f` from Mailbox filters only the current mailbox view

The Search page gives you:

- Query input
- Result list
- Preview pane
- Lexical / hybrid / semantic modes
- Normal open flow into mailbox/thread interaction once a result is previewed

## Useful combinations

- Use `mxr search ... --format ids | xargs ...` for shell pipelines.
- Add `--account <selector>` to keep a query, saved-search run, export, or mutation inside one account.
- Save high-value searches in the TUI sidebar for recurring workflows.
- Use `mxr count QUERY` for quick status-bar or script integration.
- Use `mxr export --search QUERY --format mbox` to archive matching threads.
  With `--format json`, one matching thread produces an object. Multiple threads
  produce an array of objects. No matches produce `[]`.
- Use `--explain` when debugging hybrid/semantic fallback or dense contribution.

## Fielded hybrid behavior

Examples:

```bash
mxr search "body:\"house of cards\"" --mode hybrid --explain
mxr search "subject:house of cards" --mode hybrid --explain
mxr search "filename:house of cards" --mode hybrid --explain
```

Current intent:

- lexical side stays literal and field-aware
- dense side respects chunk source kinds
- `body:` searches body chunks
- `subject:` searches header chunks
- `filename:` searches attachment-origin chunks

Literal lexical matches should usually remain stronger than merely related semantic matches.

## When search is fresh

- lexical search is fresh right after the sync batch commits
- hybrid search can use lexical results immediately, even if semantic retrieval is disabled
- semantic-only readiness depends on the active profile being built

Check semantic readiness with:

```bash
mxr semantic status
mxr doctor --semantic-status
```

## When the index is unavailable

If the search index is down (the daemon's index worker has stopped, or the index is being rebuilt), `mxr search`, the TUI and the web app still answer plain words, `subject:` and `from:` from your local database. They say so:

```text
Search is limited while the index is unavailable: subject, sender and preview only. Restart the daemon or run `mxr doctor --reindex`.
```

On the command line the line goes to stderr, so piped results are unchanged, and `--format json` adds a `degraded` field. Limited results are newest first and do not look inside message bodies. Words match the subject, the sender's name and the preview; `from:` matches the whole address; `in:anywhere` still works and includes Trash and Spam.

A query that uses anything else (`is:`, `has:`, `label:`, dates, `to:`, `OR`, `-term`) is refused with the same message, naming the part that cannot run, instead of returning a looser answer. Counts, grouping and `--search` selections for archive, label and other changes are refused too. Restart the daemon (`mxr restart`) and full search comes back.

## TUI flow

1. Press `/` in Mailbox to jump into Search.
2. Start typing. The Search page runs live after a short debounce.
3. Press `Enter` to run immediately when you do not want to wait for debounce.
4. Use `Tab` to change lexical / hybrid / semantic mode while editing, or to switch results and preview when not editing.
5. Use `j` / `k` to move the result cursor.
6. Use `Enter`, `o`, or `l` to open the selected result in preview.
7. Use `Esc` to move preview -> results -> mailbox.

Search is full-corpus by design. It searches beyond the currently loaded mailbox slice.

## Saved searches

Save a query to reuse it in the sidebar, command palette or CLI.

```bash
mxr saved add urgent "label:inbox is:unread from:boss@example.com"
mxr saved list
mxr saved run urgent
```

## Page through results

```bash
mxr search 'subject:receipt' --limit 10 --format json \
  | jq '.results[].subject, .paging.next_offset'
```

The last line is `.paging.next_offset`. If it is `null`, you have reached
the end. Otherwise pass that number as `--offset` and keep the same
query, account, limit and sort order. Each page reflects the
mailbox when the command runs. `--format ids` also prints just one page.

## Preview every match

```bash
mxr archive --search 'label:receipts older_than:30d' --all --dry-run --format json
```

Check `selected_messages`, `selected_threads` and the account counts.
The sample shows up to 20 messages. The [bulk action recipe](/guides/recipes/#act-on-every-match-of-a-search)
shows how to use the preview token to archive exactly those matches.
You cannot undo an `--all` job.

## In real life

Group unread mail by sender or list the subjects you want to discuss in a meeting.

```bash
mxr search 'is:unread label:inbox newer_than:1d' --group-by from --format json
mxr search 'from:sarah@example.com newer_than:7d' --format json | jq -r '.results[].subject'
```

Find an attachment, a shared link or a recent meeting invite.

```bash
mxr search 'has:attachment filename:pricing.pdf older_than:90d'
mxr search 'from:alice@example.com has:link newer_than:14d'
mxr search 'has:calendar newer_than:30d' --format ids | xargs -I{} mxr invite show {}
```

## Agent prompts that work

```text
"Find every email mentioning 'launch checklist' since last Monday and
summarise what's still open. Use `mxr search 'launch checklist
newer_than:7d' --format json` and `mxr summarize` for any thread with
4+ messages."
```

```text
"What did Bob email me about pricing in Q1? Use hybrid search and
`--explain` so I can see why each result matched: `mxr search
'from:bob@example.com pricing after:2026-01-01 before:2026-04-01' --mode hybrid
--explain`."
```

## See also

- [Labels and saved searches](/guides/labels-and-saved-searches/)
- [Semantic search](/guides/semantic-search/)
- [Records](/guides/records/): the answer box over records
- [Recipes — fzf / jq](/guides/recipes/)
- [CLI — `mxr search`](/reference/cli/search/)

## Search results in the web app

The results page is titled with your query and counts what its rows are
("4 conversations"). Words, Words and meaning, and Meaning sit under the box. Show, Sort,
Account and the sender, list or category chips are behind **Filters** (`g f`).
The chips show a count only when the rows are messages, since the counts are
messages.

Highlight words in an email or on a page, then press `/` or select **Search**
beside the selection to search those words immediately. Multi-word selections
search as an exact phrase.

**Select all results** sits above the list before you select any row and
selects up to 1,000 conversations at a time (use **Select the next 1,000** for
larger sets). Bulk actions on 50 or more messages report progress in one toast
and then offer **Undo**. Saved search, category, and subscription lists query
full conversation threads in the daemon so rows stay complete across pages.

Sort starts at Usual order, which uses `default_sort` from your config. Picking
Closest match, Newest or Oldest overrides it; choosing Usual order again goes back to
the config. Page size comes from `max_results` in the same way.

## Gmail message search

On one synced Gmail account, the mxr CLI finished first in 499 of 500
searches against [gog](https://gogcli.sh/). Both clients found the same
set of ten message IDs in every round. At the median, gog took **5.9 times
as long**. The median time saved per pair was 301.4 ms.

| Client | What it returned | Median | 95th percentile |
| --- | --- | ---: | ---: |
| mxr CLI | Local message IDs | 62.7 ms | 172.4 ms |
| gog CLI | Gmail message IDs | 371.4 ms | 692.8 ms |
| mxr MCP | Message details including IDs | 55.3 ms | 202.4 ms |

We ran five queries 100 times each on an Apple M3 Max with mxr v0.6.306
and gog v0.34.1 on 13 December 2026. The account held over 100,000
messages. We rotated the order of the clients. Each CLI run started a
new process. The MCP sessions stayed open.

We used `mxr search` with `--limit 10 --sort date --format ids` and
`gog api call` with Gmail’s [messages.list](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.messages/list),
requesting only IDs. After timing each search, we mapped mxr’s local
IDs to Gmail IDs and compared the first page. We also checked
`mxr_search` over MCP. Its IDs matched the other two clients in all
500 rounds. We did not compare result order or later pages.

mxr used a warm local index and a running daemon. gog fetched results
over the network. These numbers measure search after sync. They exclude
initial sync, indexing and the time it takes new mail to reach the local
index. Network conditions, queries and hardware affect the results.

## Gmail thread search

Gmail MCP’s [search_threads](https://developers.google.com/workspace/gmail/api/reference/mcp/tools_list/search_threads)
returns conversations. A conversation can contain several messages, so
we compared it with Gmail’s [threads.list](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.threads/list)
through gog. Both clients queried Gmail over the network.

| Client | What it returned | Median | 95th percentile |
| --- | --- | ---: | ---: |
| Gmail MCP | Thread IDs | 315.9 ms | 795.6 ms |
| gog CLI | Thread IDs | 402.7 ms | 902.1 ms |

Both clients returned the same ten thread IDs in all 357 completed
rounds. Gmail MCP used `THREAD_VIEW_IDS_ONLY` and finished first 296 times.
Google returned HTTP 429 on 17 attempts. The daily quota ran out before
we could finish the other 143 rounds or measure new MCP sessions.
The table excludes failed attempts and retry delays.

The [benchmark totals](https://github.com/planetaryescape/mxr/blob/main/docs/research/gmail-search-2026-12-13.json)
omit private queries, addresses and IDs.

## Local search timing

```sh
mxr search 'from:notifications@github.com subject:failed' --format json
```

This query returned two messages in **6.45 ms at the median** and
**12.13 ms at the 95th percentile**. We timed 155 runs of the Linux
`v0.6.305` CLI on an AMD Ryzen 5 3600. The local index held 200,000
synthetic messages in two accounts.

We checked the indexed count with `mxr count 'in:anywhere after:1990-01-01' --quiet`,
then ran the query twice to warm the cache. Each timed run started a new
CLI process against the running daemon and read its JSON output.
The timing excludes sync, indexing and `jq`. Cold starts, other queries
and different hardware can give different results.

[Inspect the measurements and the separate ID benchmark](https://github.com/planetaryescape/mxr/blob/main/docs/research/local-mail-search-2026-12-12.md#linux-release-06305).
