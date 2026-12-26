# Small faults that the round 18 review found

**Status:** open · **Severity:** polish · **Found:** 2026-12-26 (review of the web app at `f894e68ed`)

None of these lose mail or act on the wrong email. They wait for a small pull
request after #1498.

## Sending

- mxr stops during the countdown and starts again. The email goes out, but the page does not say so (`core/daemon/src/loops.rs`, `process_due_scheduled_sends`).
- After a reload in the countdown, Reply on the same email opens an empty letter and does not say that a reply is on its way.
- After a reply, a row in Messages showed its old text for some seconds. Seen once.

## Rich text

- A typed `- [ ] buy milk`, or a list item that starts with `[x]`, arrives as a checkbox. The letter shows the signs.

## Undo

- mxr reads the old snooze times before it sets new ones. If that read fails, Undo puts the email in the Inbox and does not say that the old time was lost (`features/mail-actions/mailActionRequests.ts`).

## Layout

- At a width of 360 px, 8 px of a long address in Drafts are cut.
