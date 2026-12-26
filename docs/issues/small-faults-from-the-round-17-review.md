# Small faults that the round 17 review found

**Status:** open · **Severity:** polish · **Found:** 2026-12-26 (review of the web and Mac apps at `b4e4e7643`)

None of these lose mail or act on the wrong email. They wait for a small pull
request after #1498.

## Rich text

- A table that you paste becomes one line, and its cells run together ("CityCostBath40").
- Two numbered lists with nothing between them become one list after you change the editor.
- The copy of a sent letter shows the signs of its formatting (`**Pat**`) until the mail service sends its own copy back (`core/daemon/src/handler/sent_mail.rs`, `sent_body_parts`).

## Messages after an action

- "Archive now" in Archive recovery closes the window and says nothing. `u` then says "Nothing to undo".
- "Press u to undo what changed" stays after the undo, and its button does nothing (`features/mail-actions/mutationFailure.ts`).
- In the Mac app, each file saved within five seconds adds its whole name to one message. Many long names cover the list (`features/desktop/downloads.ts`). Show the count and the first names.

## Layout

- A long attachment name is cut in a narrow window, and with four files the type and size go to a second line (`features/thread/AttachmentActions.tsx`).
- "Needs a look · Google… · Plausible, Strava · +10 more, 34 routine" on Now can read as 13 things that need a look. The line above it says one (`features/now/NowRows.tsx`).
