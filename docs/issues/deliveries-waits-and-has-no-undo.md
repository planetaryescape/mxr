# Deliveries waits for the daemon and has no undo

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md)

Resolve and dismiss keep the row until the request is done, and neither can be undone. The Screener had the same two faults and is fixed.

## Smallest fix

Follow `ScreenerRoute.tsx`: take the row out at once, put it back on failure, and offer undo. The daemon has no request that reverses a resolve or a dismiss, so undo is IPC and CLI work first.
