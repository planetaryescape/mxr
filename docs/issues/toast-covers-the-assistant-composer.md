# A toast covers the assistant's composer

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md)

Toasts sit at the bottom right. With the assistant open, its composer is there too, and the toast covers the Send button for its 10 to 60 seconds. `App.tsx` already moves toasts to the top right in Focus.

## Smallest fix

Keep the toasts in the main pane while the assistant is open. The top right is no better: it covers the assistant's own buttons.
