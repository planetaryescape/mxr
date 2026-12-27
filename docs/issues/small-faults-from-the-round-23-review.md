# Small faults that the review rounds 23 to 25 found

**Status:** open · **Severity:** polish · **Found:** 2026-12-27 (review of the web app at `5414e7efe`)

These lose no mail. They wait for a small pull request after #1498.

- In the terminal app and with `mxr drafts edit`, a saved forward still says that it has an HTML body and cannot be edited. The web and Mac apps open it (D308, `core/compose/src/forward.rs`, `stored_source`).
- If you type at once after Enter on a question card of the assistant, the first letter is lost.
- Some sample emails give a wrong size for their attachment, so a forward of them says "mxr can't do that here". Real mail is not affected (`core/provider-fake`).
- In Plain text, a forward opens with no empty line above the original, so a note at the top becomes "FYI---------- Forwarded message". 0.6.398 does this too.
- In Plain text, a change to the original of a forward gives an error that starts with "Invalid frontmatter". Use plain words and say how to get the original back (`core/compose/src/forward.rs`).
- In a new letter window, ⌘K does not open, and Escape closes the letter.
- After a discard that fails, "Not sent" goes away.
- In Plain text, the cursor goes to the start of the letter after you add a snippet or a signature, or accept a draft from the assistant (`features/compose/codemirror/CodeMirrorComposeEditor.tsx`). In a reply that has text, the cursor is at the end.
- When a new letter opens slowly (3 s), the letters that you type wait for it, but Tab does not. An address, Enter, Tab and a subject then all go into To.
- After a click on a message such as "Starred" while the `/` search is open, the search text is selected, so the next word replaces it.
- In Rich text, "Bullet list" does nothing in a forward after Select all. It works when the cursor is in the note.
- In Rich text, Select all, copy and paste in a forward puts a second copy of the original in the note. The original below stays as it was.
- After you accept a draft from the assistant in a letter with a signature, the cursor is after the signature.
- If you click Cc or Bcc and type within about 40 ms, the first letter goes to To. mxr then does not send, because the address is wrong.
- You cannot open or read a scheduled letter in Drafts.
- After Undo of an archive of 29 messages in 27 conversations, the message says 27.
- In the Mac app, one Escape sometimes does not close a reply after full screen and Send later. The words stay in the letter. It is not clear if the test tool causes it.
