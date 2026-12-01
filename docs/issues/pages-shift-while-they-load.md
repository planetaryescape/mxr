# Diagnostics and the status strip move while they load

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md)

Diagnostics moves by 0.202 (layout shift) as its four sections replace their skeletons at different heights. On each page load the status strip moves a little when its hints arrive.

## Smallest fix

Give each skeleton the row count of its section, and keep the strip's height and its left part fixed.
