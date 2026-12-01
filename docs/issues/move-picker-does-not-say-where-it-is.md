# The move picker does not say where the email is

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md), at `c2240b0a1`

`X` in the inbox opens on Messages with no "here now" mark, although the row's chip names the mode. `MoveToModeDialog` marks the mode only when the subject carries `here` or a not-sure question.

## Smallest fix

Pass the arrival's bucket as `here` from the list and the reader (`moveSubjects.ts`), and start on the next choice.
