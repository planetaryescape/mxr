# Windows porting seams

mxr does not ship native Windows binaries yet. The Tauri desktop window shell in `apps/desktop/` is cross-platform, while the bundled `mxr-engine` daemon currently targets Unix (macOS and Linux).

The workspace isolates the core OS-specific contracts behind strategy traits so a Windows contributor can add a Windows backend without rewriting daemon mail logic, search, sync, or the web UI.

## Strategy traits already in place

1. Local IPC transport (`crates/transport/src/lib.rs`)
   - Traits: `ServerTransport`, `TransportListener`, `Connector`.
   - Unix implementation: `UdsServerTransport` and `UnixConnector` in `crates/transport/src/uds.rs`.
   - Windows path: add a `NamedPipeServerTransport` and `NamedPipeConnector` under `crates/transport/src/named_pipe.rs` (gated by `#[cfg(windows)]`), extend `TransportAddr` in `crates/transport/src/addr.rs`, and validate it against `crates/transport/src/conformance.rs`.

2. Owner-only private files (`crates/config/src/platform.rs`)
   - Trait: `PrivateFsStrategy` (`write_private_file`, `write_private_file_atomic`, `ensure_private_file`, `ensure_private_dir`).
   - Unix implementation: `UnixPrivateFs` (POSIX `0600` files and `0700` directories).
   - Windows path: replace `FallbackPrivateFs` under `#[cfg(windows)]` with a `WindowsAclPrivateFs` strategy that restricts secret, token, and bridge-state files to the current user SID.

3. Process lifecycle and supervision (`crates/cli/src/platform.rs`)
   - Trait: `ProcessControl` (`current_user_id`, `process_is_alive`, `process_owner_uid`, `process_command`, `terminate_process`, `configure_detached`, `port_owner_description`).
   - Unix implementation: `UnixProcessControl` (`nix::sys::signal::kill`, `ps`, `CommandExt::process_group`, `lsof`/`ss`).
   - Windows path: implement `WindowsProcessControl` under `#[cfg(windows)]` using `OpenProcess`, `TerminateProcess`, `CREATE_NEW_PROCESS_GROUP` / `DETACHED_PROCESS`, and `GetExtendedTcpTable`.

4. Loopback same-user verification (`crates/web/src/platform.rs`)
   - Trait: `LoopbackPeerVerifier` (`verify_same_user`).
   - Unix implementation: `OsLoopbackPeerVerifier` (`/proc/net/tcp` and `/proc/net/tcp6` on Linux, `lsof` client-tuple UID matching on macOS).
   - Windows path: implement `verify_same_user_os` under `#[cfg(windows)]` using `GetExtendedTcpTable` (`TCP_TABLE_OWNER_PID_ALL`) plus process token SID comparison.

## Remaining Unix hotspots to gate or port

- `crates/store/src/workspace_lease.rs`: Unix file-locking and process liveness check for single-writer workspace lease.
- `crates/cli/src/service_manager.rs` and `crates/cli/src/server.rs`: `launchd` and `systemd` service installers plus daemon PID/signal management.
- `crates/html-worker/src/limits.rs`: POSIX `rlimit` resource caps for isolated HTML sanitization.
- `crates/chime-player/`: macOS CoreAudio and Linux ALSA playback (add Windows WASAPI or no-op feature).
- `crates/tui/src/terminal_session.rs`: Unix signal handling for terminal suspension (`SIGTSTP`).
- Release packaging: add a Windows build leg in `.github/workflows/release.yml`, a Windows Tauri bundle (`nsis`/`msi`) in `.github/workflows/desktop-signed.yml`, and Windows Authenticode signing to avoid SmartScreen blocks.
