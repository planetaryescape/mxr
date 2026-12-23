# MxrSDK for Swift

MxrSDK is the Swift client package for [mxr](../../README.md). One SwiftPM package exports three libraries so callers carry no unused transport code.

## Three targets separate shared types from transports

| Target | Purpose | Platforms |
| --- | --- | --- |
| `MxrCore` | Shared models, typed errors (`MxrError`), workspace identity and tracking, pairing helpers, attachment chunking, and live event types. Contains no `URLSession` or POSIX socket code. | iOS 17+, macOS 14+ |
| `MxrHTTP` | HTTP and Server-Sent Events (SSE) client over `URLSession` for `/api/v1/*`. Sends bearer tokens, `X-Mxr-Protocol`, and `X-Mxr-Workspace`. Retries safe reads only. | iOS 17+, macOS 14+ |
| `MxrIPC` | Direct daemon IPC client speaking 4-byte length-prefixed JSON frames over Unix domain sockets and paired remote WebSockets (`wss://`). | macOS 14+ |

An example macOS executable target, `MxrIPCExample`, connects to a local daemon using only the public `MxrCore` and `MxrIPC` APIs.

## Add MxrSDK to a Swift project

Add the local package path in `Package.swift` or `project.yml`, then link only the products your target needs.

```swift
dependencies: [
    .package(name: "MxrSDK", path: "../../sdks/swift")
],
targets: [
    .target(
        name: "YourApp",
        dependencies: [
            .product(name: "MxrCore", package: "MxrSDK"),
            .product(name: "MxrHTTP", package: "MxrSDK")
        ]
    )
]
```

## Connect over HTTP and SSE

Use `MxrHTTPClient` for iOS, sandboxed macOS apps, or remote HTTPS gateways. Mutations (`POST`, `PUT`, `PATCH`, `DELETE`) never retry.

```swift
import MxrCore
import MxrHTTP

let client = MxrHTTPClient()
let health = try await client.checkHealth(serverURL: "https://mxr.example.com")
let credentials = try await client.authenticate(
    serverURL: "https://mxr.example.com",
    accessToken: "client-id:64-hex-secret",
    deviceName: "My Mac"
)
let accounts = try await client.fetchAccounts()

let stream = MxrSSEStream(client: client)
for await update in await stream.events() {
    if case .event(_, let event) = update {
        print(event.event)
    }
}
```

## Connect to a local daemon over IPC on macOS

Use `MxrIPCClient` on macOS to talk to the local daemon socket or a saved paired host. `MxrDaemonDiscovery.resolve()` reads `MXR_DAEMON_ADDR`, `MXR_SOCKET_PATH`, `MXR_SOCKET`, `client-connection.json`, and the instance socket under `~/Library/Application Support/<instance>/mxr.sock`.

```swift
import MxrCore
import MxrIPC

let client = try await MxrIPCClient.connect(
    configuration: MxrIPCConfiguration(clientKind: .cli, localReadsOnly: true)
)
let status = try await client.status()
let accounts = try await client.listAccounts()
let envelopes = try await client.listEnvelopes(limit: 20, offset: 0, labelRole: "inbox")
await client.close()
```

Run the example executable against a running local daemon:

```bash
swift run --package-path sdks/swift MxrIPCExample --limit 5
```

Pass `--socket /path/to/mxr.sock` to target an isolated daemon, or `--watch` to print live daemon events.

## Verify MxrSDK from the repository root

Run the verification script from the repository root:

```bash
bash scripts/check-swift-sdk.sh
```

The script verifies that Swift sources contain no code comments, runs all unit and live integration tests with warnings as errors, and builds `MxrIPCExample`. If a local `mxr` binary is present on `PATH`, in `target-cli/`, or at `MXR_LIVE_BIN`, `MxrLiveIntegrationTests` launches an isolated fake-provider daemon and verifies both `MxrIPC` and `MxrHTTP` end to end.
