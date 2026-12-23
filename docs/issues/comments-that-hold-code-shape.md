# Comments that hold code shape

The delete-comment sweep kept some comments only because deleting them changes the code or trips a lint. Each one points at code whose shape should change, so the comment can go.

## Clippy

- `core/daemon/src/handler/account_config.rs`, the default-account `if`/`else if`: both branches set `default_account`. Without the comment, `clippy::if_same_then_else` fires. Merge the two conditions into one.
- `core/daemon/src/activity/mod.rs`, the `match write_entry_returning_id(...)` with an empty `None` arm: without the comment, `clippy::single_match` fires. Use `if let Some(id)`.
- `core/config/src/logging.rs`, `Drop for Record`: the nested `if` holds only another `if`. Without the comment, `clippy::collapsible_if` fires. Collapse the conditions.
- `core/tui/src/app/mod.rs`, `App::set_connection_state`: same `collapsible_if` case. See also `tui-connection-modal-matched-by-title.md`.

## Formatters

rustfmt or oxfmt reflows code when these go. The slice issues list them:

- `daemon-handler-comments-that-hold-rustfmt-formatting.md`
- The kept comments in `core/compose/src/lib.rs` (`build_draft_file`), `core/mail-parse/src/arrival.rs`, `core/sync/src/engine.rs`, `core/export/src/mbox.rs`, `core/reader/src/html.rs`, `core/rules/src/condition.rs`, `core/web/src/tests.rs`, `core/store/src/sync_cursor.rs`, `clients/web/src/features/messages/MessagesRoute.tsx`, `clients/web/scripts/gen-bridge-types.mjs`, `site/astro.config.mjs` and `scripts/check-npm-audit.mjs`.

Delete each comment together with the reshape that makes it unnecessary, then lower the ratchet.
