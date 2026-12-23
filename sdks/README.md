# mxr SDKs

This directory holds the client SDKs for [mxr](../README.md). Every SDK talks to the same local or paired daemon. Your app can read, search, organise and send mail without writing a sync engine or a search index.

Standalone email libraries (`mail-query`, `mail-threading`, `mail-conformance` and the other crates under `packages/`) stay in `packages/`. They have no dependency on the mxr daemon.

## Package naming and layout

Every SDK uses the same package name in the convention of its language.

| Directory | Package name | Status | Transport | Registry |
| --- | --- | --- | --- | --- |
| [rust/](rust/README.md) | `mxr-sdk` | Active | IPC (UDS, TCP, stdio, paired WSS) | crates.io |
| [typescript/](typescript/README.md) | `mxr-sdk` | Active | HTTP + SSE (WebSocket fallback) | npm |
| `swift/` | `MxrSDK` | Planned | HTTP + SSE, paired remote gateway | SwiftPM |
| [blood/](blood/README.md) | `mxr_sdk` | Active | IPC (UDS, loopback TCP) | Blood |
| `conformance/` | Shared fixtures | Planned | Cross-SDK verification | In-repo |

## Wire transport architecture

Two wire surfaces reach the mxr daemon:

1. Direct daemon IPC carries 4-byte length-prefixed JSON frames (up to 16 MiB) defined in [mxr-protocol](../crates/protocol/src/lib.rs). The [transport layer](../crates/transport/src/lib.rs) runs those frames over Unix domain sockets (`unix://`), loopback TCP with a token (`tcp://`), child stdio (`cmd://`) and paired remote WebSockets over TLS (WSS).
2. The [HTTP bridge](../crates/web/src/lib.rs) serves `/api/v1/*` JSON endpoints, an OpenAPI 3.1 document at `/api/v1/openapi.json` and live daemon updates over Server-Sent Events (`/api/v1/events/stream`) with a WebSocket fallback (`/api/v1/events`). Browsers, Raycast and HTTPS-only runtimes use this surface.

Each SDK selects its transport at compile time or entrypoint time, so callers carry zero dead transport code. In TypeScript, importing `mxr-sdk` loads only runtime-agnostic Fetch and SSE code with zero `node:*` imports, and `mxr-sdk/node` adds Node disk discovery and paired host selection. In Rust, `mxr-sdk` compiles directly against the IPC transport layer and keeps test harnesses behind the `test-util` feature.

## Capability matrix

| Capability | Rust (`sdks/rust`) | TypeScript (`sdks/typescript`) | Blood (`sdks/blood`) |
| --- | --- | --- | --- |
| Typed request and reply API | Yes (`ops` + `Mxr::call`) | Yes (OpenAPI-generated routes) | Yes (`mxr_sdk.Client`) |
| Live event stream | Yes (`Mxr::events`) | Yes (`events`, `subscribeEvents`) | Yes (`poll_event`, `next_event`, `open_event_stream`) |
| Reconnect and read retry | Yes (mutations never retry) | Yes (read methods only by default) | Yes (safe reads retry once; mutations never retry) |
| Workspace pinning | Yes | Yes (`workspace`, `createWorkspaceTracker`) | Yes (`pin_workspace`, `expected_workspace`) |
| Local profile and paired host selection | Yes (`Mxr::connect`) | Yes (`connectMxr` in `mxr-sdk/node`) | Local UDS and TCP discovery (paired remote rejected until audited TLS) |
| In-process test double | Yes (`test-util` feature) | Yes (custom `fetch` or loopback server) | Mock UDS and loopback TCP servers in `sdk_tests.blood` |
| First-party proof apps | TUI, CLI, MCP, web bridge | Web app, desktop app, Raycast extension | Native macOS `apps/blood-todos` |

## Prove a new SDK

Before shipping a new SDK or adding a major capability, verify it against the real daemon and an app that uses only the public API:

1. Generate or bind types from the canonical daemon contract in [mxr-protocol](../crates/protocol/src/lib.rs) or [openapi.json](../site/public/openapi.json).
2. Cover connection selection, protocol version negotiation, workspace conflicts, live event reconnects and non-retrying mutations in automated tests.
3. Build a real client or example using only the public entrypoints (as `crates/tui` and [the inbox example](rust/examples/inbox.rs) do for Rust, and `apps/web` and `apps/raycast` do for TypeScript).
4. Add a repository verification script (such as [`scripts/check-mxr-sdk.sh`](../scripts/check-mxr-sdk.sh) for TypeScript) and wire it into CI.

## Verify the current SDKs

Run these commands from the repository root:

```bash
scripts/cargo-test --locked -p mxr-sdk
cargo test -p mxr-sdk --locked --doc --features test-util
npm --prefix apps/web ci --ignore-scripts
bash scripts/check-mxr-sdk.sh
bash scripts/check-blood-sdk.sh
```
