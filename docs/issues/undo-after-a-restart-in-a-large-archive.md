# Undo is lost when mxr stops in the middle of an archive

**Status:** open · **Severity:** low · **Found:** 2026-12-25 (review of the web app)

When mxr is killed while it archives many messages, the messages that moved
before that moment stay archived, but `u` says "Nothing to undo".

The test killed mxr during an archive of 140 messages in the fake mailbox. 16
messages had moved. After the restart the list was correct, and there was no
Undo for the 16.

The undo record is written when the whole operation ends. Write it with each
part instead, so that it always covers what ran. Start with the
`write_undo_entry` call in `core/daemon/src/handler/archive_recovery/runner.rs`
and [archive operation recovery](archive-operation-recovery-followups.md). See also
[Undo of a large archive waits for the archive to end](stop-a-large-archive-at-once.md).
