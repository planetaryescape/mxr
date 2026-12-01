# Most tooltips are the browser's, not the app's

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md), at `c2240b0a1`

About 70 controls set the HTML `title`. The browser waits, shows its own box, does not show the next one at once, and shows nothing on keyboard focus. The app's `Tooltip` waits 300 ms and then answers at once for the next control.

## Smallest fix

Move the icon-only controls first (PageFrame's ⋯, Archive's record buttons, Drafts, the composer's surface buttons), through one small wrapper. Text that only repeats a visible label needs no tooltip. Menu triggers need a check: focus returns to the trigger when the menu closes and would open its tooltip.
