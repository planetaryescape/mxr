# mxr Blood SDK (`mxr_sdk`)

`mxr_sdk` is a native Blood client library for the [mxr](../../README.md) mail daemon. It speaks the framed daemon IPC protocol directly over Unix domain sockets and loopback TCP with zero external packages and zero FFI.

## Transport and discovery match the Rust SDK

The client speaks 4-byte big-endian length-prefixed UTF-8 JSON frames capped at 16 MiB, as defined in [sdks/ipc-schema.json](../ipc-schema.json) and [crates/protocol/src/lib.rs](../../crates/protocol/src/lib.rs). It never spawns the `mxr` CLI binary and carries no HTTP bridge code.

`mxr_sdk.discover_target` resolves the daemon endpoint in the same order as `mxr-sdk` in Rust:

1. `MXR_DAEMON_ADDR` when set (`unix://<path>` or `tcp://<host:port>`). For `tcp://`, the client reads the bearer token from `MXR_DAEMON_TOKEN`, `MXR_DAEMON_TOKEN_PATH`, or `<config_dir>/daemon-token`, then sends `Authenticate` before `DeclareClient`.
2. Saved paired remote selection in `<config_dir>/client-connection.json`. Blood's TLS stack is pre-alpha and unaudited, so `mxr_sdk` returns `MxrError.UnsupportedTransport` instead of using unaudited TLS or connecting to the wrong local daemon. Set `MXR_DAEMON_ADDR` to target a local daemon explicitly.
3. The local Unix socket at `MXR_SOCKET_PATH`, or the platform default (`~/Library/Application Support/<instance>/mxr.sock` on macOS, `$XDG_RUNTIME_DIR/<instance>/mxr.sock` on Linux). Set `MXR_INSTANCE` or pass an instance name to target a non-default profile.

## Handshake, workspace safety, retries, and events

Every new connection sends `DeclareClient` with protocol version 39 and checks the daemon identity against the compatible range (36 through 39). Incompatible daemons fail with `MxrError.IncompatibleProtocol`.

Call `pin_workspace()` or pass `expected_workspace` in `ConnectOptions` to attach `expected_workspace` to every frame. If the daemon workspace changes, the SDK closes or rejects the call with `MxrError.WorkspaceConflict`.

Safe reads (including `dry_run: true` previews) reconnect and retry once on a transient disconnect or retryable daemon error. Mutations never retry.

The client buffers unsolicited daemon events that arrive during a request in FIFO order. Call `poll_event(timeout_ms)`, `next_event()`, or `drain_events()` to read them, or call `open_event_stream()` to open a dedicated read-only event connection.

## Usage

```blood
provide { std.sys.Host } {
    let client = mxr_sdk.connect(.None)?
    defer client.close()

    let status = client.status()?
    let runway = client.get_todo_runway(.None, false)?
    let now = client.get_now(.None)?
    let results = client.search("is:unread", 20u32, 0u32, .None)?
    let body = client.get_message_body(results.rows[0].message_id)?
    let text = body.readable_text()
}
```

## Operations

- Daemon and workspace: `ping`, `daemon_identity`, `status`, `workspace`, `pin_workspace`, `verify_workspace`
- Mail reads: `list_accounts`, `search`, `get_thread`, `get_message_body`, `list_drafts`, `get_now`, `resolve_time`
- To-dos: `get_todo_runway`, `set_todo_state`, `schedule_todo`, `update_todo`, `correct_todo`, `create_todo`
- Mail actions: `archive_messages`, `read_and_archive_messages`, `trash_messages`, `set_messages_read`, `set_messages_starred`, `undo_mutation`, `snooze_message`, `snooze_message_phrase`, `unsnooze_message`, `move_message`
- Events: `poll_event`, `next_event`, `drain_events`, `open_event_stream`

## Check locally

Run the check script from the repository root on a host with Blood `0.0.19` and `mxr` installed:

```bash
bash scripts/check-blood-sdk.sh
```

The script typechecks and lints `mxr_sdk`, `mxr_sdk_live_test`, and `todos_native`, and runs the Blood unit and mock-socket test suite. It then starts an isolated `mxr daemon --foreground --no-bridge` process to prove live UDS communication without the HTTP bridge. GitHub Actions Linux runners do not ship Blood `0.0.19`, so this check runs locally rather than in Linux CI.
