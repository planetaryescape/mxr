# Undo of a large archive waits for the archive to end

**Status:** open · **Severity:** low · **Found:** 2026-12-25 (review of the web app)

When a person presses `u` while mxr archives many conversations, mxr first
finishes the archive and then moves everything back.

The test archived 348 messages in the fake mailbox and pressed `u` after 15.
The archive ran to 348 (16 seconds). The way back took 11 seconds more. All
messages came back. The toast now shows that mxr is undoing.

To stop at once, the stored operation needs a stop request that it reads
between its parts, and the undo must then cover only the parts that ran. Keep
the crash safety of the stored operation: after a restart, a stopped archive
must stay stopped. Start with `core/daemon/src/handler/mutations.rs` and
[archive operation recovery](archive-operation-recovery-followups.md).
