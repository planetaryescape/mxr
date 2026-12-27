# Small faults that the round 21 review found

**Status:** open · **Severity:** polish · **Found:** 2026-12-27 (review of the web app at `0a4538091`)

These lose no mail. They wait for a small pull request after #1498.

- If a discard or a delete of a draft fails, "Not sent … Retry" is already gone, but the letter is still not sent. mxr says why the discard failed, and the letter stays (`features/compose/useComposeSession.ts`, `discardDraft`, and `features/drafts/DraftsRoute.tsx`, `onMutate`). Take the message away only after the engine says yes, and keep Retry off until then.
