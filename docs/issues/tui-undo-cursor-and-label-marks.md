# TUI: undo does not return the cursor, and the label picker does not mark labels

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md), at `c2240b0a1`

- Undo in a mail list brings the row back and leaves the cursor on the next one. The web returns to the restored row.
- The label picker lists the system mailboxes (Inbox, Sent, Trash, Spam, Starred) as labels to apply, and does not show which labels the mail has. `l` can add a label and cannot remove one.

## Smallest fix

Remember the removed row in `list_advance.rs` and select it when it comes back. Mark applied labels from the selected envelopes and sort them first. Removing a label needs the same daemon request as the web (`ModifyLabels`).
