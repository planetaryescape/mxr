# The terminal app clears a sender without the preview that it showed

**Status:** open · **Severity:** low · **Found:** 2026-12-26 (review of #1514)

The unsubscribe window in the terminal app counts the newsletters that it has
loaded. The `e` key then sends `UnsubscribePurge` with `preview_token: None`
(`core/tui/src/runner.rs`), so the daemon selects the mail again. The action
can archive newsletters that the window did not count: mail that is not loaded,
or mail that arrived after the window opened.

The web app and the iPhone app ask for a preview first, show its count, and
commit its token. The terminal app must do the same: ask for a preview when the
window opens, show that count, and send the token.
