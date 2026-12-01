# Some controls still use the browser's tooltip

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md)

Icon-only buttons now use the app's tooltip (`components/Tip.tsx`). An HTML `title` stays on controls whose visible text already names them (Segmented, Accounts, Analytics, the send menu, the Sound play buttons), on PageFrame's ⋯ and on Archive's record marks. The browser waits, shows its own box, and shows nothing on keyboard focus.

## Smallest fix

Remove the `title` where it only repeats the label. Put the rest through `Tip`. A menu trigger needs a check: focus returns to it when the menu closes and would open its tooltip.
