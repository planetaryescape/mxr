# A mode mark's tooltip cannot appear with a pointer

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md), at `c2240b0a1`

Chapter 27 gives each mark a tooltip. `Row` hides the trail on hover and shows the verbs in its place, so the mark leaves before the tooltip can open. In the test, a mark was not visible 300 ms after the pointer reached it. The status bar's reason covers the lit row only.

## Smallest fix

Keep the marks beside the verbs when there is room, or drop the tooltip from chapter 27 and let the reason line carry it.
