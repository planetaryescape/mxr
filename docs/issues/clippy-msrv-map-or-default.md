# clippy.toml MSRV trails Cargo.toml to defer workspace-wide map_or_default churn

Status: open

`Cargo.toml` sets `workspace.package.rust-version = "1.98"`, while `clippy.toml` remains at `msrv = "1.94"`.

Rust 1.100 enables `clippy::map_unwrap_or` suggestions for `Option::map_or_default`, which stabilized in Rust 1.98. Raising `clippy.toml` to `1.98` during the dependency upgrade PR (#830) flagged roughly 100 pre-existing `.map(...).unwrap_or_default()` call sites across untouched workspace crates and broke CI Clippy on `crates/html-worker/src/supervisor.rs` and other modules. Keeping `clippy.toml` at `1.94` decoupled the dependency migration from a workspace-wide style sweep.

## Done when

- `clippy.toml` sets `msrv = "1.98"` (or matches `workspace.package.rust-version`).
- Workspace Clippy passes on current stable Rust after migrating the `.map(...).unwrap_or_default()` sites in a dedicated cleanup PR.
