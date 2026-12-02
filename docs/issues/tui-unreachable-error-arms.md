# TUI drops the error if the From field fails to parse again

## Where

`crates/tui/src/app/compose_helpers.rs` and `crates/tui/src/compose_flow.rs` parse `fm.from` again after draft validation.

## Problem

If the second parse fails, the TUI treats the draft as if it had no From override.

## Smallest fix

Carry the parsed From address through the draft type so the TUI parses it once.
