# Reading and Updates can reorder after an action

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md), at `c2240b0a1`

Seen once each, and not again in a later try:

- Reading: letting go of the first issue moved "Spring upgrade offer" from fourth to eighth, 2.5 s later, when the edition was fetched again. Undo moved it back.
- Updates: `t` on the second line moved that line to fifth, with the lit row on it. Undo did not move it back.

## Smallest fix

Keep the order of a list for the visit, and take a new order when the page opens again. Find which daemon sort key changed before choosing the place (`crates/daemon/src/handler/updates*`, the reading edition).
