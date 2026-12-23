# First-party clients for mxr

This directory holds the client apps built on top of the [mxr SDKs](../sdks/README.md). Each client talks to the same local or paired mxr daemon instead of syncing mail directly.

## Five clients cover desktop, mobile, browser, and launcher

| Directory | Platform | SDK and transport | Entry guide |
| --- | --- | --- | --- |
| [web/](web/package.json) | Browser SPA | `mxr-sdk` over HTTP and SSE | [Web E2E guide](web/e2e/README.md) |
| [desktop/](desktop/package.json) | macOS Tauri app | Hosts the web client and bundles the engine | [Desktop guide](../site/src/content/docs/guides/desktop-app.md) |
| [ios/](ios/README.md) | iOS and iPadOS app | `MxrSDK` (`MxrCore` and `MxrHTTP`) over HTTPS and SSE | [iOS README](ios/README.md) |
| [raycast/](raycast/README.md) | Raycast extension | `mxr-sdk` over the local HTTP bridge | [Raycast README](raycast/README.md) |
| [blood-todos/](blood-todos/README.md) | Native macOS and WebAssembly to-do client | `mxr_sdk` in Blood over direct IPC | [Blood Todos README](blood-todos/README.md) |

## Check the web and Raycast clients

Run these commands from the repository root to install web dependencies and check import cycles across `clients/web` and `clients/raycast`.

```bash
npm --prefix clients/web ci --ignore-scripts
npm --prefix clients/web run lint:cycles
```
