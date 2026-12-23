---
title: Why mxr
description: Use your existing email accounts from scripts, custom clients and agents.
---

Keep your address and provider. mxr syncs mail to your computer and gives
you a local API. A script, an agent and the app you build can search the
same mailbox without each implementing Gmail, Outlook, IMAP, JMAP, and POP3 sync.

For example, the [Raycast extension](/guides/raycast/) can copy a current
sign-in code. Its [command](https://github.com/planetaryescape/mxr/blob/main/clients/raycast/src/copy-code.ts)
asks the [HTTP bridge](/reference/bridge/) for recent codes. The daemon
handles the mail. Raycast handles the clipboard.

Synced messages and locally cached content can be read from this machine.
The initial sync takes time. Sync, sending, provider-backed changes, uncached
attachments, remote articles, and configured model endpoints may use the
network. The demo uses isolated synthetic mail.

After [installing mxr](/getting-started/install/), try it with synthetic mail:

```bash
mxr demo --messages 2000 --no-tui
mxr subscriptions --rank --format json
mxr demo stop
```

The result is a limited candidate set. By default the query returns up to
200 candidates; `--rank` sorts those results using the current READ flags.
`opened_count` is the number currently marked READ, not a count of tracked
opens.

## Five modes put mail into your day

On top of that store, mxr treats email as five jobs: conversations with
people, things to do, updates to glance at, reading you chose, and records
to keep. Each job has its own view: Messages, Todos, Notices, Newsletters and Records.
Now brings together the work that needs you. Inspect placement with
`mxr why MESSAGE_ID`; [Email is five apps at once](/guides/email-modes/)
explains membership, sorting and personal categories.

Choose mxr when you want:

- synced mail in SQLite on your machine
- Gmail, Outlook, IMAP, JMAP, and POP3 receive paths, plus Gmail, Outlook, JMAP, or SMTP send paths
- Gmail-style local search over stored mail
- a desk of what needs you, with newsletters and notifications kept off it
- dry-runnable batch mutations
- structured CLI output for shell scripts and agents
- a TUI, browser UI, and HTTP bridge on the same daemon contract

Check the surfaces in your checkout:

```bash
mxr --help
mxr status --format json
mxr web --print-url
```

What you get: the command surface, daemon health, and active local web
URL.

## Non-goals

The [Mac app](/guides/desktop-app/) bundles the mail engine and opens the
same interface as `mxr web`. You can also [pair a remote mailbox](/guides/remote-mailbox/)
or use [Raycast](/guides/raycast/) for keyboard access. You run the mail service yourself.

Use something else when:

- You want a hosted connector layer more than a local mail runtime.
- You mainly want a terminal UI and do not care about a broad CLI or daemon.
- You need a production backend email API, not a local user-facing workflow tool.
- You need a hosted MCP endpoint or managed OAuth connector. mxr's MCP server is local stdio and uses your local daemon.

## Provider capability matrix

| Adapter | Sync | Send | Labels / folders | Mutations | Notes |
|---|---|---|---|---|---|
| Gmail | yes | yes | labels | yes | Direct Gmail API adapter. |
| IMAP | yes | no | folders | yes | Usually paired with SMTP. |
| SMTP | no | yes | no | no | Send-only adapter. |
| Outlook Personal | yes | yes | folders/categories | yes | Microsoft consumer accounts. |
| Outlook Work | yes | yes | folders/categories | yes | Microsoft 365 work/school accounts. |
| JMAP | yes | yes | mailboxes/keywords | yes | RFC 8620/8621 sync and send. |
| POP3 | yes | no | inbox | delete on quit | RFC 1939/2595 `UIDL` sync; pair with SMTP to send. |
| Fake | yes | yes | fixture labels | yes | Tests and `mxr demo`. |

Verify provider setup:

```bash
mxr accounts --format json
mxr sync --status --format json
```

What you get: configured accounts and the latest sync state per account.

## Interface capability matrix

| Interface | Status | Best for | Notes |
|---|---|---|---|
| [Mac app](/guides/desktop-app/) | available | desktop mail and quick compose | bundled engine, automatic updates |
| [iOS app](/guides/ios-app/) | available | mobile reading, triage, share-to-compose | connects to `mxr serve`, offline SQLite cache, APNs push |
| [Web app](/guides/web-app/) | available | browser access | `mxr web` |
| [Raycast](/guides/raycast/) | available | search, triage and sync | uses the local bridge |
| CLI | available | scripting, batch work, agents | broadest current shell surface |
| TUI | available | daily reading and triage | mailbox-focused interface |
| Daemon socket | available | custom clients | JSON over Unix socket |
| HTTP bridge | available | local web/custom clients | loopback bearer-token bridge |
| Agent skill | available | coding-agent workflows | documents CLI patterns |
| MCP server | available | MCP-native agents | `mxr mcp serve`, stdio, daemon profile gates |

Start with the demo when you are evaluating fit:

```bash
mxr demo --messages 2000 --no-tui
mxr search "has:attachment" --format json
mxr demo stop
```

The search returns sample messages with attachments. The last command restores your normal profile.

## See also

- [Quick start](/getting-started/quick-start/)
- [Email is five apps at once](/guides/email-modes/)
- [Automation contract](/guides/automation-contract/)
- [For agents](/guides/for-agents/)
- [MCP server](/reference/mcp/)
- [Desktop app](/guides/desktop-app/)
- [iOS app](/guides/ios-app/)
- [Raycast](/guides/raycast/)
- [Architecture](/guides/architecture/)
