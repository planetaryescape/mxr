# A joined sync can report idle before it starts

**Status:** open · **Found:** 2026-12-11, checked at `origin/main` `995c2327c` · **Severity:** low

When two sync requests for one account overlap, the second one can see the account as idle before the first one has started. A client that waits for the sync then reports "synced" too early. The daemon still runs the sync, so no mail is lost. The client only reports completion and reloads too soon.

## How it happens

1. Request A claims the account in memory (`AppState::claim_background_sync`, `crates/daemon/src/state.rs:1956`).
2. Before A writes `sync_in_progress = true` to the store (`crates/daemon/src/handler/diagnostics/mod.rs:1558-1567`), request B arrives. B cannot claim the account, so it returns `joined` immediately (`diagnostics/mod.rs:1532-1545`).
3. B's client polls the account's status. Both status requests build it with `account_sync_status`, which reads `sync_in_progress` only from the stored runtime row (`crates/daemon/src/handler/status_helpers.rs:677`):
   - `GetSyncStatus` (`GET /api/v1/mail/sync/status`), through `build_account_sync_status` (`status_helpers.rs:69-96`).
   - `GetStatus`, through `collect_status_snapshot` (`status_helpers.rs:12`). The CLI's `wait_for_sync_targets` polls this one when no account is named (`crates/cli/src/commands/sync_cmd.rs:644-679`).

   Neither looks at the in-memory claim, so both still show the previous `sync_in_progress = false`.
4. The client counts the account as refreshed and stops waiting.

The window is one store write long. Every client that waits on sync status can hit it: the Raycast Sync Now command and action, Raycast Copy Latest Code, and the CLI's `wait_for_sync_targets` (`crates/cli/src/commands/sync_cmd.rs:442`).

## Fix

Make the status report accepted work. `account_sync_status` should report `sync_in_progress = true` while the account has a queued or running background sync in `state.sync_runs`, as well as when the stored row says so. Fixing it there covers both `GetSyncStatus` and `GetStatus`. A sync that finishes before the first poll must still read as done, so clients must not require that they see `true` first.

Add a daemon test that holds the claimant between the claim and its status write, sends a second `SyncAll`, and checks that both `GetSyncStatus` and `GetStatus` report the sync as in progress.

Raised by review on PR #1186.
