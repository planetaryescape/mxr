# A queued send is lost when the tab closes in its undo window

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md)

The web client holds the timer, so a tab that closes or crashes in the window does not send. The browser warns first, and the draft stays in Drafts. This was true before the audit.

## Smallest fix

Queue the send in the daemon with a send time, as "Send later" does, and cancel it there. This is IPC and CLI work first.
