# Small faults that the round 23 review found

**Status:** open · **Severity:** polish · **Found:** 2026-12-27 (review of the web app at `5414e7efe`)

These lose no mail. They wait for a small pull request after #1498.

- A forward that you close to Drafts opens there as "This draft has an HTML body" and cannot be edited, in every editor. 0.6.398 does this too. The saved draft has no note of its own next to the original (`core/web/src/lib.rs`, `html_draft_not_editable`; see also `compose-stored-forward-source.md`).
- Some sample emails give a wrong size for their attachment, so a forward of them says "mxr can't do that here". Real mail is not affected (`core/provider-fake`).
