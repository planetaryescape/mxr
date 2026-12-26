# The modes do not see a JMAP Inbox with an opaque id

Status: logged, not fixed. Also true on `main`.

## What

JMAP servers choose their own mailbox ids, and most do not call the Inbox
`INBOX`. These places look for a label with `provider_id = 'INBOX'` and do not
look at its role:

- `core/store/src/places.rs`: which messages are in the Inbox, for Messages,
  Notices and Newsletters.
- `core/store/src/message.rs`: the event for a message that leaves the Inbox.
- `core/store/src/message_events.rs`, `todos.rs`, `desk.rs` and
  `assessments.rs`.
- `core/daemon/src/handler/arrival_rules.rs`.

On such an account, Done in a mode marks the conversation Done but does not
archive it. Archive, bulk Archive and Undo find the Inbox by its role and work.

## Fix

Use the test that `core/store/src/importance.rs` and `asks.rs` already use:
`l.role = 'inbox' OR upper(l.provider_id) = 'INBOX'`. Check the query plans of
`places.rs` again after the change, because the mode lists depend on them.

The test `undo_puts_a_message_back_in_exactly_the_mailboxes_it_was_in` in
`core/daemon/src/handler/tests/jmap_archive.rs` runs its Done case with an
Inbox called `INBOX` for this reason. Give it `mb-7f3a` to see the fault.
