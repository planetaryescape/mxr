# mxr SDK Conformance Suite

This directory holds the cross-SDK behavioural conformance suite for [mxr](../../README.md). Each SDK driver speaks line-delimited JSON over `stdin` and `stdout`. Any language SDK can run the same suite against the real `mxr` daemon and fault-injecting proxies.

## What the suite tests

The runner starts an isolated temporary `mxr` daemon with the fake provider, direct Unix IPC socket, and local HTTP bridge enabled. It also starts fault-injecting HTTP/SSE and framed IPC proxies on demand.

The suite covers 15 test cases across 8 behavioural areas:

| Area | Cases | Transports | What it verifies |
| --- | --- | --- | --- |
| Discovery | `discovery.local_connect`, `discovery.own_host_selection`, `discovery.selection_changed` | `http`, `ipc` | Profile discovery, own-host selection over local socket or bridge, and `selection_changed` rejection when `client-connection.json` changes. |
| Protocol | `protocol.compatible_accepted`, `protocol.mismatch_rejected` | `http`, `ipc` | Compatible protocol acceptance and mismatch rejection against a proxy advertising protocol version 1. |
| Workspace | `workspace.pin_and_conflict` | `http`, `ipc` | Workspace identity pinning and `workspace_conflict` rejection when the served workspace changes. |
| Retry safety | `retry.safe_read_retries_transient`, `retry.mutation_never_retries` | `http`, `ipc` | Safe reads retry after transient failure. Mutations never retry and arrive at the proxy once. |
| Auth refresh | `auth.http_401_refresh_dedup` | `http` | Concurrent requests hitting HTTP 401 after bearer token rotation share one refresh call. |
| Timeouts and cancellation | `timeout.request_timeout_enforced`, `timeout.request_cancellation` | `http`, `ipc` | Stalled requests time out cleanly, subsequent requests recover, and caller cancellation aborts promptly. |
| Live events | `events.live_reconnect_lag_unknown` | `http`, `ipc` | Live event delivery, automatic reconnect after connection drop, lag or reset notification, and tolerance of unknown future event variants. |
| Core roundtrips | `roundtrip.mail_read_and_search`, `roundtrip.label_and_archive_workflow`, `roundtrip.attachment_download` | `http`, `ipc` | Real daemon status, accounts, threads, message body, search, label creation, archive preview/submit/wait, and SHA-256 verified attachment download. |

## Run the suite

Run all bundled drivers from the repository root:

```bash
bash scripts/check-sdk-conformance.sh
```

List all test cases:

```bash
node sdks/conformance/runner.mjs list
```

Run one driver directly:

```bash
node sdks/conformance/runner.mjs run --driver "node sdks/conformance/drivers/ts-http.mjs"
node sdks/conformance/runner.mjs run --driver "node sdks/conformance/drivers/ts-ipc.mjs"
swift build --package-path sdks/conformance/drivers/swift-driver -Xswiftc -warnings-as-errors
node sdks/conformance/runner.mjs run --driver "$(swift build --package-path sdks/conformance/drivers/swift-driver --show-bin-path)/MxrSwiftHTTPDriver"
node sdks/conformance/runner.mjs run --driver "$(swift build --package-path sdks/conformance/drivers/swift-driver --show-bin-path)/MxrSwiftIPCDriver"
```

Filter by case ID substring or emit JSON output:

```bash
node sdks/conformance/runner.mjs run --driver "node sdks/conformance/drivers/ts-http.mjs" --filter retry --format json
```

## Bundled drivers

- `drivers/rust/` tests the Rust `mxr-sdk` crate over direct IPC using its public API only.
- `drivers/ts-http.mjs` tests the TypeScript `mxr-sdk` package over HTTP and SSE.
- `drivers/ts-ipc.mjs` tests the TypeScript `mxr-sdk/node` entrypoint over direct framed IPC.
- `drivers/blood/` tests the Blood `mxr_sdk` package over direct framed IPC using its public API only.
- `drivers/swift-driver/` builds `MxrSwiftHTTPDriver` (`MxrCore` + `MxrHTTP`) and `MxrSwiftIPCDriver` (`MxrCore` + `MxrIPC`) using only public `MxrSDK` APIs on macOS.

## Driver protocol

A driver is any executable or script. It reads one JSON request object per line from `stdin` and writes one JSON reply object per line to `stdout`. Write diagnostic logs to `stderr` only.

Successful reply:

```json
{"ok": true, "result": {}}
```

Error reply:

```json
{"ok": false, "error": "human readable message", "error_code": "workspace_conflict"}
```

### Normalized error codes

Map SDK errors onto these stable `error_code` values:

| `error_code` | Meaning |
| --- | --- |
| `selection_changed` | Saved selection in `client-connection.json` changed after connect. |
| `protocol_mismatch` | Remote daemon or bridge protocol range is incompatible. |
| `workspace_conflict` | Pinned workspace does not match the active daemon workspace. |
| `timeout` | Request exceeded its timeout budget. |
| `cancelled` | Caller cancelled the in-flight request. |
| `unauthorized` | The daemon or bridge rejected the credentials or bearer token. |
| `network_error` | Transport or socket failure. |
| `daemon_error` | Daemon refused the request with an application error. |

### Operations

1. `{"op": "capabilities"}`
   Return `{ "name", "version", "language", "transports": ["http" | "ipc"], "features": { "selection_discovery", "own_host_selection", "token_refresh", "cancellation", "live_events", "archive_workflow", "attachments" } }`.
2. `{"op": "connect", "transport": "http" | "ipc", "use_discovery"?: true, "config_dir"?: "...", "socket_path"?: "...", "bridge_url"?: "...", "token"?: "...", "auto_local_token"?: true, "workspace"?: {...}, "timeout_ms"?: 10000, "max_retries"?: 2, "check_protocol"?: true}`
   Open a client or session using the SDK under test. Return `{ "connected": true, "kind": "local" | "remote", "own_host": boolean, "workspace": {...} | null, "protocol_version": number | null }`.
3. `{"op": "pin_workspace", "workspace": {"workspace_id": "...", "recovery_generation": "..."}}`
   Bind subsequent calls to `workspace`. Return `{ "pinned": true }`.
4. `{"op": "status"}`
   Call daemon status. Return `{ "ok": true, "protocol_version": number | null }`.
5. `{"op": "safe_read", "timeout_ms"?: number}`
   Run a safe read (`Count` for `is:inbox`). Return `{ "count": number }`.
6. `{"op": "concurrent_reads", "count": number}`
   Run `count` safe reads concurrently (HTTP drivers). Return `{ "succeeded": number }`.
7. `{"op": "mutation", "name": string, "timeout_ms"?: number}`
   Run a non-idempotent mutation (`CreateLabel`) with default retry settings. Return `{ "created": true }`.
8. `{"op": "cancel_read", "cancel_after_ms": number}`
   Start a read (`Count`) and cancel it after `cancel_after_ms`. Return an error with `error_code: "cancelled"`.
9. `{"op": "read_mail_roundtrip"}`
   List accounts, list threads, read one thread and its first message body, search `is:inbox`, and find one message with an attachment. Return `{ "accounts", "threads", "body_len", "search_hits", "sample_message_id", "attachment_message_id", "attachment_id" }`.
10. `{"op": "archive_workflow", "message_id": string}`
    Run archive preview, submit, and wait. Return `{ "accepted": boolean, "running": boolean, "completed": boolean, "operation_id": string }`.
11. `{"op": "download_attachment", "message_id": string, "attachment_id": string}`
    Download and verify an attachment. Return `{ "filename", "length_bytes", "sha256" }`.
12. `{"op": "collect_events", "until_event": string, "timeout_ms": number}`
    Subscribe to live events (and send `Ping` once subscribed for IPC drivers), collect events until `until_event` arrives or `timeout_ms` elapses, then close the stream. Return `{ "events": [{"type": "..."}], "saw_reconnect": boolean, "saw_lag_or_reset": boolean, "saw_unknown": boolean }`.
13. `{"op": "disconnect"}` and `{"op": "teardown"}`
    Close active connections. Exit cleanly after `teardown`.

## Add a new language driver

To add a driver for Swift, Blood, Python, or Go:

1. Create `sdks/conformance/drivers/<lang>/` or `sdks/conformance/drivers/<lang>.<ext>`.
2. Implement the 13 JSON-lines operations above using only the public API of your SDK.
3. Declare only the transports (`"http"` and/or `"ipc"`) and features your SDK supports in `capabilities`.
4. Run `node sdks/conformance/runner.mjs run --driver "<your command>"` and verify that all applicable cases pass.
5. Add your driver to [`scripts/check-sdk-conformance.sh`](../../scripts/check-sdk-conformance.sh).
