# Small faults that the round 23 review found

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
