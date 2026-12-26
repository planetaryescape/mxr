---
title: Sender view
description: See how much mail you and one person exchange, how fast you reply, and what still waits for your answer.
---

Other email clients reason over messages. mxr also reasons over **people**. The sender view answers questions like:

- Who emails me most?
- Who do I reply to fastest?
- Which senders have I left hanging?
- Did this person ask me anything I haven't responded to?

These questions are cheap when your archive is on disk and indexed. They're impossible when your archive is behind a third-party API and a per-call quota.

## CLI

```bash
mxr sender alice@example.com
```

Prints a profile:

- **list-sender**: the mailing list, when the address is one
- **volume**: how many messages came in and went out
- **replied**: how many times you replied
- **cadence**: the median time you take to reply, in days
- **last in** and **last out**: when the latest message came in and went out
- **open**: how many conversations wait for your answer
- **question**: the subject of a question you have not answered, and how many days it has waited
- **replies**: how many of your replies took less than a minute, less than an hour, and so on
- **weeks**: a small chart of the messages each week

mxr leaves out a line when it has nothing to show for it.

```bash
mxr sender alice@example.com --format json | jq .
```

## Web app

In the web app, click **Sender** while reading a message. A panel beside the email shows:

- A short summary and the topics you talk about, when mxr has built them
- **Promises** you or they made that are still open. **Done** closes one, and you can undo it.
- **Your mail with them**: emails each way, conversations you have not answered, how fast you usually reply, the first and last emails, attachments and the space they use
- **Other emails**: recent emails with this person, without the one you are reading. Select one to open it.

## Common workflows

### Find people I owe replies to

```bash
mxr stale --mine --older-than-days 7 --format json \
  | jq -r '.threads[] | "\(.days_stale)\t\(.subject)"' \
  | head
```

Then run `mxr sender <email>` on each to confirm before triaging.

### Pick the "biggest" senders interactively

```bash
mxr storage --by sender --format jsonl \
  | jq -r '"\(.size_bytes)\t\(.label // .key)"' \
  | sort -rn \
  | fzf --header='bytes | sender' \
  | awk '{print $2}' \
  | xargs mxr sender
```

`storage` ranks senders by data weight; `sender` opens their profile.

### Daily standup: who emailed me overnight?

```bash
mxr search 'newer_than:1d' --format json \
  | jq -r '.results
           | group_by(.from)
           | map({sender: .[0].from, count: length, latest: max_by(.date).subject})
           | sort_by(-.count) | .[]
           | "\(.count)\t\(.sender)\t\(.latest)"'
```

## TUI

In the terminal app, press `p` on a message to open the sender profile. It has three tabs:

- `1` **Overview**: volume, reply time and open conversations
- `2` **Relationship**: the summary and topics, when mxr has built them
- `3` **Messages**: recent emails with this person. Use `j` and `k` to move, and `Enter` or `o` to open the conversation.

## Why this matters for agents

A sender profile is the most useful single context an LLM can have when drafting a reply or evaluating a triage candidate:

```bash
mxr sender alice@example.com --format json \
  | claude -p "Based on cadence and recent threads, draft a friendly nudge if she's overdue."
```

The agent gets relationship _shape_ as JSON, without needing to read every email.

## Relationship-aware drafting

Draft assist can use sender profile data as weak background context. It helps match cadence and tone, but it is not treated as truth over the current thread. The prompt explicitly tells the model that current message content and your instruction win, and that anything not listed as a known topic is unknown.

Generated drafts return humanizer and voice-match metadata so clients can warn when a reply sounds robotic or drifts away from the known relationship style.

## See also

- [Triage flow](/guides/triage-flow/) — sender view in the broader triage loop
- [Automated follow-ups](/guides/automated-followups/) — `mxr remind` and reply-later for what sender view surfaces
- [CLI: sender](/reference/cli/sender/) — every flag
