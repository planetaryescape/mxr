# The composer opens after two request rounds

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md)

`r` and `c` ask for the status and the workspace at the same time, then start the session. They were three rounds, and are now two. The first field still exists only after the second one. What is typed meanwhile is kept (`typedWhileOpening.ts`).

## Smallest fix

Show the fields at once from local state and bind the session when it arrives, or capture the workspace binding before the key is pressed. The binding protects drafts across a workspace change (`workspaceOwner.ts`), so it must be checked again at the first save.
