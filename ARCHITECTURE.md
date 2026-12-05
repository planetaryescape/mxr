# Architecture

mxr keeps mailbox state in SQLite. The daemon owns mail workflows and provider access. The CLI, TUI, web bridge, and MCP expose shared workflows through the daemon protocol.

- [Architecture decisions](docs/blueprint/01-architecture.md) explain the daemon, companion processes, and transport seam.
- [Cargo](Cargo.toml) defines the workspace. [CI checks](scripts/check_architecture_boundaries.sh) enforce crate boundaries.
- [The protocol](crates/protocol/src/lib.rs) defines the IPC contract. [The provider traits](crates/core/src/provider.rs) define provider capabilities.
- [Search design](docs/blueprint/05-search.md) explains why lexical search and semantic recall have separate guarantees.
- [Activity log design](docs/activity-log.md) explains which local history the daemon records and why.
