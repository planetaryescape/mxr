# mxr — Data Model

## Design philosophy

The internal model is the most important design decision in mxr. All application logic speaks this language. Gmail and IMAP (and any future provider) map INTO this model. The model never bends to accommodate provider quirks — that's the adapter's job.

### Key principles

1. **Provider-agnostic**: No Gmail-specific or IMAP-specific concepts in the core types.
2. **Correctness over cleverness**: We store enough data to round-trip back to the provider without loss.
3. **Eager body fetch**: Envelopes and bodies are fetched together during sync. Normal TUI opens read cached SQLite rows; single-message `GetBody` may repair missing, legacy, or suspicious best-effort body rows through the provider.
4. **Typed IDs**: Newtypes prevent mixing up account IDs with message IDs at compile time.
5. **Time-sortable IDs**: UUIDv7 gives naturally ordered primary keys.

## Typed IDs

[Typed IDs](../../core/core/src/id.rs) keep message, thread, and account IDs distinct at compile time.

We use UUIDv7 (not v4) because v7 is time-sortable. This means our primary keys are naturally ordered by creation time, which gives efficient range queries and natural ordering without a separate timestamp index.

## Core types

The [core types](../../core/core/src/types.rs) define the model.

### Account

**Critical design decision**: An account has SEPARATE sync and send backends. This is because:

- Gmail can do both sync and send
- SMTP can only send
- A user might use Gmail for inbox sync but their company's SMTP relay for sending
- IMAP handles sync while SMTP or Gmail can handle send

We considered a single `provider` field per account but rejected it because it forces every provider to implement both sync and send, which SMTP cannot do. The split model reflects reality.

### Label (the universal organizer)

**How labels unify Gmail and IMAP:**

Gmail has labels (multi-assign: a message can have multiple labels). IMAP has folders (single-assign: a message lives in one folder) plus flags (read, starred, etc.).

Our model uses labels as the universal concept:
- Gmail labels → Label { kind: User | System } — maps directly
- IMAP folders → Label { kind: Folder }
- IMAP flags → Label { kind: System } (e.g., \Seen → system label "read")

Messages can expose multiple labels at the app layer. That is honest for Gmail. It is NOT blanket truth for IMAP.

The honesty seam is:
- `LabelKind::Folder` for folder-backed placement
- `SyncCapabilities.mutate.labels = false` for providers without stable multi-assign label semantics
- provider-scoped message identity (`provider_id`, deterministic `MessageId`) so moves/copies can stay provider-truthful

This is the rule for contributors: unify the organizer surface, but do not paper over folder semantics into fake Gmail labels.

**System mailboxes across accounts.** "All accounts" views list a system mailbox (Inbox, Starred, Sent, Drafts, Spam, Trash, All Mail) by role instead of by one label id. `ListThreads` and `ListEnvelopes` carry an optional `label_role` (`inbox`, `starred`, `sent`, `drafts`, `spam`, `trash`, `all_mail`). With no `account_id` it means the labels with that role in every enabled account; with one, that account's. `label_id` is still sent (the default account's label) so a daemon without `label_role` lists what it always did. `ListLabels { all_accounts: true }` returns every enabled account's labels so a client can build navigation from roles any account has, and `SystemMailboxCounts { account_id }` returns unread and total per mailbox over the accounts in scope: stored label counts for the label-backed mailboxes, and a message count for All Mail and Starred, which have no label on some providers (an account may have no All Mail label; IMAP keeps a star only as `MessageFlags::STARRED`). Starred selects by that flag as well as the label. A thread row's mutation targets are judged per message against its own account's labels for the role; a message that matches none is not in the mailbox. The store keeps the role a provider reports (`labels.role`, from migration 105), and the merged-mailbox queries match on it; a `LabelKind::System` label with no stored role falls back to its name (`INBOX`, `Sent`, `DRAFT`, ...) through one table in `mxr-core` (`Role::system_label_names`, `Label::system_mailbox_role`). Migration 105 filled the role from that table for labels synced before it existed. User labels and folders never match, so a folder called "Inbox" is not the Inbox. User labels are still per account.

### Message flags (bitfield)

Stored as a single integer in SQLite. Fast bitwise checks for common queries like "all unread" or "starred and not archived."

### Envelope (message metadata — always cached)

Envelopes are synced eagerly. Every message in the account has an envelope in SQLite. This is what powers fast list views, search results, and thread summaries.

**Identity note**: `provider_id` is provider-instance identity, not a universal logical-message identity. Gmail thread/message IDs are stable. IMAP identity is mailbox-scoped in the current model, so a move/copy may materialize as delete+create rather than "same message, new label."

### UnsubscribeMethod

**Where this comes from**: The `List-Unsubscribe` header (RFC 2369) is a standard header that most legitimate newsletters include. It's machine-readable by design. Gmail and Apple Mail already use it for their unsubscribe buttons. We parse it at sync time and store it on the envelope so that the one-key unsubscribe feature (`D`) is instant, not a runtime header scan. `U` remains mark unread.

If the header isn't present, we fall back to scanning the HTML body for common unsubscribe link patterns (href containing "unsubscribe", "opt-out", "manage preferences"). This is fuzzier but catches stragglers.

### MessageBody (fetched eagerly during sync)

Bodies are fetched alongside envelopes during sync and then cached in SQLite. This means:
- Normal TUI opening reads cached SQLite rows through `ListBodies`
- Full-text search can index body text immediately
- Offline access works for all synced messages

Current read-path boundary:

- TUI preview/thread body loads use the bulk `ListBodies` IPC path, which reads cached SQLite rows only. If a row is missing, the daemon returns a per-message failure rather than repairing through the provider while the user waits.
- Single-message `GetBody` may repair a missing, legacy, or suspicious best-effort body row by hydrating from the provider and persisting it. That is an explicit repair escape hatch, not the normal TUI open path.

### AttachmentMeta

Attachments are metadata-only until explicitly downloaded. The `local_path` is populated when the user triggers a download.

### Thread (conversation)

Threads are computed/aggregated from messages sharing a `thread_id`.

A system mailbox's thread page is not grouped from `messages` at read time.
`thread_role_pages` (migration 112) keeps one row per (role, account, thread)
with the newest date of that thread's messages in the role: All Mail is every
message, Starred is the message flag, and every other role is the stored
`labels.role` of a System label, or its name for a label that carries none.
Triggers on `messages`, `message_labels` and `labels` update one thread's rows
in the same transaction as the write, and the first migration backfills the
table. A star change touches only the `starred` row. Migration 138 repaired
databases where removing a star had deleted the thread's other rows: it adds a
missing row, or raises one that is too old, from the newest
`messages.sort_date`, and leaves every other row as it is. The page query is an
ordered range scan of `idx_thread_role_pages_page(role, latest_date, thread_id)`
that stops at LIMIT, instead of a mailbox-wide `GROUP BY thread_id ORDER BY MAX(date)` with a temp
B-tree. It is derived data: deleting the table and re-running the backfill
reproduces it.

Legacy Gmail thread ids from before v0.4.52 were derived from the provider's thread id alone, so two accounts that saw the same Gmail thread can share one `thread_id`; a merged "All accounts" listing shows such a thread once, under one account. Mail synced since v0.4.52 gets account-scoped ids and cannot collide. This is not rewritten: changing stored ids risks stranding stored links (to-dos, records, commitments) for a display-only benefit.

### Draft (compose state)

Drafts are local-first. They exist in SQLite before they're sent. The compose flow creates a draft, opens `$EDITOR`, and updates the draft on save without blocking on provider I/O. `reply_headers` is the canonical threading surface for replies. A draft carries store-level `provider_draft_id`, `provider_draft_revision`, `sync_state` (`local_only`, `syncing`, `synced`, `failed`, `conflicted`), `synced_local_revision`, `synced_content_hash`, `sync_error`, and conflict snapshot metadata (migration 122), keeping provider identity out of the core `Draft` type. Accounts with mailbox draft support (Gmail and IMAP when the server exposes or allows a `\Drafts` mailbox, including iCloud) queue background sync automatically; `pending_provider_draft_deletions` records queued server deletions so offline discards and sends clean up remote copies on reconnect. Accounts without server-draft support stay `local_only`.

### SavedSearch

Saved searches are a core primitive. They appear in the sidebar, in the command palette, and are the primary way users organize their view. They are stored queries, not materialized views — results are computed live from the search index.

### ProviderMeta (reserved, not live sync truth today)

`ProviderMeta` remains in the type/schema surface as a reserved escape hatch for future provider-truth needs, but current sync/store flows do not materially depend on it. Do not describe it as active runtime truth unless code starts reading/writing it again.

### SyncCursor

Opaque cursor stored per-account. The sync engine passes it to the provider on each sync cycle. The provider returns an updated cursor with the response. The extra IMAP mailbox/capability state is intentional: capability and cursor differences stay visible where provider behavior actually differs.

### SyncedMessage & SyncBatch

This is what a provider returns from `sync_messages()`. The sync engine applies these changes to the local store and search index.

### Snoozed (local-first snooze)

**Why local snooze**: Gmail's API has no snooze endpoint. Snooze in Gmail's web UI is an internal feature never exposed to third parties. So we implement it locally, which is actually better because we control the behavior entirely.

The flow:
1. User hits `Z` (snooze), selects a time
2. Daemon archives the message on Gmail (removes INBOX label via API) and stores snooze state locally
3. Message disappears from inbox view
4. Daemon runs a wake loop (checking every 60 seconds)
5. When `wake_at` is reached: daemon re-applies INBOX label on Gmail via API AND restores local labels
6. Message reappears in inbox in both mxr and Gmail's web UI

This means inbox-zero state is consistent across mxr and Gmail web. When you snooze in mxr, it's gone from Gmail too. When it wakes, it's back in both places.

### ExportFormat

The `LlmContext` format is specifically designed for feeding email threads to AI. It strips quoted replies, removes signatures, collapses forwarded chains, and outputs a clean chronological thread with minimal tokens. This pairs with reader mode — if the rendering pipeline already strips emails to clean text, the LLM export uses the same pipeline.

## SQLite schema

The [store migrations](../../core/store/migrations/) define the schema.

### Why both FTS5 and Tantivy?

Tantivy is the primary search engine. FTS5 is the fallback the daemon answers from when the lexical index is unavailable: the worker has stopped, or the index is being wiped and rebuilt from SQLite.

`messages_fts` holds subject, sender address, sender name and snippet only. The fallback therefore covers plain words and `+words` (each token of a compound word required, matched in subject, sender name and snippet, as the index does), "phrases", `subject:`, `from:` (the whole address, an exact case-insensitive match on `messages.from_email`, as the index does), AND of those and `in:anywhere` (which asks for Trash and Spam), newest first, within the same enabled accounts the index serves. Every other part of a query (every other field and filter, dates, sizes, labels, OR, NOT, `AROUND`) is refused by name, never loosened. Every term is quoted before it reaches FTS5, so user text is never FTS5 syntax. Replies carry `degraded` so clients say the search was limited; see `05-search.md`.

Migration/reindexing and diagnostic queries can still read the table directly.

FTS5 costs almost nothing to maintain (triggers handle sync automatically) and provides a safety net. Tantivy is always rebuildable from SQLite, so if the Tantivy index gets corrupted, we reindex from the FTS5/SQLite source of truth.
