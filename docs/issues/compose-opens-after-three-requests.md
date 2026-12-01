# The composer waits for three requests in a row

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md), at `c2240b0a1`

`r` and `c` run `GET /admin/status`, `GET /mail/archive-operations/workspace` and `POST /mail/compose/session` one after the other, and the first field exists after the last one. What is typed meanwhile is now kept (`typedWhileOpening.ts`), but the person still waits.

## Smallest fix

Show the fields at once from local state and bind the session when it arrives, or capture the workspace binding before the key is pressed. The binding protects drafts across a workspace change (`workspaceOwner.ts`), so it must be checked again at the first save.
