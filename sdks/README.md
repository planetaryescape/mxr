# mxr SDKs

This directory holds the client SDKs and shared conformance suite for [mxr](../README.md). Every SDK talks to the same local or paired daemon. Your app can read, search, organise and send mail without writing a sync engine or a search index.

Standalone email libraries (`mail-query`, `mail-threading`, `mail-conformance` and the other crates under `packages/`) stay in `packages/`. They have no dependency on the mxr daemon.

## Package naming and layout

Every SDK uses the same package name in the convention of its language.

| Directory | Package name | Status | Transport | Registry |
| --- | --- | --- | --- | --- |
| [rust/](rust/README.md) | `mxr-sdk` | Active | IPC (UDS, TCP, stdio, paired WSS) | crates.io |
| [typescript/](typescript/README.md) | `mxr-sdk` | Active | HTTP + SSE (`mxr-sdk`), direct IPC (`mxr-sdk/node`) | npm |
| [swift/](swift/README.md) | `MxrSDK` | Active | HTTP + SSE (`MxrHTTP`), IPC UDS + paired WSS (`MxrIPC`) | SwiftPM |
| [blood/](blood/README.md) | `mxr_sdk` | Active | IPC (UDS, loopback TCP, paired WSS) | Blood |
| [conformance/](conformance/README.md) | Shared suite | Active | Cross-SDK verification (IPC and HTTP) | In-repo |

## Wire transport architecture

Two wire surfaces reach the mxr daemon:

1. Direct daemon IPC carries 4-byte length-prefixed JSON frames (up to 16 MiB) defined in [mxr-protocol](../core/protocol/src/lib.rs) and exported in [ipc-schema.json](ipc-schema.json). The [transport layer](../core/transport/src/lib.rs) runs those frames over Unix domain sockets (`unix://`), loopback TCP with a token (`tcp://`), child stdio (`cmd://`) and paired remote WebSockets over TLS (`wss://`).
2. The [HTTP bridge](../core/web/src/lib.rs) serves `/api/v1/*` JSON endpoints, an OpenAPI 3.1 document at `/api/v1/openapi.json` and live daemon updates over Server-Sent Events (`/api/v1/events/stream`) with a WebSocket fallback (`/api/v1/events`). Browsers, Raycast and HTTPS-only runtimes use this surface.

Each SDK selects its transport at compile time or entrypoint time, so callers carry zero dead transport code. In TypeScript, importing `mxr-sdk` or `mxr-sdk/testing` loads only runtime-agnostic Fetch and SSE code with zero `node:*` imports. Importing `mxr-sdk/node` adds Node disk discovery, paired host selection (`connectMxr`), and optional direct framed IPC (`connectMxrIpc` over UDS, loopback TCP, and paired WSS). In Rust, `mxr-sdk` compiles directly against the IPC transport layer and keeps test harnesses behind the `test-util` feature. In Swift, `MxrSDK` splits `MxrCore`, `MxrHTTP`, and `MxrIPC` into separate library products so iOS apps carry zero IPC code.

## Capability matrix

| Capability | Rust (`sdks/rust`) | TypeScript HTTP (`mxr-sdk`) | TypeScript Node IPC (`mxr-sdk/node`) | Swift (`sdks/swift`) | Blood (`sdks/blood`) |
| --- | --- | --- | --- | --- | --- |
| Typed request and reply API | Yes (`ops` + `Mxr::call`) | Yes (OpenAPI-generated routes) | Yes (`IpcRequest` + `ResponseData`) | Yes (`MxrHTTPClient`, `MxrIPCClient`) | Yes (`mxr_sdk.Client`) |
| Protocol compatibility check | Yes (handshake check) | Yes (`checkProtocol`, `isProtocolCompatible`) | Yes (handshake check) | Yes (`MxrProtocol`, handshake check) | Yes (handshake check) |
| Live event stream and reconnect | Yes (`Mxr::events`) | Yes (`events`, `subscribeEvents`) | Yes (`events`, `subscribeEvents`) | Yes (`MxrSSEStream`, `MxrIPCClient.events`) | Yes (`poll_event`, `next_event`, `open_event_stream`) |
| Safe-read retry (mutations never retry) | Yes | Yes (`GET` and `HEAD` only) | Yes | Yes (`MxrHTTP` `GET`/`HEAD` and `MxrIPC` safe reads) | Yes (safe reads retry once, mutations never retry) |
| Workspace pinning and conflict check | Yes (`for_workspace`) | Yes (`workspace`, `createWorkspaceTracker`) | Yes (`forWorkspace`) | Yes (`MxrWorkspaceTracker`, `X-Mxr-Workspace`) | Yes (`pin_workspace`, `expected_workspace`) |
| Local profile and own-host selection | Yes (`Mxr::connect`) | Yes (`connectMxr` in `mxr-sdk/node`) | Yes (`connectMxrIpc`) | Yes (`MxrBridgeDiscovery.connect`, `MxrIPCClient.connect`) | Yes (`discover_target`, own-host UDS fast path, paired `wss://`) |
| High-level attachment transfer | Yes (`download_attachment`, `upload_attachment`) | Yes (`downloadAttachment`, `uploadAttachment`) | Yes (`downloadAttachment`, `uploadAttachment`) | Yes (`MxrHTTP`: `downloadAttachment`, `downloadAttachmentDetails`, `uploadComposeAttachment`; `MxrIPC`: `downloadAttachment`) | Yes (`download_attachment`, `upload_attachment`) |
| Recoverable archive workflow | Yes (`preview_archive`, `submit_archive`, `wait_for_archive`) | Yes (`previewArchive`, `submitArchive`, `waitForArchive`) | Yes (`previewArchive`, `submitArchive`, `waitForArchive`) | Yes (`previewArchive`, `submitArchive`, `waitForArchive`, `MxrArchiveJournal`) | Yes (`preview_archive`, `submit_archive`, `wait_for_archive`) |
| Background job waiting | Yes (`wait_for_job`) | Yes (`waitForJob`) | Yes (`waitForJob`) | Yes (`listJobs`, `getJob`, `waitForJob`) | Yes (`get_job`, `wait_for_job`) |
| In-process test double | Yes (`mxr_sdk::testing::daemon`) | Yes (`mxr-sdk/testing` `createFakeMxrBridge`) | Uses loopback socket or `mxr-sdk/testing` | Yes (`MxrHTTPTransport`, `MxrIPCFrameTransport`) | Mock UDS, TCP, and WebSocket servers in `sdk_tests.blood` |
| Strict local-reads-only mode | Yes (`Builder::local_reads_only`) | No (IPC-only wire command) | Yes (`localReadsOnly: true`) | Yes (`localReadsOnly: true` on `MxrIPC`) | Yes (`ConnectOptions.local_reads_only`) |
| Child stdio transport (`cmd://`) | Yes | No | No | No | No |
| HTTP 401 bearer token refresh dedup | No (IPC uses socket/token auth) | Yes (single-flight refresh) | No (IPC uses socket/token auth) | Yes (`autoLocalToken: true` single-flight refresh) | No (IPC uses socket/token auth) |
| Cross-SDK conformance driver | Yes (`drivers/rust`) | Yes (`drivers/ts-http.mjs`) | Yes (`drivers/ts-ipc.mjs`) | Yes (`drivers/swift-driver`) | Yes (`drivers/blood`) |
| First-party proof apps | TUI, CLI, MCP, web bridge | Web app, desktop app, Raycast extension | Node CLI and backend tools | iOS app (`clients/ios`), `MxrIPCExample` | Native macOS `clients/blood-todos` |

## Intentional wire-surface differences

Some features belong to one wire surface by design:

- `local_reads_only` (`RestrictToLocalReads`) is an IPC connection flag. It is available in Rust `mxr-sdk`, TypeScript `connectMxrIpc`, Swift `MxrIPC`, and Blood `mxr_sdk`, but not on the stateless HTTP bridge.
- Bearer token rotation and single-flight HTTP 401 refresh apply only to the HTTP bridge (`mxr-sdk` and `MxrHTTP`). Local Unix sockets rely on OS file permissions, and loopback TCP authenticates once per connection.
- `uploadAttachment` over HTTP writes through a compose session (`/api/v1/mail/compose/session/attachment`). Over IPC (Rust, TypeScript `connectMxrIpc`, and Blood `mxr_sdk`), `uploadAttachment` speaks the raw `BeginDraftAttachment`, `WriteDraftAttachmentChunk`, and `FinalizeDraftAttachment` frames directly against a saved `Draft`.
- Child process transport (`cmd://`) is available in Rust `mxr-sdk`. TypeScript `mxr-sdk/node` and Blood `mxr_sdk` cover Unix domain sockets, loopback TCP, and paired remote WSS. Swift `MxrIPC` covers Unix domain sockets and paired remote WSS.
- On a paired `wss://` connection, Rust `mxr-sdk` declares an older protocol version when the host needs it. The TypeScript, Swift and Blood SDKs declare only their own version, so a host before IPC protocol 42 closes the connection. Update the host before the app.

## Prove a new SDK

Before shipping a new SDK or adding a major capability, check it against the real daemon and an app that uses only the public API:

1. Generate or bind types from the canonical daemon contract in [mxr-protocol](../core/protocol/src/lib.rs), [ipc-schema.json](ipc-schema.json), or [openapi.json](../site/public/openapi.json).
2. Add a driver under [conformance/](conformance/README.md) and pass all applicable cases for its transport.
3. Build a real client or example using only the public entrypoints (as `core/tui` and [the inbox example](rust/examples/inbox.rs) do for Rust, and `clients/web` and `clients/raycast` do for TypeScript).
4. Add a repository verification script (such as [`scripts/check-mxr-sdk.sh`](../scripts/check-mxr-sdk.sh) for TypeScript) and wire it into CI.

## Check the current SDKs

Run these commands from the repository root:

```bash
scripts/cargo-test --locked -p mxr-sdk
cargo test -p mxr-sdk --locked --doc --features test-util
npm --prefix clients/web ci --ignore-scripts
bash scripts/check-mxr-sdk.sh
bash scripts/check-swift-sdk.sh
bash scripts/check-blood-sdk.sh
bash scripts/check-sdk-conformance.sh
```
