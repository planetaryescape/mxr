---
title: Review later evidence
description: Review quoted email evidence before completing a task or changing its due date.
---

Review the source before accepting a task change. When a later email appears to finish a to-do or change its deadline, mxr shows the exact source and a short quote as an offer. The task stays unchanged until you review and accept it. You can dismiss the offer or undo an accepted change while its saved task snapshot is still current.

An RSVP can complete without review when mxr sees your answer. mxr checks
your attendee status on the invite or matches a calendar reply from Sent to
that invite, version and occurrence. A newer version that asks you to respond
can reopen an automatically detected RSVP. mxr uses the revised invite to
decide when to show the task again and whether to put it in catch-up.
If the calendar app keeps the answer outside your synced mail, tick off the
RSVP yourself.

Local rules catch clear completion confirmations on both incoming mail and your own sent replies in the same thread. Outbound checks read only your authored body text, ignore quoted history and inherited subjects, and strip a task's due phrase before matching the task object. Progress updates or future promises ("still working on it", "will send tomorrow") do not produce an offer, and a newer email stating the work has not been done supersedes an earlier pending offer.

Semantic matches and proposed replacement dates need the optional Commitments model on live-arrived mail (covering both automatic stored-asks tasks and manual tasks). Backfilled mail uses local rules only. Commitments carries your mail history, so on a model off this machine it also needs `llm.allow_cloud_relationship_data = true`. Neither path completes or retimes a task automatically. Each match remains an offer for you to review. Model checks run in small background batches, so offers can appear after sync finishes. Pending checks survive a daemon restart, and turning the model off pauses them until you enable it again.

## Review a quoted message

```bash
mxr todos --format json
mxr todos resolve TODO_ID SUGGESTION_ID preview
```

Use the `resolution.id` from the task's JSON as `SUGGESTION_ID`. Read the quoted sentence and open the source email before deciding. A completion offer proposes to tick off the task; a date offer proposes the new deadline and words from the later email.

## Accept or dismiss

```bash
# Preview the selected completion or date change without applying it.
mxr todos resolve TODO_ID SUGGESTION_ID accept --dry-run

# Apply only after reviewing the source and preview.
mxr todos resolve TODO_ID SUGGESTION_ID accept

# Keep the task unchanged and dismiss this offer.
mxr todos resolve TODO_ID SUGGESTION_ID dismiss
```

Accept updates only the named task. Dismissal leaves its fields alone and retains the decision so the same evidence does not keep returning.

## Use the Todos screen

```bash
mxr
```

Open Todos with `g x`, select the row marked **Looks resolved**, and press `,` to preview it (`,` corrects what mxr read, and a waiting resolution comes first). While the preview is open, press `o` to open that exact source email. In the preview, Enter accepts, `x` dismisses, and Esc cancels. After an accepted change, `u` undoes it if the task has not changed since acceptance.

## Review it on the web

```bash
mxr web
```

In Todos, use **Source email** to inspect the cited message, then **Review** to see the proposed change. Choose **Accept and complete** or **Accept new date**, or dismiss the offer. If you have made no other changes since accepting the offer, press `u` within 60 seconds to undo it. You can also use **Undo** on the accepted row while the task still matches the saved snapshot. The row action works after a reload.

## Use the MCP tool

```bash
mxr todos --format json
```

Call `mxr_todo_resolve` with the task and suggestion IDs. `action` is `accept`, `dismiss` or `undo`; omit `confirm` or set it to `false` to request that action's preview, and set `confirm` to `true` only after reviewing it. The [`MCP reference`](/reference/mcp/#todo-resolution) lists the tool alongside the other Todos calls.

## When an offer has not appeared

```bash
mxr llm status --format json
mxr todos why TODO_ID --format json
```

Check that the task is still open and that the later email concerns the same
task. A verbatim quote from authored text must support the proposed completion
or replacement date. Receiving another email or sending a reply in the same
thread is not enough on its own. Outbound replies match only open tasks on the
same thread and ignore inherited thread subjects.

Clear completion rules work without a model. Semantic matches and new
dates need an enabled, configured Commitments model on live-arrived mail, plus
`llm.allow_cloud_relationship_data = true` when that model is off this
machine. Backfilled mail uses local rules only. Model checks share a
background batch limit of four checks and an eight-second deadline, so a
finished sync does not mean every candidate was checked. A provider's
empty-response fallback can retry within a check; the limit is not four HTTP
requests across all model features.

Failed checks retry with increasing delays, up to five attempts for unchanged
input. Turning off the model pauses pending work. Pending checks and attempt
history survive restarts and [backups](/guides/backup-recovery/); a restored
workspace keeps model work paused until you activate recovery and reconfigure
its processors. You can always complete or edit the task yourself.

## When a review becomes stale

```bash
mxr todos --format json
mxr todos resolve TODO_ID CURRENT_SUGGESTION_ID preview
```

Refresh the task and use its current `resolution.id`. Preview, acceptance and
Undo check that the task still matches the saved offer or accepted state. If
you edited the task in another client, an older offer cannot overwrite that
edit. The cited email and quote must also remain available. If no current
offer appears, inspect the source and complete or edit the task yourself.

## See also

- [Act on to-dos](/guides/todos/)
- [Todos commands](/reference/cli/todos/)
- [MCP reference](/reference/mcp/#todo-resolution)
