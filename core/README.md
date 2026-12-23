# Core Rust crates for mxr

This directory holds the Rust daemon, provider adapters, local storage, search index, protocol, and built-in terminal tools for [mxr](../README.md). Every crate keeps its `mxr-*` package name in [the root Cargo manifest](../Cargo.toml).

Standalone email libraries with no daemon dependency stay in `packages/`. Client SDKs stay in [sdks/](../sdks/README.md). First-party graphical clients stay in [clients/](../clients/README.md).

## Key layers in this directory

- `core/daemon/` holds the `mxr` root package binary and library. It dispatches requests, runs sync loops, and serves clients.
- `core/core/`, `core/protocol/`, `core/transport/`, and `core/config/` define mail types, IPC frames, wire transports, and settings.
- `core/store/`, `core/search/`, `core/semantic/`, and `core/sync/` own SQLite storage, lexical search, optional local embeddings, and mailbox sync.
- `core/provider-*` crates adapt Gmail, Outlook, IMAP, JMAP, POP3, SMTP, and the fake test provider into the internal mail model.
- `core/cli/`, `core/tui/`, `core/mcp/`, and `core/web/` expose the command line, terminal UI, MCP server, and local HTTP bridge.

## Check crate boundaries and daemon tests

Run these commands from the repository root to check dependency direction and daemon unit tests.

```bash
scripts/check_architecture_boundaries.sh --layers
node scripts/check-rust-module-paths.mjs
scripts/cargo-test --locked -p mxr --lib
```

Read [Architecture](../ARCHITECTURE.md) for the request flow from client to provider.
