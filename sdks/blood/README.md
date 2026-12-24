# mxr Blood SDK (`mxr_sdk`)

`mxr_sdk` is a native Blood client library for the [mxr](../../README.md) mail daemon. It speaks the framed daemon IPC protocol directly over Unix domain sockets, loopback TCP, and paired remote WebSockets over TLS (`wss://`).

## Transport and discovery match the Rust SDK

The client speaks 4-byte big-endian length-prefixed UTF-8 JSON frames capped at 16 MiB, as defined in [sdks/ipc-schema.json](../ipc-schema.json) and [core/protocol/src/lib.rs](../../core/protocol/src/lib.rs). It never spawns the `mxr` CLI binary and carries no HTTP bridge code.

Paired remote `wss://` connections use audited operating system TLS through a small C shim ([native/mxr_tls.c](native/mxr_tls.c)): Apple `Network.framework` on macOS, OpenSSL 3 on Linux, and Windows Schannel (`secur32` / `bcrypt`) on Windows. The client upgrades to `/api/v1/remote/ipc` with `Authorization: Bearer <client_id>:<mail_secret>`, verifies `Sec-WebSocket-Accept`, rejects redirects and non-101 responses, masks outgoing frames, and answers server pings.

`mxr_sdk.discover_target` resolves the daemon endpoint in the same order as `mxr-sdk` in Rust:

1. `MXR_DAEMON_ADDR` when set (`unix://<path>` or `tcp://<host:port>`). For `tcp://`, the client reads the bearer token from `MXR_DAEMON_TOKEN`, `MXR_DAEMON_TOKEN_PATH`, or `<config_dir>/daemon-token`, then sends `Authenticate` before `DeclareClient`.
2. Saved paired remote selection in `<config_dir>/client-connection.json`. Before dialing `wss://`, the client checks the local Unix socket for a matching workspace and uses it when running on the same host. Otherwise, it connects to `wss://<origin>/api/v1/remote/ipc` and checks `GetRemoteReady` against the saved `host_id` and workspace.
3. The local Unix socket at `MXR_SOCKET_PATH`, or the platform default (`~/Library/Application Support/<instance>/mxr.sock` on macOS, `$XDG_RUNTIME_DIR/<instance>/mxr.sock` on Linux). Set `MXR_INSTANCE` or pass an instance name to target a non-default profile.

## Handshake, workspace safety, retries, and events

Every new local connection sends `DeclareClient` with protocol version 39 and checks the daemon identity against the compatible range (36 through 39). Paired remote connections send `DeclareClient` and `GetRemoteReady`, then check protocol compatibility, `host_id`, and workspace identity. Incompatible daemons fail with `MxrError.IncompatibleProtocol`.

Call `pin_workspace()` or pass `expected_workspace` in `ConnectOptions` to attach `expected_workspace` to every frame. If the daemon workspace changes, the SDK closes or rejects the call with `MxrError.WorkspaceConflict`.

Safe reads (including `dry_run: true` previews) reconnect and retry once on a transient disconnect or retryable daemon error. Mutations never retry.

The client buffers unsolicited daemon events that arrive during a request in FIFO order. Call `poll_event(timeout_ms)`, `next_event()`, or `drain_events()` to read them, or call `open_event_stream()` to open a dedicated read-only event connection.

## Usage

Depend on `mxr_sdk` with `allow_ffi: true` and provide `mxr_sdk.Tls` at your program root:

```blood
provide { std.sys.Host, mxr_sdk.Tls } {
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
- Mail reads: `list_accounts`, `list_threads`, `count`, `count_with_timeout`, `count_cancellable`, `search`, `get_thread`, `get_message_body`, `list_drafts`, `get_now`, `resolve_time`
- Attachments: `download_attachment`, `upload_attachment`
- Recoverable archive and jobs: `preview_archive`, `submit_archive`, `get_archive_operation`, `wait_for_archive`, `get_job`, `wait_for_job`
- To-dos: `get_todo_runway`, `set_todo_state`, `schedule_todo`, `update_todo`, `correct_todo`, `create_todo`
- Mail actions: `create_label`, `archive_messages`, `read_and_archive_messages`, `trash_messages`, `set_messages_read`, `set_messages_starred`, `undo_mutation`, `snooze_message`, `snooze_message_phrase`, `unsnooze_message`, `move_message`
- Events: `poll_event`, `poll_event_reconnecting`, `next_event`, `drain_events`, `open_event_stream`

## Verification and CI

Run the check script from the repository root on a host with Blood `0.0.22` and `mxr` installed:

```bash
bash scripts/check-blood-sdk.sh
```

The script typechecks and lints `mxr_sdk`, `mxr_sdk_live_test`, `mxr_sdk_conformance_driver`, and `todos_native`, and runs the Blood unit, mock-socket, and mock-WebSocket test suites. It then starts an isolated `mxr daemon --foreground --no-bridge` process for the live UDS check and runs the full 14-case IPC suite in [sdks/conformance](../conformance/README.md). GitHub Actions runs this script in the `Blood SDK (mxr_sdk)` job on Ubuntu 24.04 using a SHA256-verified Blood `0.0.22` toolchain.
