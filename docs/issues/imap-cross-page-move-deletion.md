# Defer non-QRESYNC IMAP deletions across multi-page folder delta walks

## Problem

When a generic IMAP server without QRESYNC moves a message between folders (`INBOX:42` to `Archive:99`) and the shared 500-message delta page budget fills before `Archive:99` is fetched, the first page can emit `INBOX:42` in `deleted_provider_ids` while `Archive:99` waits in `FolderDeltaCursor` for a later page.

`SyncEngine` applies each page's `deleted_provider_ids` before fetching the next page. Removing the message's last tracked location deletes the `messages` row and cascades derived records (todos, contact commitments, records, decision evidence, event log, and unsubscribe receipts). When the next page later ingests `Archive:99`, it recreates the envelope under the same stable `MessageId`, but it cannot recover the cascaded derived rows.

## Scope

Single-batch moves are already protected in GitHub issue #124 (PR #1151) because `SyncEngine` applies upserts before `deleted_provider_ids` within each page.

Fixing cross-page moves requires coordinating `FolderDeltaCursor` and `SyncEngine` so deletions detected on a non-QRESYNC delta walk are deferred or staged until all folders' pending new-mail pages for that pass have completed, while staying crash-safe if sync stops mid-pass.

## Acceptance criteria

- A move across folders whose source expunge and destination fetch land on different delta pages preserves the `messages` row and all derived rows (todos, commitments, records, receipts, undo snapshots).
- Stopping and resuming mid-walk never drops genuine deletions once the walk finishes.
- Add a multi-page `SyncEngine` integration test covering page-1 expunge + page-2 destination upsert.
