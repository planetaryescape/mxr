# A large archive is slow on accounts without a grouped call

**Status:** open · **Severity:** low · **Found:** 2026-12-26 (speed review of the web app)

The speed of a large archive depends on the mail provider. The times below come
from the local test mailbox of 2,750 messages, with no mail server in the way.

| Provider | Messages in one call | Time |
| --- | --- | --- |
| Gmail (`MXR_FAKE_LABEL_GROUP=50`) | 50 | 1,129 messages in 13 to 21 seconds |
| All others (the default of the test mailbox) | 1 | 219 messages in 22 seconds |

The list, the reader and the toast with its progress stay quick in that time.

With one message in each call, a five-second profile of the engine shows one
thread inside `fcntl` for 95% of the time. That call is the full flush to disk.
The store asks for one after each commit (`synchronous = FULL` and
`fullfsync = ON` in `core/store/src/pool.rs`). `archive_one` in
`core/daemon/src/handler/archive_recovery/runner.rs` makes several commits for
each message, so the number of commits sets the speed.

The flushes make the archive safe: after a crash, mxr knows which messages it
changed. `Group` in `archive_recovery/group.rs` already keeps one receipt for
each message and puts the local writes of one group in one commit. To make the
other providers faster, give them a grouped call, or let `archive_one` join its
last two commits. First check that a stop between two messages leaves the same
result as now. Start with
[archive operation recovery](archive-operation-recovery-followups.md).
