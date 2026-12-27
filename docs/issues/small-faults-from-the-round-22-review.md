# Small faults that the round 22 review found

**Status:** open · **Severity:** polish · **Found:** 2026-12-27 (review of the web app at `4914b1a5b`)

These lose no mail. They wait for a small pull request after #1498.

- In the command list, "reply" shows "Reply later…" above "Reply", so Enter opens the wrong one. 0.6.398 does this too (`features/command-palette/rankCommands.ts`). Show the exact name first.
- In Rich text, a saved reply that you open again after a page reload has the cursor at the start of the text. In Plain text it is at the end.
- The browser tests give the test engine 500 ms to end after a kill (`clients/web/scripts/e2e-owned-processes.mjs`). On a busy computer that is too short. The test then fails, and each test after it runs without an engine.
- A page key pressed within about 20 ms after a click on the X of a letter goes into the saved draft: "hello" becomes "hello j". With a slow save the time is longer. The key after X belongs to the page (`lib/keys/letterFocus.ts`, `wordsOnAButton`; `features/compose/ComposeHost.tsx`).
