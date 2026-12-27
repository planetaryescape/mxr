# Small faults that the review rounds 23 to 31 found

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
- If a search box or the help is open and you click Undo of an archive, the box closes, and the next words can act on mail. 0.6.398 does the same. Only Undo of a send needs the box closed.
- In Plain text, a paragraph that starts with words between `<` and `>`, such as `<address>`, loses its Markdown in the formatted email. All the words arrive.
- In the note of a forward, crossed-out text and tables arrive as signs, and a web address is not a link in the formatted part. A new letter sends them correctly. `render_fragment` uses other options than `render_markdown`. A change must still open the drafts that are saved now (D308).
- If you change a letter from Rich text to Plain text and then put it inside typed HTML, the formatted email can show a sign as a number, such as `&#0042;`.
- In Rich text, a web address that touches other signs with no space, such as `_5https://a.b/c.x_]`, can show signs as numbers in the formatted email.
- In Rich text, bold or italics that touch `<` or `>` are lost in the formatted email. All the words arrive.
- Once in five tries, a tab that closed at the moment the send countdown appeared left the letter unsent in Drafts, with no message. The other four tries were right, and the letter was not lost.
- In Plain text, if the cursor was at the very start of the letter, the words typed after Undo of a send go to the end. Rich text puts them at the start.
- With two sends that wait, Undo of one leaves its letter in Drafts, by design. If the engine answers within a second, the words that you type next go nowhere, and no message says so.
- After a reload during the countdown, Undo says "The message is in Drafts" and opens no letter. The next keys then act on the page (`features/compose/session/resumeSend.ts`).
- A double click on Undo of a send opens the email that lies under the message box, and marks it as read.
- After a click on the age of your mail in the bottom line, with a reply open, the first letters go to the box that opens.
- A letter that opens from Drafts after a reload has its cursor at the start in Rich text, and at the end in Plain text.
- In Rich text, a link to `localhost:3000` becomes `https://localhost:3000`.
- If you open Snooze, the More menu or the account menu before a letter is back after Undo of a send, that box stays over the letter. The first Escape then closes the letter (`closeBoxes` in `state/modalStore.ts`).
- If you type after Undo of a send and then click Compose before the letter is back, the words go into To of the new letter.
- A search that you type while a letter comes back is split: the first letters are in the search, the rest in the letter.
- The side list gets narrower when you drag the edge of the window past the narrow limit and back. 0.6.398 does this too (`hooks/useResizableSidebar.ts` saves the width while the window still grows).
- If you drag the edge of a closed side list, it stays closed, but its saved width changes. 0.6.398 does this too.
- If you type across the 20 second limit after Undo of a send, the letter gets the words from before the limit. The end of that sentence is lost, and no message says so. The same happens to words that you type just after a late answer.
- If a letter comes back more than 20 seconds after Undo of a send, it takes the cursor from an open search or from ⌘K.
- If mxr says "Too late to stop it" within a second, the words that you type next go nowhere, and no message says so.
- With two sends, if you undo both and the first is too late, the words that you type while the second letter comes back are lost.
- If another letter is open when a late Undo ends, the message says only "Send cancelled". It does not say that the letter is in Drafts.
- If the code of the ⌘K box comes late, the words that you type before the box opens are lost. They change no mail.
- At 200% zoom (720 by 450 px), the send countdown toast covers the text field of the next letter (`components/ui/sonner.tsx:157`).
- In Sent and All Mail, a new sent letter row shows your own sender name instead of the recipient (`To: <name>`).
- After a reload, Undo of a snooze says "Nothing to undo" because a snooze has no mutation id for `rememberUndo` (`features/mail-actions/mailUndo.ts:298`, `undoMemory.ts:8`). Reloading within 0.6 s of an Archive or Trash can also miss Undo.
