# Dialogs blur the page behind them

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md), at `c2240b0a1`

`DialogOverlay` uses `bg-background/70 backdrop-blur-sm`, so the email you are labelling cannot be read. Chapter 26 says no glass, chapter 27 gives overlays the `--scrim` token, and the composer uses it.

## Smallest fix

Use `bg-scrim` in `components/ui/dialog.tsx` and `alert-dialog.tsx`, and check the four themes (chapter 26's design gate).
