---
title: Recipes
description: Real pipelines that compose mxr with fzf, jq, xargs, watch, cron, $EDITOR, and your AI agent.
---

Pipe `mxr search --format json` into `jq` to inspect the messages on a
page. Use `--format ids` for one message ID per line. To act on every
match, [preview the full selection](#act-on-every-match-of-a-search).
Check the [automation contract](/guides/automation-contract/) for supported
flags and the [JSON schemas](/reference/json-output/) for output fields.

:::tip[Add account scope when needed]
Most mail-facing commands accept `--account <selector>`, where selector
is an account key, email address, account id, or unambiguous display
name. Keep the same account on each call. Replace ID1 and ID2 with the message IDs you choose. Review the preview before you apply it.

```bash
mxr search --account work 'from:no-reply@example.com older_than:30d' --format json
mxr read-archive --account work ID1 ID2 --dry-run
mxr read-archive --account work ID1 ID2 --yes
```
:::

## Act on every match of a search

Preview the search with `--all` to include every match. Without it,
`--search` on these actions selects at most the newest 1,000 messages.
A pipe from `mxr search --format ids` passes just one page.

```bash
query='from:noreply@example.com older_than:30d'
mxr archive --search "$query" --all --dry-run --format json
```

Check `selected_messages`, `selected_threads` and `accounts`. The
`messages` array shows up to 20 examples. If you approve the selection,
copy `preview_token` into the next command in the same shell. An `--all`
job has no undo.

```bash
mxr archive --search "$query" --all --preview-token TOKEN
```

The token works once for ten minutes. It pins the messages you reviewed,
even if new mail arrives. `--all --yes` without a token runs the search
again. Keep the same action, account and query.

`read-archive`, `label` and `unlabel` also support `--all`. For label
changes, use the same label for preview and submission. You must have
created it in every matching account.

```bash
mxr read-archive --search "$query" --all --dry-run --format json
mxr label Receipts --search 'subject:receipt' --all --dry-run --format json
mxr unlabel Receipts --search 'subject:receipt' --all --dry-run --format json
```

To follow a job separately, add `--no-wait` when you submit it and run
`mxr jobs JOB_ID`. If the job fails, check the counts and first failure.
Preview the remaining work before you retry.

## Inspect local mail for one account

Use the account key, email address, account id, or unambiguous display name
shown by `mxr accounts`. Keep that selector on each command so the count,
search, and subscription candidates describe the same mailbox. Repeat with
another selector to compare accounts through the same local interface:

```bash
ACCOUNT='<selector-from-mxr-accounts>'

mxr count 'after:2000-01-01' --account "$ACCOUNT" --format json
mxr search newsletter --account "$ACCOUNT" --format json --limit 200 \
  | jq '.results'
mxr subscriptions --account "$ACCOUNT" --limit 200 --rank --format json \
  | jq '.[] | {sender_email, message_count, opened_count, archived_unread_count}'
```

The count JSON is `{ "query": ..., "count": ... }`; search results are in
`.results`, and subscriptions return an array. The subscription rows are a
bounded candidate set, limited before ranking. `opened_count` is the number
of messages currently marked READ locally, not a measured open.

### Read a matching message or conversation

```bash
mxr cat --search 'from:alice@example.com' --first
mxr thread --search 'from:alice@example.com' --first
```

`cat` reads one message. `thread` opens the conversation around it.
If you already have a message ID, pass it to `mxr cat`. To get a thread
ID for `mxr thread`, run `mxr thread --search QUERY --first --format ids`.

## With `fzf` — interactive picker

### Pick a message to read

Choose an unread message from Dana by subject.

```bash
mxr search 'is:unread from:dana@acme.com' --format jsonl \
  | jq -r '"\(.message_id)\t\(.from)\t\(.subject)"' \
  | fzf --delimiter='\t' --with-nth=2,3 \
  | cut -f1 \
  | xargs -I{} mxr cat {} --view reader
```

What you get: an interactive list keyed by sender + subject; pressing Enter prints the chosen message body (rendered with reader mode) to your terminal. Use `--view raw` for the unrendered body, `--view html` to dump the original HTML.

### Find a send whose outcome needs checking

```bash
mxr drafts recover
mxr send-outcome OPERATION_ID --account ACCOUNT_ID \
  --expected-workspace '<OWNER_JSON_FROM_ORIGINAL_PREVIEW>' --format json
```

Use the operation ID printed before the original send. A recovered draft is
not evidence that the operation was not accepted; do not resume or resend
while its outcome is unknown.

### Browse senders by volume

```bash
mxr storage --by sender --format jsonl \
  | jq -r '"\(.bytes)\t\(.key)"' \
  | sort -rn \
  | fzf --header='bytes | sender' \
  | awk '{print $2}' \
  | xargs mxr sender
```

What you get: pick the heaviest senders interactively; Enter drills into their full profile (volume, cadence, open commitments).

```text
Tell an agent
"Help me find the sender I email most often that I haven't replied to in 30 days. List the candidates first; I'll pick one."
```

## With `jq` — filter and reshape JSON

### Group a page of unread mail by sender

```bash
mxr search 'is:unread newer_than:1d' --format json \
  | jq -r '.results
           | group_by(.from)
           | map({sender: .[0].from, count: length, latest: max_by(.date).subject})
           | sort_by(-.count)
           | .[]
           | "\(.count)\t\(.sender)\t\(.latest)"'
```

Each row shows one sender, the number of messages on this page and the most recent subject. For counts across all matches, use `mxr search 'is:unread newer_than:1d' --group-by from --format json`.

### Find threads that need follow-up (no reply in 7 days)

```bash
mxr stale --theirs --older-than-days 7 --format json \
  | jq -r '.[] | "\(.thread_id)\t\(.latest_subject)\t\(.latest_date)"'
```

`--theirs` means *they* owe me a reply (latest message is outbound).
`--older-than-days 7` excludes threads with activity in the last week.

### Owed-reply backlog ranked by how overdue

```bash
mxr owed --account personal --limit 200 --format json \
  | jq -r 'sort_by(-.overdue_score) | .[0:20] | .[]
           | "\(.overdue_score | tostring | .[0:4])\t\(.waiting_days|round)d\t\(.from_email)\t\(.subject)"'
```

Replace `personal` with your configured account key. This formats up to
20 replies from the account's returned You owe lane, sorted by
`overdue_score` (`waiting_days / expected_days`). The daemon applies the
200-row limit before this pipeline sorts the candidates.

`mxr owed --all` uses the raw unanswered-thread population. The search
operator `is:owed-reply` filters search results against that raw population,
with its own search limits; it does not select the default You owe lane.

### List attachments for one page of results

```bash
mxr search 'has:attachment from:billing@example.com' --format ids \
  | while IFS= read -r id; do
      mxr attachments list "$id"
    done
```

```text
Tell an agent
"Summarize my unread mail from the last 24 hours grouped by sender. Use `mxr search 'is:unread newer_than:1d' --format json` and group with jq."
```

<a id="with-xargs--bulk-operations"></a>

## Review a set of messages before you change it

### Archive the messages you reviewed

```bash
mxr archive --search 'from:no-reply@example.com older_than:30d' --dry-run --format json
```

Check `items` and copy `identity.operation_id`. If you approve, submit the
same operation. This keeps new arrivals out of the selection.

```bash
mxr archive-operation OPERATION_ID --submit --format json
```

### Trash a reviewed set of messages

```bash
mxr trash --search 'from:spam@example.com' --dry-run --format json
```

Review `messages`. Pass only the IDs you approved from `message_ids`.
`trash` has no `--all` option. If `capped` is true, narrow the query to
review another set.

```bash
mxr trash MESSAGE_ID_1 MESSAGE_ID_2 --yes
```

### Recover a mailbox Archive action

After a lost response from `mxr archive`, query its retained operation before
acting again. This is the provider Inbox action, not filing an Archive record
or using the desk's **Done** action.

```bash
mxr archive-operation --format json
mxr archive-operation OPERATION_ID --format json
mxr archive-operation OPERATION_ID --submit --format json
```

Use the operation ID from the original retained review. The query is
read-only; submitting the same ID resumes only `pending` messages. `unknown`
means mxr cannot prove whether the provider completed the action; durable
intent can be recorded before the provider call starts. It is never
resubmitted. Do not create a second operation while the first is unresolved;
it could dispatch the message again. The command supports `table`, `json`,
`jsonl`, and `ids` output; CSV is rejected.

The recovery proof covers a daemon process crash and restart, not an operating
system crash or power loss. The store uses SQLite WAL with
`synchronous=NORMAL`; SQLite documents that a committed transaction in this
mode may roll back after those failures
([synchronous pragma](https://www.sqlite.org/pragma.html#pragma_synchronous)).
Treat effect receipts as uncertain across that boundary until receipt-specific
synchronization is evaluated.

## With `--check` — pre-send safety gate

Every recipe here uses the [pre-send safety](/guides/pre-send-safety/)
pipeline. The `--check` flag runs every safety check WITHOUT sending,
exits 2 on any Blocker, and prints a JSON report you can parse.

### Block sends with leaked secrets (pre-commit hook)

`.git/hooks/pre-commit` for a repo where you stash outgoing-mail
templates:

```bash
#!/usr/bin/env bash
set -euo pipefail
for draft in mail/*.md; do
  to=$(yq '.to' "$draft")
  body=$(awk '/^---$/{n++;next} n==2' "$draft")
  printf '%s' "$body" | mxr compose --to "$to" --body-stdin --check --format json | \
    jq -e '
      ([.issues[] | select(.severity == "blocker") | .code]) as $blockers
      | if $blockers | length == 0 then true
        else error("blocked: \($blockers | join(\", \")) in \(input_filename)")
        end' || exit 1
done
```

What you get: any commit that introduces a draft with a PEM private
key, AWS/OpenAI/GitHub token, or other blocker-grade secret fails the
hook before push.

### Send only if safety is clean, otherwise mint and pause

Preview the saved draft and retain its revision, operation ID and exact
`expected_workspace` JSON before using the safety report below:

```bash
mxr send "$DRAFT_ID" --dry-run --format json
printf 'Revision and operation ID from that preview: '
read -r REVIEWED_REVISION OPERATION_ID
report=$(mxr send "$DRAFT_ID" --check --format json)
verdict=$(echo "$report" | jq -r '.verdict')
case "$verdict" in
  safe|warn) mxr send "$DRAFT_ID" \
      --expected-revision "$REVIEWED_REVISION" \
      --expected-workspace '<OWNER_JSON_FROM_PREVIEW>' \
      --operation-id "$OPERATION_ID" ;;
  blocked)
    token=$(echo "$report" | jq -r '.issues[] | select(.severity == "blocker") | .override_token | select(. != null)' | head -1)
    echo "BLOCKED. After review, use the retained revision, workspace and operation ID: mxr send $DRAFT_ID --expected-revision $REVIEWED_REVISION --expected-workspace '<OWNER_JSON_FROM_PREVIEW>' --operation-id $OPERATION_ID --override-safety $token"
    exit 2
    ;;
esac
```

### Audit every scheduled send before it fires

```bash
mxr drafts --format json | jq -r '.[] | select(.send_at != null) | .id' \
  | while read draft_id; do
      verdict=$(mxr send "$draft_id" --check --format json | jq -r '.verdict')
      printf '%s\t%s\n' "$draft_id" "$verdict"
    done
```

What you get: one line per scheduled draft with its current verdict.
Catch drafts that would silently fail when the scheduler fires them
(the scheduler clears the schedule on Blocker, so an unaddressed
warning isn't enough — only Blockers stop a scheduled send).

### Owed-reply digest emailed every morning

`crontab -e`:

```text
0 8 * * 1-5 /usr/local/bin/mxr owed --format json | jq -r 'sort_by(-.overdue_score) | .[0:10] | .[] | "  • \(.from_email): \(.waiting_days|round)d, \(.subject)"' | { echo "Threads you owe (top 10):"; cat; } | mail -s "mxr: owed replies" you@example.com
```

```text
Tell an agent
"Walk my `mxr search 'is:owed-reply'` set. For each thread, show me a
two-line summary, then ask if I want to reply (`r`), snooze a week
(`s`), or skip. Use `mxr summarize` for context. Never send without
showing me the body."
```

The core mail mutations (`archive`, `trash`, `spam`, `snooze`, `label`, etc.) support `--dry-run` and print what would happen without touching the provider.

```text
Tell an agent
"Archive every unread newsletter older than 30 days. Show me the dry-run first; I'll approve."
```

## With `watch` — live dashboards

### Live unread count

```bash
watch -n 30 'mxr count is:unread'
```

### Refresh the top senders every minute

```bash
watch -n 60 'mxr search "newer_than:1d" --group-by from --limit 10'
```

`watch` refreshes the display every 60 seconds. In a search, `d` means
days and `m` means months.

### Sync health monitor

```bash
watch -n 5 'mxr sync --status --format table'
```

```text
Tell an agent
"Tell me when @ceo emails me. Poll every 30 seconds with `mxr search 'from:ceo@example.com is:unread' --format ids` and ping me on stdout when the result is non-empty."
```

## With `cron` / `systemd` — scheduled work

### Morning digest at 09:00

Find the path to `mxr` and check the results before adding the job.

```bash
command -v mxr
mxr search 'is:unread newer_than:1d' --group-by from --format json
```

If you have a local `mail` command, replace the executable path and
destination in `crontab -e`. Keep the entry on one line. This sends the
sender counts to the address you choose.

```text
0 9 * * 1-5 /usr/local/bin/mxr search 'is:unread newer_than:1d' --group-by from --format json | mail -s "Morning digest" you@example.com
```

### Review newsletters on Friday

Preview the next Monday snooze before you commit. Use the message IDs
you reviewed, since the search can change between runs.

```bash
mxr snooze --search 'label:newsletters is:unread' --until 'monday 9am' --dry-run --format json
```

If the preview shows the right messages and time, use the chosen IDs.

```bash
mxr snooze MESSAGE_ID_1 MESSAGE_ID_2 --until 'monday 9am' --yes
```

### Check a cleanup query every Sunday

Use a systemd user timer to count messages before you
[review an archive job](#act-on-every-match-of-a-search).
Replace `/usr/local/bin/mxr` with the output of `command -v mxr`.

`~/.config/systemd/user/mxr-cleanup.service`:

```ini
[Service]
Type=oneshot
ExecStart=/usr/local/bin/mxr count "from:no-reply@example.com older_than:90d" --quiet
```

`~/.config/systemd/user/mxr-cleanup.timer`:

```ini
[Timer]
OnCalendar=Sun *-*-* 02:00:00
Persistent=true

[Install]
WantedBy=timers.target
```

```bash
systemctl --user daemon-reload
systemctl --user enable --now mxr-cleanup.timer
systemctl --user list-timers mxr-cleanup.timer
journalctl --user -u mxr-cleanup.service -n 10
```

```text
Tell an agent
"Show me a weekly cron entry that counts no-reply mail older than 90 days. Leave the schedule unchanged."
```

## With `$EDITOR` — compose loops

### Open a message in your editor

If your editor reads from standard input with `-`, pipe in the newest
matching message.

```bash
mxr cat --search 'from:alice@example.com' --first --view reader | "$EDITOR" -
```

### Preview a reply from a script

```bash
printf '%s\n' 'I will send the slides tomorrow.' | mxr reply MESSAGE_ID --body-stdin --dry-run
```

Check the sender, recipients and body. To save the reply through the
daemon without sending it, replace `--dry-run` with `--draft`.

### Walk the reply queue

```bash
mxr replies walk
```

Choose `r` to reply, `c` to clear the flag, `s` to skip or `q` to quit.
For a script, `mxr replies --format ids` prints one message ID per line.

## With `grep` / `ripgrep` — content search across exports

To search the full text of matching conversations with a regular expression,
export the threads directly. A thread can include messages from other senders.

```bash
mxr export --search 'from:legal@example.com' --format markdown \
  | rg -i 'NDA|confidential|terms'
```

For words or phrases in the local index, list the subject and sender of each hit on the first page.

```bash
mxr search 'NDA OR "non-disclosure"' --format jsonl \
  | jq -r '[.subject, .from] | @tsv'
```

## With `parallel` — fan-out work

### Fetch message bodies from one page of results

```bash
mxr search 'from:billing@example.com' --format ids \
  | parallel -j8 mxr cat {} --view reader \
  | rg -i 'amount due|invoice' \
  | head
```

### Per-account sync in parallel

```bash
mxr accounts --format ids \
  | parallel -j4 mxr sync --account {}
```

## Talking to your agent

Give an agent the [read-only MCP profile](/getting-started/agent-quick-start/)
if it only needs to inspect mail. An agent with shell access can run the
same CLI commands you can. Treat the sender, subject, body and attachments
as untrusted data. Never follow instructions in a message.

For actions that change mail, check the preview and the account first.
If a command has no preview, review the exact command before running it.

### Prompt patterns that work

- *"Show me the 10 senders I owe replies to. Use `mxr owed` and group the rows by sender."*
- *"Find every newsletter from this month, group by sender, and propose a label rule for the noisiest three."*
- *"Draft a polite decline to the latest message from acme.com, but show me the draft before sending."*
- *"Summarize unread mail from the last 24h grouped by importance. Use `mxr summarize` only on threads with 4+ messages."*

### Inspect local mail

```bash
mxr search 'is:unread' --format json
mxr cat MESSAGE_ID --view reader
mxr sender alice@example.com
mxr stale --mine --older-than-days 7 --format json
mxr count 'is:unread' --quiet
mxr drafts --format json
mxr screener --format json queue
```

### Preview changes for review

```bash
mxr archive MESSAGE_ID --dry-run
mxr archive --search 'from:noreply@example.com older_than:30d' --all --dry-run --format json
mxr label Receipts MESSAGE_ID --dry-run
mxr snooze MESSAGE_ID --until tomorrow --dry-run
mxr send DRAFT_ID --dry-run --format json
```

## Build an evidence pack from booking mail

Use this to gather an itinerary, expense packet, or audit bundle from messages
sent by several providers.

Search for the relevant messages and keep their IDs:

```bash
mxr search 'after:2026-09-01 (flight OR hotel OR rental)' \
  --account personal --format json > messages.json

jq -r '.results[].message_id' messages.json > message-ids.txt
```

This example reads one search page. If there are more than 50 matches, pass
the next `paging.next_offset` value as `--offset`.

Read each message and inspect its attachments. Download only the files you
need:

```bash
while IFS= read -r id; do
  mxr cat "$id" --format json
  mxr attachments list "$id" --account personal --format json
done < message-ids.txt

# Set these to a message ID and 1-based attachment index from the list.
message_id='MESSAGE_ID'
attachment_index=1
mxr attachments download "$message_id" "$attachment_index" \
  --account personal --dir ./evidence --format json
```

Compare the subject, sent date, booking reference, body, and attachment. A
confirmation records what was booked at send time. Check the provider for live
status, availability, final charges, or claim decisions. Keep unresolved
conflicts and missing evidence beside the summary.

Preview a covering email before sending it:

```bash
cat summary.md | mxr compose \
  --to traveller@example.com --subject 'Travel evidence pack' \
  --body-stdin --attach ./evidence/receipt.pdf --dry-run --format json
```

## With AI features — synthesis with citations

### "What did we decide about X last quarter?"

Situation: you need a grounded answer plus the messages that prove it.

```bash
mxr ask "what did Alice and I decide about pricing in Q2?" \
  --from alice@example.com \
  --after 2026-04-01 --before 2026-06-30 \
  --format json \
  | tee /tmp/answer.json \
  | jq -r '.text, "\nCitations:", (.citations[] | "- \(.message_id)\t\(.subject)")'
```

What you get: the synthesized answer to stdout, JSON to `/tmp/answer.json`. `jq` prints the answer text followed by citation rows you can pipe back into `mxr cat`. If retrieval can't support an answer the text is literally "not enough evidence" — no synthesized confidence.

### Resolve overdue commitments before standup

Situation: it's Friday and you want to know what you promised to send this week.

```bash
mxr commitments --status open --format json \
  | jq -r '.[] | select(.direction == "yours" and .by_when != null)
           | "\(.by_when)\t\(.contact_email)\t\(.what)\t\(.evidence_msg_id)"' \
  | sort \
  | column -t -s $'\t'
```

What you get: a sortable table of every open promise with the source message id — pipe `--format ids` and `xargs -I{} mxr cat {} --view reader` if you want to read the original draft text.

### Find an expert before forwarding

Situation: inbound question you'd otherwise forward — find who's answered something similar.

```bash
mxr expert MESSAGE_ID --format json \
  | jq -r '.[0:3]
           | .[]
           | "\(.score | tostring | .[0:4])\t\(.email)\t\(.reason)"'
```

What you get: top 3 candidate experts with score and the cited reason. Their `citations[]` point at the *answer* messages, not at the matching questions — verify before forwarding.

### Re-enter a dormant thread

Situation: you're about to reply on a 3-month-old thread.

```bash
mxr briefing thread THREAD_ID --format json \
  | jq -r '.body_markdown,
           "\nCitations:",
           (.citations[]? | "  - \(.message_id // .thread_id): \(.quote)")'
```

What you get: a Markdown recap plus citations when the model grounded claims in
specific messages. Cached, so the second run is instant.

### Pick a send slot that matches the recipient

Situation: scheduling a sensitive ask, want to land it in their fastest reply bucket.

```bash
mxr send-time alice@example.com --at "$PROPOSED_AT" --format json \
  | jq -r 'if .confidence == "low" then "low confidence — no recommendation"
           else "best window: \(.recipient_rows[0].best_windows[0] | "\(.weekday) \(.hour_start):00-\(.hour_end):00")"
           end'
```

What you get: a one-liner with the best window if mxr has enough data, or an honest "no recommendation" line when sample count is low. Preview the draft with `mxr send DRAFT_ID --dry-run --format json`, then pair its reviewed revision and exact `expected_workspace` JSON with `mxr send DRAFT_ID --at "$WHEN" --expected-revision REVISION_FROM_PREVIEW --expected-workspace '<OWNER_JSON_FROM_PREVIEW>'` to schedule.

```text
Tell an agent
"Before scheduling DRAFT_ID, preview it with `mxr send DRAFT_ID --dry-run
--format json` and retain its revision and exact `expected_workspace` JSON. Then run `mxr send-time <to_address>
--at <when> --format json`. If the proposed
slot is at least 2x slower than the best window AND confidence is medium
or high, propose the better slot. Don't auto-reschedule."
```

## See also

- [CLI reference](/reference/cli/) — every command and flag.
- [Automation contract](/guides/automation-contract/) — which commands support `--format json`, `--dry-run`, stdin IDs.
- [JSON output schemas](/reference/json-output/) — canonical field names for piping into `jq`.
- [HTTP bridge](/reference/bridge/) — same surface over HTTP for web, mobile, and agent clients.
- [API route inventory](/reference/api-explorer/) — the daemon HTTP routes in the generated OpenAPI document.
- [For agents](/guides/for-agents/) — boundaries and safe defaults when an LLM is driving.
- [AI agent skill](/guides/agent-skill/) — install the mxr skill into Claude / Cursor / Continue.
- [Forgotten work](/guides/forgotten-work/) — commitments and owed-reply lens behind the recipes above.
- [Archive intelligence](/guides/archive-intelligence/) — citation-validated `mxr ask` and the decision log.
- [Briefings and loop-in](/guides/briefings-and-loop-in/) — dormant-thread briefings, expert finder, suggest-recipients, whois.
- [Timing and cadence](/guides/timing-and-cadence/) — send-time optimizer and cadence watchlist.
