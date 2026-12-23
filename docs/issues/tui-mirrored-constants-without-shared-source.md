# TUI copies values from the web app and the CLI by hand

## Where

- `core/tui/src/ui/assistant_pane.rs`: the slow-step threshold equals `SLOW_STEP_SECONDS` in `clients/web/src/features/assistant/wire.ts`.
- `core/tui/src/ui/updates_peek.rs`: `LONG_FACT`, the email-preview limits and the line patterns copy the web's `UpdateLineRow.tsx` and `emailPreview.ts`.
- `core/tui/src/ui/todo_peek.rs`: field labels and order copy the web's `todoRows.ts` (`FIELD_LABELS`).
- `core/tui/src/theme.rs`: account fills and ink copy the web's `--account-*` tokens.
- `core/tui/src/app/analytics_actions.rs`, `wrapped_window_to_request`: copies `core/cli/src/commands/wrapped.rs` window logic.
- `core/tui/src/app/list_advance.rs`: the next-row rule copies `clients/web/src/lib/listAdvance.ts`.
- `core/tui/src/app/input.rs`: the four-second prefix wait matches the web app.

## Problem

Each value must match another client. Only a comment said so. If one side changes, the clients drift with no failing test.

## Smallest fix

Put each shared value in `core/keymap` or the protocol crate, or add one test per value that reads the web or CLI constant and compares it.
