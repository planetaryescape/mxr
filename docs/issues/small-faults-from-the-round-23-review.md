# Small faults that the review rounds 23 to 31 found

**Status:** open · **Severity:** polish · **Found:** 2026-12-27 (review of the web app at `5414e7efe`)

These lose no mail. They wait for a small pull request after #1498.

- In the Mac app, one Escape sometimes does not close a reply after full screen and Send later. The words stay in the letter. It is not clear if the test tool causes it.
- Once in five tries, a tab that closed at the moment the send countdown appeared left the letter unsent in Drafts, with no message. The other four tries were right, and the letter was not lost.
