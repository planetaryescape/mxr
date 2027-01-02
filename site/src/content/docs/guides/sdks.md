---
title: Build a client with the mxr SDKs
description: Connect Rust, TypeScript, Swift, or Blood apps to mxr over IPC or HTTP.
---

Pick an SDK, connect to your local or paired mxr daemon, and read, search, or change mail without building a sync engine.

Four language SDKs live under [`sdks/`](https://github.com/planetaryescape/mxr/tree/main/sdks) alongside the exported daemon IPC schema ([`sdks/ipc-schema.json`](https://github.com/planetaryescape/mxr/blob/main/sdks/ipc-schema.json)) and the shared conformance suite ([`sdks/conformance/`](https://github.com/planetaryescape/mxr/tree/main/sdks/conformance)).

| Language | Package | Wire transport | Source |
| --- | --- | --- | --- |
| TypeScript | [`mxr-sdk`](https://www.npmjs.com/package/mxr-sdk) | HTTP and SSE (`mxr-sdk`), direct IPC (`mxr-sdk/node`), fake bridge (`mxr-sdk/testing`) | [`sdks/typescript`](https://github.com/planetaryescape/mxr/tree/main/sdks/typescript) |
| Rust | [`mxr-sdk`](https://crates.io/crates/mxr-sdk) | Direct IPC (Unix socket, loopback TCP, stdio, paired WSS) | [`sdks/rust`](https://github.com/planetaryescape/mxr/tree/main/sdks/rust) |
| Swift | `MxrSDK` (`MxrCore`, `MxrHTTP`, `MxrIPC`) | HTTP and SSE (`MxrHTTP`), direct IPC and paired WSS (`MxrIPC`) | [`sdks/swift`](https://github.com/planetaryescape/mxr/tree/main/sdks/swift) |
| Blood | `mxr_sdk` | Direct IPC (Unix socket, loopback TCP, paired WSS) | [`sdks/blood`](https://github.com/planetaryescape/mxr/tree/main/sdks/blood) |

Each SDK selects its wire transport at compile time or import time so callers carry no unused transport code. Native apps talk direct framed JSON IPC to the daemon, while browsers, Raycast, and iOS apps talk HTTP and Server-Sent Events to the bridge.

## Update the host before a remote SDK app

An app that opens a paired `wss://` connection with the TypeScript, Swift or Blood SDK needs a host with the same mxr version or a newer one. Update mxr on the host first, then update the SDK in the app. Hosts before IPC protocol 42 close the connection when a newer SDK declares its version. The Rust SDK, and the mxr CLI and TUI that use it, connect again with the version that the host knows.

## Connect from TypeScript over HTTP or direct IPC

Install `mxr-sdk` and call `connectMxr()` for the HTTP bridge or `connectMxrIpc()` for direct daemon IPC in Node 20 or newer:

```bash
npm install mxr-sdk
```

```ts
import { connectMxr, connectMxrIpc } from "mxr-sdk/node";

const { client: mxr, workspace } = await connectMxr();
const page = await mxr.get("/api/v1/mail/search", {
  params: { query: { q: 'subject:"Run failed"', limit: 10 } },
});
console.log(workspace.workspace_id, page.groups.length);

const ipc = await connectMxrIpc({ localReadsOnly: true });
const status = await ipc.call({ cmd: "GetStatus" });
console.log(status.kind, ipc.protocolVersion);
await ipc.close();
```

What you get: the pinned workspace ID, matching search groups from the local or paired bridge, and a direct IPC status reply without routing Node calls through HTTP.

Import from `"mxr-sdk"` in browsers, Bun, or Deno to stay free of `node:*` imports. Import `createFakeMxrBridge` from `"mxr-sdk/testing"` for in-memory unit tests without a running daemon.

## Connect from Rust over direct IPC

Add `mxr-sdk` and `tokio`, then call `Mxr::connect()` to talk to the active local or paired daemon:

```bash
cargo add mxr-sdk
cargo add tokio --features macros,rt
```

```rust
use mxr_sdk::{ops, Mxr};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), mxr_sdk::Error> {
    let mxr = Mxr::connect().await?;
    let found = mxr
        .call(ops::Search::new("is:inbox is:unread").limit(10))
        .await?;
    let ids = found.results.into_iter().map(|hit| hit.message_id).collect();
    for mail in mxr.call(ops::ListEnvelopesByIds::new(ids)).await? {
        println!("{}", mail.subject);
    }
    Ok(())
}
```

What you get: up to ten unread inbox subjects printed from the local index, with automatic reconnect and single retry on safe reads while mutations never retry.

For interactive apps that run user reads alongside background refreshes, opt into pooled read concurrency:

```rust
let mxr = Mxr::builder().read_concurrency(4).connect().await?;
```

Safe reads run across a bounded pool of lazy connections (default `1`), while mutations stay strictly ordered on the primary connection and `mxr.events()` emits each daemon event once. Enable the `test-util` feature for `mxr_sdk::testing::daemon()` when testing without a running daemon.

## Connect from Swift with separate HTTP and IPC targets

Add `sdks/swift` in `Package.swift` and link only the transport product your target uses (`MxrHTTP` on iOS, `MxrIPC` on macOS):

```swift
dependencies: [
    .package(name: "MxrSDK", path: "../../sdks/swift")
],
targets: [
    .target(
        name: "YourApp",
        dependencies: [
            .product(name: "MxrCore", package: "MxrSDK"),
            .product(name: "MxrIPC", package: "MxrSDK")
        ]
    )
]
```

```swift
import MxrCore
import MxrIPC

let client = try await MxrIPCClient.connect(
    configuration: MxrIPCConfiguration(clientKind: .cli, localReadsOnly: true)
)
let accounts = try await client.listAccounts()
print(accounts.count)
await client.close()
```

Run the bundled macOS example against a running daemon:

```bash
swift run --package-path sdks/swift MxrIPCExample --limit 5
```

What you get: five recent envelopes fetched over the local Unix socket using only `MxrCore` and `MxrIPC`. The first-party iPhone client (`clients/ios/`) links only `MxrCore` and `MxrHTTP` so no IPC code compiles into iOS.

For iOS or HTTP bridge callers, `MxrHTTPClient` and `MxrSSEStream` speak `/api/v1/*` and Server-Sent Events with single-flight 401 token refresh (`MxrBridgeDiscovery.connect()` discovers local `bridge-port`, `bridge-token`, and `client-connection.json` on macOS). Both `MxrHTTPClient` and `MxrIPCClient` include `previewArchive`, `submitArchive`, `waitForArchive` (backed by `MxrArchiveJournal`), and `waitForJob`. Verify the package and its conformance drivers from the repository root with `bash scripts/check-swift-sdk.sh`.

## Connect from Blood over native IPC

Depend on `mxr_sdk` (`sdks/blood/`) with `allow_ffi: true` and provide `std.sys.Host` and `mxr_sdk.Tls` at your program root:

```text
provide { std.sys.Host, mxr_sdk.Tls } {
    let client = mxr_sdk.connect(.None)?
    defer client.close()

    let status = client.status()?
    let results = client.search("is:unread", 20u32, 0u32, .None)?
}
```

Verify the Blood SDK and its tests from the repository root:

```bash
bash scripts/check-blood-sdk.sh
```

What you get: native framed IPC over Unix domain sockets, loopback TCP, and paired remote `wss://` (backed by Apple `Network.framework` on macOS and OpenSSL 3 on Linux). The first-party Blood to-do client lives at [`clients/blood-todos/`](https://github.com/planetaryescape/mxr/tree/main/clients/blood-todos).

## Verify an SDK against the shared conformance suite

Run the cross-SDK conformance harness from the repository root to verify every available language driver against a real isolated `mxr` daemon and a fault-injecting proxy:

```bash
bash scripts/check-sdk-conformance.sh
```

What you get: live pass/fail results for Rust IPC, TypeScript HTTP, TypeScript Node IPC, Swift HTTP, Swift IPC, and Blood IPC across 15 cases covering profile and own-host discovery, `selection_changed`, protocol handshakes, safe-read retries, non-retried mutations, HTTP 401 token-refresh deduplication, timeouts and cancellation, workspace conflicts, live event reconnects, mail read and search roundtrips, SHA-256 verified attachment download, and recoverable archive preview, submit, and wait workflows.

## See also

- [HTTP bridge reference](/reference/bridge/)
- [Public Rust crates](/guides/public-rust-crates/)
- [Conformance tests](/reference/conformance/)
- [Architecture](/guides/architecture/)
