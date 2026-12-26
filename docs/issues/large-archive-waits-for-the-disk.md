# A large archive spends its time on disk flushes

**Status:** open · **Severity:** low · **Found:** 2026-12-26 (speed review of the web app)

mxr archives about 10 to 15 conversations a second from the local mailbox, with
no mail server in the way. 219 messages took 22 seconds in a mailbox of 2,750.
The list, the reader and the toast with its progress stay quick in that time.

A five-second profile of the engine during an archive of 1,129 messages shows
one thread inside `fcntl` for 95% of the time. That call is the full flush to
disk. The store asks for one after each commit (`synchronous = FULL` and
`fullfsync = ON` in `core/store/src/pool.rs`), so the number of commits sets
the speed. Nobody has counted the commits for each message yet.

The flushes make the archive safe: after a crash, mxr knows which messages it
changed. To go faster, put the local writes of one group of messages in one
commit, and keep the receipt of each message. First check that a stop between
two groups leaves the same result as now. Start with
[archive operation recovery](archive-operation-recovery-followups.md).
