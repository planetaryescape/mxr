# Small faults that the round 23 review found

**Status:** open · **Severity:** polish · **Found:** 2026-12-27 (review of the web app at `5414e7efe`)

These lose no mail. They wait for a small pull request after #1498.

- A forward that you close to Drafts opens there as "This draft has an HTML body" and cannot be edited, in every editor. 0.6.398 does this too. The saved draft has no note of its own next to the original (`core/web/src/lib.rs`, `html_draft_not_editable`; see also `compose-stored-forward-source.md`).
- Some sample emails give a wrong size for their attachment, so a forward of them says "mxr can't do that here". Real mail is not affected (`core/provider-fake`).
- Close ⌘K with Escape after you opened it from the Search field or from "Find a setting". The cursor does not go back to the field, so the next letters are page keys. 0.6.398 does this in Search too.
- In Plain text, a forward opens with no empty line above the original, so a note at the top becomes "FYI---------- Forwarded message". 0.6.398 does this too.
- In Plain text, a change to the original of a forward gives an error that starts with "Invalid frontmatter". Use plain words and say how to get the original back (`core/compose/src/forward.rs`).
- In a new letter window, ⌘K does not open, and Escape closes the letter.
- After a discard that fails, "Not sent" goes away.
