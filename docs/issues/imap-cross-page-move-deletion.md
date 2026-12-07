# Defer non-QRESYNC IMAP deletions across multi-page folder delta walks

## Problem

When a generic IMAP server without QRESYNC moves a message between folders (`INBOX:42` to `Archive:99`) and the shared 500-message delta page budget fills before `Archive:99` is fetched, the first page can emit `INBOX:42` in `deleted_provider_ids` while `Archive:99` waits in `FolderDeltaCursor` for a later page.

`SyncEngine` applies each page's `deleted_provider_ids` before fetching the next page. Removing the message's last tracked location deletes the `messages` row and cascades derived records (todos, contact commitments, records, decision evidence, event log, and unsubscribe receipts). For messages with a reconcilable header-derived identity (`X-GM-MSGID` or normalized `Message-ID`), the next page later recreates the envelope under the same stable `MessageId`, but it cannot recover the cascaded derived rows. Messages without either header fall back to `mailbox:uid` identity and are outside this issue's preservation guarantee unless paired with source-to-destination location linking.

## Scope

Single-batch moves for messages with a reconcilable identity (`X-GM-MSGID` or `Message-ID`) are already protected in GitHub issue #124 (PR #1151) because `SyncEngine` applies upserts before `deleted_provider_ids` within each page.

Fixing cross-page and pass-boundary moves requires coordinating `FolderDeltaCursor` and `SyncEngine` so deletions detected on a non-QRESYNC delta walk stay staged until every folder has scanned past the move (including the pass-boundary case where `Archive` was scanned before the move and `INBOX` is scanned after it), while staying crash-safe if sync stops mid-pass.

## Acceptance criteria

- A move across folders for a message with a reconcilable header-derived identity (`X-GM-MSGID` or `Message-ID`) whose source expunge and destination fetch land on different delta pages or across a pass boundary (`Archive` scanned before the move, `INBOX` scanned after) preserves the `messages` row and all derived rows (todos, commitments, records, receipts, undo snapshots).
- Stopping and resuming mid-walk never drops genuine deletions once the walk finishes.
- Add multi-page and pass-boundary `SyncEngine` integration tests covering page-1 expunge + page-2 destination upsert and `Archive`-before-move / `INBOX`-after-move ordering.
