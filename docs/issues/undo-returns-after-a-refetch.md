# An undone row returns only after a refetch

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md), at `c2240b0a1`

`performUndo` waits for the daemon, then refetches every mail query, and the row appears with the list. That took 204 to 606 ms with a release daemon on this computer, and 0.5 to 7 s on a busy one. The change itself is instant, so undo feels slower than the mistake.

## Smallest fix

Keep the rows a pending op removed, and put them back when undo starts. Take them out again if the undo fails. `pendingMailOps.ts` already projects rows, so the undo can be a projection too. `web-star-undo-gaps.md` and the partial-undo paths in `mailUndo.ts` constrain it.
