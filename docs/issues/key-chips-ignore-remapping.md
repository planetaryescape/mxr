# Hand-written key chips ignore remapped keys

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md), at `c2240b0a1`

About 70 places write the key as text (`keys="e"`, `<KeyChip>u</KeyChip>`, "(y)"). They go stale when a key moves, as four did, and they do not change when a person remaps a key in Settings. `shownShortcut(id)` and `definedShortcut(id)` read the shipped definition; the remapped keys are in the registry.

## Smallest fix

A hook that reads the live registry by action id, used by `RowVerb`, `ToolButton` and `KeyChip`. Then a test like `keyListeners.test.ts` that allows no literal chords.
