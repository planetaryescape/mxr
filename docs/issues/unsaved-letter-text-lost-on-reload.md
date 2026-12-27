# A reload loses the text of a letter that mxr could not save

**Status:** open · **Severity:** high · **Found:** 2026-12-26 (tests of the letter after a crash)

If mxr cannot save a letter, for example because the engine has stopped, a
reload of the page loses the words typed since the last save. Every editor has
this fault, and so does version 0.6.398.

## How to repeat it

1. Open a new message, type a subject and wait until the letter is saved.
2. Block the save requests (`compose/session/update`), or stop the engine.
3. Type some words in the letter. The letter says that it is not saved.
4. Reload the page and accept the warning of the browser.
5. Open the draft from Drafts. The words are gone.

With the save requests open, the same steps keep the words. We tested this with
blocked requests on 0.6.398 and on the redesign (`b4e4e7643`), not with a
stopped engine.

## What protects the text today

- The page saves the letter shortly after each change, when the page is hidden and before it closes.
- The browser asks before it reloads or closes a page with unsaved words.
- The letter shows "Not saved" and a Retry button.

None of these keep the words when the save fails and the page goes away. That
can also happen without a question, for example when the browser or the Mac app
crashes. The only copy is in the memory of the page.

## Likely fix

Keep a copy of the unsaved text in the browser until the engine confirms the
save. `features/compose/session/unfinishedRecipients.ts` already does this for
names in the address fields.

- Key the copy by draft, with the revision that it started from.
- Remove it when the engine confirms the save, after a send and after Discard.
- When the draft opens again and the saved text is different, show both and let the person choose. Never replace newer saved text without a question.
- Treat two tabs with the same draft as two writers.
- Limit the age of a copy, and clear all copies when the person signs out or removes the account, because a letter is private.

## Done when

- The steps above keep the words, in all three editors, for a new message and a reply.
- A letter that was sent or discarded does not come back.
- A copy that is older than the saved draft does not replace it.
