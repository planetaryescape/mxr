# `is_bidi_control` exists twice

**Status:** open · **Found:** review of #1101 · **Severity:** nice-to-have

`crates/core/src/text.rs` and `crates/tui/src/ui/sanitize.rs` each have a private
`is_bidi_control` with the same body (checked on `origin/main` at `1ab87efd6`). If one list
of bidi characters changes, the other can stay behind.

## Smallest fix

Make the `mxr_core::text` function `pub`, and import it in the TUI.
