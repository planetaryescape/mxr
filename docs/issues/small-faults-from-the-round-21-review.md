# Small faults that the round 21 review found

**Status:** open · **Severity:** polish · **Found:** 2026-12-27 (review of the web app at `0a4538091`)

These lose no mail. They wait for a small pull request after #1498.

- If a discard or a delete of a draft fails, "Not sent … Retry" is already gone, but the letter is still not sent. mxr says why the discard failed, and the letter stays (`features/compose/useComposeSession.ts`, `discardDraft`, and `features/drafts/DraftsRoute.tsx`, `onMutate`). Take the message away only after the engine says yes, and keep Retry off until then.
- Two newer errors remove the first "Not sent. Retry" (`components/ui/sonner.tsx`, which keeps two failures). The letter stays in Drafts, without its last words.
- After Esc in "More send options" or "Writing options", the button of the menu has the focus, so Space opens the menu again. Other signs go into the letter.
- After a failed send, if you open the letter from Drafts, the words since the last good save are not in it. `r` on the email brings them back. See `unsaved-letter-text-lost-on-reload.md`.
- Retry in one tab, after another tab deleted the draft, says "Choose which text to keep first" and shows no text to choose. Nothing is sent.
