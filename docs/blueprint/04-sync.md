# mxr — Sync Engine

## Overview

The sync engine orchestrates data flow between providers and local core-mail state. It runs inside the daemon as a continuous background process.

Immediate sync guarantee:

- envelope + body are written to SQLite during sync
- Tantivy is updated during the same batch and committed before sync completes
- label associations, label counts, threading, and cursor maintenance happen in the same flow

Semantic chunk prep is intentionally **not** part of `mxr-sync` itself. The daemon performs that as a post-sync platform step using the message ids that sync upserted.

## Sync lifecycle

### Initial sync (first time an account is added)

1. Authenticate with provider
2. Fetch all labels/folders → upsert into `labels` table
3. Fetch messages in batches (newest first, paginated)
   - Gmail: `messages.list` with `maxResults=100`, paging through all messages
   - Generic IMAP: pages of at most 500 messages, INBOX first and then the other folders in LIST order, each folder from its highest UID downward. Between pages the cursor is a `"v":"2"` envelope recording, per folder, the UIDVALIDITY, the frozen `UIDNEXT` at the folder's start and the highest UID not yet fetched; a finished folder becomes a normal per-folder delta cursor with `uid_next` at the frozen value, so mail that arrived during the backfill is fetched by the first delta sync. An older binary cannot decode `"v":"2"` and does a full resync rather than treating a half-finished cursor as complete. A UIDVALIDITY change restarts only that folder
   - Store each batch of envelopes + bodies in SQLite
   - Populate label associations
   - Index each batch in Tantivy with body text
   - Commit the lexical batch
   - Parse `List-Unsubscribe` header and store on envelope
4. Recalculate label counts
5. Rethread accounts that do not have stable native thread ids
6. Store the initial sync cursor (Gmail: latest `historyId`)
7. Log sync completion in `sync_log`

After the daemon receives the sync outcome, it ingests semantic chunks for the newly upserted messages. If semantic retrieval is disabled, that ingest stops after chunk persistence.

Initial sync for a large mailbox (10k+ messages) may take several minutes. The daemon should:
- Sync in batches, committing each batch to SQLite (no single giant transaction)
- Make lexical search and reads available as batches arrive
- Show sync progress via the IPC protocol (TUI displays a progress indicator)

### Delta sync (subsequent syncs)

1. Read stored sync cursor for account
2. Call provider's `sync_messages(cursor)` → get `SyncBatch`
   - Gmail: `history.list` with `startHistoryId` → returns only changes since last sync
   - This is what makes Gmail sync fast: typically a handful of API calls even for active inboxes
3. Apply `SyncBatch` to local store:
   - Upsert new/modified envelopes
   - Upsert eagerly fetched bodies
   - Update label associations
   - Delete messages marked as deleted
   - Apply label changes
   - Parse `List-Unsubscribe` on new messages
4. Update Tantivy index (add new docs, reindex changed docs, remove deleted)
5. Commit the lexical batch
6. Update label counts (unread_count, total_count)
7. Rethread when provider capabilities require it
8. Update sync cursor in `accounts` table
9. Daemon ingests semantic chunks for upserted messages
10. Notify connected clients of changes via IPC
11. Log sync in `sync_log`

Current lifecycle split:

- `mxr-sync`
  - SQLite persistence
  - lexical index updates
  - counts/threading/cursor maintenance
- daemon post-sync platform work
  - semantic chunk persistence for changed messages
  - optional embedding generation when semantic is enabled
  - rules execution on newly upserted messages

### Sync loop timing

Each account has its own [poll loop](../../core/daemon/src/loops.rs).
All loops read the same `[general] sync_interval` in seconds. It defaults to
60. The daemon's `MXR_SYNC_INTERVAL` environment variable overrides the file.
The loop waits at least 30 seconds after a normal pass. A 3-second pass
and a 60-second wait put the next start about 63 seconds after the first.

A provider with more pages can continue immediately until the loop hits
its cap. IMAP IDLE can wake the loop early. On Linux and macOS, the
[wait](../../core/daemon/src/loops/sync_wait.rs) counts time asleep for
both polling and retries when the platform clock is available. The daemon
checks elapsed time in steps of at most two seconds. Only a due poll or
retry needs a provider request. The fallback uses the Tokio timer.

### Error handling

After an ordinary error, the loop doubles the previous delay, with a
30-second minimum and a 5-minute maximum. For a rate limit it adds ten
seconds to the provider's retry delay and clamps the result to 30 seconds
through one hour. A successful pass resets the delay.

Inspect the [account status](../../core/daemon/src/handler/freshness.rs)
before requesting another pass. If the account is paused, check its retry
time. Otherwise, replace `work` with the account name and wait for it to
go idle. The default 60-second timeout limits the client's wait. The daemon
can keep syncing after the client exits.

```sh
mxr status --freshness --account work
mxr sync --account work --wait --format json
```

### Conflict resolution

For the v1, use a simple strategy: **last-write-wins with provider as authority**.

If a message was modified both locally and remotely between syncs:
- Remote state wins for server-managed metadata (labels, read status)
- Local-only state is preserved (snooze, draft progress, saved searches)

This is simpler than full CRDT-style conflict resolution and correct for the common case. The live provider-truth surfaces today are provider IDs, sync cursors, and explicit capability flags. `ProviderMeta` remains a reserved/dormant escape hatch, not active runtime conflict state.

### Cursor invalidation

If a Gmail cursor becomes invalid/not-found (for example, historyId too old), the current sync path:

1. logs the invalidation
2. resets the stored cursor to `Initial`
3. retries once as a full sync

This keeps recovery boring and explicit instead of leaving the account stuck on a bad provider cursor.

### Repair behavior

Current repair paths:

- bad Gmail cursor -> reset to `Initial` and retry once
- label-capable account with messages but zero associations in that account -> reset its cursor and rebuild associations through full sync
- lexical index drift on daemon startup -> rebuild Tantivy from SQLite
- single-message `GetBody` on a missing, legacy, or suspicious best-effort body row -> provider hydrate and persist

Label recovery checks the affected account, so another account's healthy labels
cannot suppress it. A completed steady-state poll can reset the cursor to start
one full refetch. Initial-sync and refetch pages keep their continuation or final
cursor even when no labels resolve; finishing a refetch does not start another
one. A later steady-state poll can retry. Providers identify continuation cursors
through `is_backfill_cursor`; an empty cursor starts a fresh traversal. This
detects an account with no associations, not arbitrary partial label loss.
Providers without label-mutation capability skip this repair.

Note the boundary:

- lexical repair is mandatory core-mail repair
- semantic readiness is optional platform work layered on top

## Eager body fetch

Envelopes and bodies are always fetched together during sync. The `SyncBatch` contains `Vec<SyncedMessage>` where each `SyncedMessage` pairs an `Envelope` with a `MessageBody`.

- Gmail: `batch_get_messages` uses bounded concurrent `messages.get(format=full)` requests to get headers + body during sync
- IMAP: `BODY.PEEK[]` fetches the full RFC822 message; both envelope and body are parsed from it

When the user opens a message, the TUI batches body reads through `ListBodies`. That path reads SQLite only — no provider hydration, no network call, no normal loading state.

`GetBody` remains an explicit repair-capable path for single-message reads such as CLI `mxr cat`: if a missing, legacy, or suspicious best-effort body row is detected, the daemon may hydrate from the provider and persist the repaired row. That repair behavior is intentionally outside the TUI bulk preview path.

This approach means:
- Opening any correctly synced message is instant (pure SQLite read)
- Single-message CLI reads can repair local body drift instead of treating the cached view as final truth
- Full-text lexical search works immediately after sync (body text indexed at sync time)
- Offline access works for all synced messages
- Storage grows proportionally to mailbox size (all bodies stored)

## What happens after new mail syncs in?

In normal operation:

1. the message is in SQLite immediately
2. lexical search is fresh after the sync batch commit
3. semantic chunks are persisted for the changed message
4. embeddings are generated only if semantic retrieval is enabled

So:

- `mxr search ... --mode lexical` is fresh as soon as sync completes
- `mxr search ... --mode hybrid` or `--mode semantic` depends on semantic enablement/profile readiness

## Snooze wake loop

Runs alongside the sync loop in the daemon.

```rust
async fn snooze_waker(store: Store, sync_engine: SyncEngine) {
    let mut interval = tokio::time::interval(Duration::from_secs(60));
    loop {
        interval.tick().await;
        let now = Utc::now();
        let due = store.get_due_snoozes(now).await;
        for snoozed in due {
            // 1. Re-apply INBOX label on provider
            //    (Gmail: POST /messages/{id}/modify addLabelIds: ["INBOX"])
            sync_engine.unsnooze(&snoozed).await;

            // 2. Restore local labels
            store.restore_labels(&snoozed).await;

            // 3. Remove from snoozed table
            store.remove_snooze(&snoozed.message_id).await;

            // 4. Notify connected TUI clients
            notify_clients(Event::MessageUnsnoozed {
                message_id: snoozed.message_id
            });
        }
    }
}
```

### Snooze keybinding flow

```
User presses Z on a message
  → Snooze menu appears:
    t = tomorrow 9am
    n = next Monday 9am
    w = this weekend (Saturday 10am)
    e = tonight (6pm)
    c = custom datetime prompt
  → User selects option
  → Daemon:
    1. Records current labels for the message
    2. Removes INBOX label on Gmail (archive)
    3. Inserts row into snoozed table
    4. Message disappears from inbox view
```

When snooze wakes, the message reappears in both mxr and Gmail's web UI. This is critical for inbox-zero workflows — the state must be consistent across clients.

## Changes made in a mode reach the mail server from a queue

Done in Messages, Notices or Newsletters, and letting go of a digest, are
local-first:

1. One SQLite transaction writes the labels, the read flags, the Done marks,
   the undo record and one queued change per message. A reader sees all of it
   or none of it, and a crash loses nothing.
2. The request answers.
3. [The push loop](../../core/daemon/src/handler/provider_push.rs) sends the
   queue to the mail server, with one task per account, so a slow account
   holds up no other. It takes the account's provider lock for a few messages
   at a time, so a sync or another change does not wait for a whole digest. A
   failed change stays in the queue and is sent again after 30 seconds, then
   less often, up to every 5 minutes. A rate limit holds that account for as
   long as the server asked.
4. [A separate loop](../../core/daemon/src/handler/search_reindex.rs) updates
   the search index. The first commit marks each message for it, so a crash
   loses no update. Each new change to a message makes a newer mark, and the
   loop clears only the mark it read. Search can show the old state for a
   moment after the answer.

The queue lives in `mutation_jobs` with kind `provider_push`, one row for each
message. A later mode change to the same message merges into the waiting row.
Any other change to that message sends the waiting row first.

The queue holds the message, not its address on the server. The address is
read just before the change is sent. An IMAP folder can give an old number to
another message, so the IMAP adapter first compares the Message-ID. When either
side has none, the date, the sender, the subject and the size must all agree.
On a difference it changes nothing; the daemon syncs once and tries the new
address.

The store applies the same rule to a sync. When a known number arrives with
another message, the stored message keeps its row, its Done marks and its
to-dos, and gives up the number. It has no address until a sync finds it again.
A message with no Message-ID is found again only when one stored message in
that folder has the same date, sender, subject and size. Two such messages stay
apart: a Done that you must ask for again is better than one on the wrong mail.

An IMAP server without `MOVE` moves a message in two steps: a copy and a
delete. The connection can break between them, and the daemon can stop there.
Before each copy the IMAP adapter therefore looks in the target folder. A
message with the same header, byte for byte, and the same size is the copy of
an earlier try, and only the delete remains. This also works for a message
with no Message-ID. When the adapter cannot tell, it copies nothing and the
change counts as refused.

A sync can still download the old labels while a change waits. The sync lays
the waiting change over what it downloads before it stores it, so the old
state never shows. It finds the waiting change by the id of the stored message,
which can be older than the id the provider makes now. At the end of each pass, before the views refresh, the
daemon does the same for a change made during the pass. A finished item does
not come back.

A change that the server does not take ends in one of three ways:

| The server says | What happens |
|---|---|
| The message is gone | The queue drops the change and records a warning event. The local change stays. |
| It will never do this | The labels, flags and Done marks go back to what they were before the change, and the clients show a warning. |
| Nothing clear, 8 times while syncs of the account succeed | The same as a refusal, but the warning says that the server may not match what you see. An offline account, a rate limit or a login problem never counts. |

After a refusal on an account that changes labels in place, the daemon reads the
message from the server again. What it had before the change can be older than
what the server has now.

`mxr doctor` lists changes that have failed at least once and still wait.

An undo cancels a change that was never sent. On a folder-backed account, a
change that was tried can have moved the message already. The undo then stays
in the queue as the labels to go back to, and runs after the next sync.

A second Done can come while the first one still waits. The undo record of the
second then holds the first change. Undo of the second puts that change back
in the queue, so the first Done still reaches the server.

Every undo follows these rules:

- The undo record is taken after the waiting change has reached the server, and
  under the provider lock. When the waiting change cannot be sent, the new
  change fails and there is no undo record.
- An undo puts back only what its change touched. Undo of a read or star change
  moves no message. `UNREAD` and `STARRED` in a list of labels repeat a flag, so
  undo of a move leaves them alone, unless the change named one of them.
- Undo of a label change or a move is wider than that: it compares the whole set
  of labels. Label a message, press Done or Trash, then undo the label: the
  message goes back to the Inbox, because it was there before the label.
- An undo that takes a message back to the Inbox also takes off a Done mark made
  after the change. It does so only for a message that was not in the Inbox, and
  only after the restore of that message worked. When a restore fails, the undo
  record keeps the fact that the message was on its way to the Inbox, and the
  retry takes the mark off.
- To take a Done back, by undo or by a refusal, can lower a mark but never raise
  it. An earlier Done that was taken back stays taken back.

[A model test](../../core/daemon/src/handler/tests/undo_model.rs) runs many short
sequences of changes, undos, syncs, lost answers and restarts against these
rules.

A restored backup does not bring back the queue. It first puts the messages
back to their state before each unsent change, so the restored mail agrees
with the server.

## Archive sends messages in groups

[The Archive runner](../../core/daemon/src/handler/archive_recovery/runner.rs)
takes up to 50 messages of one account at a time when the provider has a
grouped label call. Gmail has one, `messages.batchModify`. For each group:

1. One commit records the intent to send for every message in it.
2. One provider call removes the Inbox label. It answers one outcome for each
   message.
3. One commit writes the outcomes, the local labels and the history.

Gmail answers a whole batch with one error. When it refuses the request itself,
for example because one id is invalid, the adapter asks for each message alone,
so one bad message does not decide the outcome of the other 49.

A crash or a lost answer after step 1 leaves those messages `unknown`, and mxr
does not send them again. If step 3 fails, the messages keep a
`provider_succeeded` receipt. A message that left the Inbox after the review is
left out of the call.

IMAP, JMAP and POP3 have no grouped call here, so Archive still sends their
messages one at a time.

Archive finds the Inbox by its role. Gmail and IMAP call it `INBOX`, but a JMAP
mailbox id can be any string. The JMAP adapter changes the system names to the
ids of the server. JMAP keeps every email in at least one mailbox, so an email
that only leaves the Inbox goes to the Archive mailbox.
An email that only comes back to the Inbox leaves the Archive mailbox. Undo
names the Archive mailbox too when the email was there before the change, and
the email then stays in both.

## Bulk changes and undo use the same groups

A bulk Trash, Spam, Archive, read, star or label change also goes to the
provider in groups of up to 50 when the provider has a grouped call. Undo does
the same. [`LabelGroup`](../../core/daemon/src/handler/label_group.rs) makes the
call for both.

- Each message has its own outcome, and only a message that the provider
  accepted changes on this computer.
- When the outcome of a message is unknown, mxr does not send it again on its
  own. One answer that takes more than 60 seconds makes the whole group
  unknown. The messages stay here as they were until the next sync shows the
  state of the server. The same change can be made again, and Undo reverses it
  if the server made it. Undo tells you how many messages it restored and how
  many it did not. When you run the same undo again, it tries only the rest.
- A provider without a grouped call gets one call for each message.

For folder-backed providers, archive/restore style mutations should reconcile through provider sync instead of optimistic local label edits. That keeps store/search aligned with provider truth even when a move materializes as delete+create. A mode change on these accounts marks the messages Done at once and moves them when the queue reaches the server.

## Attachment handling

Attachments are metadata-only until downloaded:

```
User views message with attachments
  → TUI shows: [1] invoice.pdf (2.3 MB)  [2] receipt.png (145 KB)
  → User presses 'a' then '1'
  → Daemon calls provider.fetch_attachment(message_id, attachment_id)
  → Raw bytes saved to configurable download directory
  → local_path updated in attachments table
  → User can then open with 'o' (xdg-open) or see the file path
```

Download directory default: `~/mxr/attachments/` (configurable).

## Sync diagnostics

The `sync_log` table provides a history of sync operations for debugging:

```sql
-- Recent sync history for an account
SELECT started_at, finished_at, status, messages_synced, error_message
FROM sync_log
WHERE account_id = ?
ORDER BY started_at DESC
LIMIT 20;
```

`mxr doctor` reads this and reports, per account, over the newest 50 rows:
- Last successful sync per account
- Recurring errors: failure messages with ids, numbers, timestamps, quoted values and addresses normalised, shown when seen at least twice (top five by count)
- Sync duration trend: median of the newest 10 finished syncs against the 40 before them. "Slower" or "faster" needs a median move of at least 50% and at least 5 seconds; both windows need five finished syncs, otherwise no trend is shown. Unfinished rows are never counted as durations.
- Cursor validity
