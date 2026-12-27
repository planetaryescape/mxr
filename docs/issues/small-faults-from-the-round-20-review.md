# Small faults that the round 20 review found

**Status:** open · **Severity:** polish · **Found:** 2026-12-27 (review of the web app at `2c4cd8ce6`)

None of these lose mail or act on the wrong email. They wait for a small pull
request after #1498. The faults under "Keys" and "Letters" are in 0.6.398 too.

## Keys

- ⇧⌘↵ "Send and archive" does nothing in Rich text, and mxr says nothing. It works in Plain text and from the menu (`features/compose/tiptap/TiptapComposeEditor.tsx`).
- ⇧⌘C and ⇧⌘B (Cc, Bcc) show nothing in a reply below an email (`features/compose/useComposeSession.ts`, `revealCc`).

## Letters

- After the mail data on the same address is replaced, an old reply cannot be saved, closed or discarded. The message is "Selected workspace changed…". It must say that the reply belongs to earlier mail data, and offer "Copy the text" and "Start again" (`features/compose/session/activeDrafts.ts`).
- Undo can bring a reply back under a different email. Send, press `e`, then Undo twice. The To address is right (`features/compose/ComposeHost.tsx`).
- After Undo of a send in Rich text, the cursor is at the start of the letter. In Plain text it is at the end.

## Web addresses in Rich text

- A link can lose its last sign: `https://x.io/a_b_` links to `https://x.io/a_b`. The words that show are right.
- `Files *.js at https://cdn.x.io/v*/app.js` arrives as `Files _.js at https://cdn.x.io/v_/app.js`. The page and the engine read these italics differently (`features/compose/tiptap/letterMarkdown.ts`).

## Sending

- If you close the tab during the safety check after Send, the browser does not warn, and nothing says that the email did not go. The letter is safe in Drafts (`features/compose/session/useComposeSend.ts`).
- In Focus & reply, a letter with a failed save does not come back after Skip or Leave. Only the message with Retry stays. The same happens in the Inbox when a second letter is already open. The draft misses the last words until Retry.

## Snooze

- After a snooze that changed 3 of 4 conversations, Undo says "4 conversations". The result is right.
