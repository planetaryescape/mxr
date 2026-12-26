# How mxr handles mail

The daemon syncs mail from existing accounts into SQLite. Clients share that
local state and the same mail operations. You can search from the CLI, open a
thread in the TUI and act on it through MCP without syncing each client.

## Follow a request

1. The CLI, TUI, web bridge and MCP use the [protocol](core/protocol/src/lib.rs)
   for daemon requests. [mxr-sdk](sdks/rust/src/lib.rs) handles the
   connection. It is also the Rust SDK: the TUI uses only its public API. Keep screen layout and other client-specific choices in the client. See [SDKs](sdks/README.md) for the full client SDK layout.
2. The [daemon handler](core/daemon/src/handler/mod.rs) dispatches requests.
   Keep core mail operations, mxr platform features and administrative tasks
   distinct in the protocol. A reusable workflow belongs in the daemon.
3. [mxr-core](core/core/src/lib.rs) defines shared mail types and
   [provider traits](core/core/src/provider.rs). Adapters translate provider
   data into those types. [mxr-sync](core/sync/src/lib.rs) coordinates
   updates to the store and search index.
4. [mxr-store](core/store/src/lib.rs) keeps the local source of truth in SQLite.
   [mxr-search](core/search/src/lib.rs) can rebuild its lexical index from
   stored mail. Optional semantic search improves recall with local embeddings.
   It indexes extracted text, and reads scanned PDFs with OCR when the local
   tools exist. Keep exact lexical matches available
   independently of semantic indexing.

## Find the handler for a change

| Change | Start here |
| --- | --- |
| Classify reads, drafts, sends and destructive operations | [request_policy.rs](core/daemon/src/handler/request_policy.rs) |
| Identify a request kind, account ID or account key | [request_metadata.rs](core/daemon/src/handler/request_metadata.rs) |
| Convert rule conditions and actions to and from form fields | [rule_forms.rs](core/daemon/src/handler/rule_forms.rs) |
| Watch changes in contact frequency or suggest a send time | [cadence.rs](core/daemon/src/handler/cadence.rs) |
| Rebuild, list or inspect stored mail decisions | [decision_log.rs](core/daemon/src/handler/decision_log.rs) |
| Export a thread or search results | [exports.rs](core/daemon/src/handler/exports.rs) |

### Keep shared work below the commands that use it

- [Arrival placement](core/daemon/src/handler/arrival_placement.rs) uses
  [sender context](core/daemon/src/handler/sender_context.rs) to classify
  mail. The assessment worker and the arrivals view can both use it.
- [Mailbox account selection](core/daemon/src/handler/mailbox_accounts.rs)
  distinguishes enabled accounts from cached accounts. Check client access
  in [account scope](core/daemon/src/handler/account_scope.rs).
- [Draft content](core/daemon/src/handler/draft_content.rs) and
  [sender selection](core/daemon/src/handler/draft_sender.rs) serve both
  preview and send. After acceptance, [send recovery](core/daemon/src/handler/send_recovery.rs)
  uses [Sent filing](core/daemon/src/handler/sent_mail.rs).
- [Sweep jobs](core/daemon/src/handler/sweep_job.rs) connect selection to
  mutations. [Desk undo](core/daemon/src/handler/desk_undo.rs) restores
  the state saved by the command.
- Done in a mode commits locally first. The
  [push loop](core/daemon/src/handler/provider_push.rs) then
  [tells the mail server](docs/blueprint/04-sync.md#changes-made-in-a-mode-reach-the-mail-server-from-a-queue).

## Check dependency direction

The [root manifest](Cargo.toml) defines both the workspace and the `mxr`
package. Its [binary](core/daemon/src/main.rs) and [library](core/daemon/src/lib.rs)
live under `core/daemon/`. Use `-p mxr` for daemon tests.

```sh
scripts/check_architecture_boundaries.sh --layers
```

Layer zero contains crates with no workspace dependencies. Each higher layer
can depend only on lower layers. The [boundary check](scripts/check_architecture_boundaries.sh)
reads Cargo manifests, checks for cycles including build and test dependencies,
and enforces the allowed edges for individual crates. Run it without
`--layers` for the normal check. Keep the allowed edges there so the diagram
and checks use the same inputs.

Run `node scripts/check-rust-module-paths.mjs` to check explicit imports
between the daemon’s top-level handler modules. The check groups nested files
under their parent and follows `super::` and `crate::handler::` paths.
It skips test modules and does not expand macros or resolve glob imports.
If two commands need each other, extract the operation both use or move
coordination to the caller.

For the web and Raycast source trees, install the web dependencies with
`npm --prefix clients/web ci` and run `npm --prefix clients/web run lint:cycles`.
This checks runtime imports and ignores type-only imports.

## Design decisions

- [Architecture decisions](docs/blueprint/01-architecture.md) explain the daemon, companion processes, and transport seam.
- [Search design](docs/blueprint/05-search.md) explains why lexical search and semantic recall have separate guarantees.
- [Activity log design](docs/activity-log.md) explains which local history the daemon records and why.
