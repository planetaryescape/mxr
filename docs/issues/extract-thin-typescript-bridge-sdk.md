# Switch Raycast Store export onto the published `mxr-sdk` npm package

**Status:** open · **Severity:** low · **Found:** 2026-12-17 · **Updated:** 2026-12-23

`sdks/typescript` (`mxr-sdk`, formerly `packages/mxr-client` / `mxr-client`) holds
the canonical OpenAPI-generated bridge types (`src/generated.ts`), the
runtime-agnostic typed client (`createMxrClient`, `MxrError`,
`BridgeRequestError`, `parseBridgeError`, `parseWorkspace`, `SseParser`,
`subscribeBridgeEvents`, `fetchLocalToken`), and the Node disk-discovery
entrypoint (`mxr-sdk/node`).

## Completed

- Settled and verified the public `createMxrClient` API through `clients/web`,
  `clients/raycast`, and `scripts/check-mxr-sdk.sh` (`publint --strict` and
  `attw --profile esm-only`).
- Published the TypeScript SDK publicly on npm (initially as `mxr-client@0.1.6`,
  run `51107571467`) and moved it to `sdks/typescript` as `mxr-sdk`, wired into
  `release-please-config.json` (`mxr-sdk-v*`) and
  `.github/workflows/publish-packages.yml` (`publish-npm` with OIDC provenance).
- Rebuilt the Raycast extension on the public entry points and fixed the gaps
  it found: `connectMxr()` follows a paired host, the types require a workspace
  where the bridge does, and a chosen profile never falls back to another one.
- Moved every daemon call in the web app, which the desktop app also shows, to the
  client. That added mailbox tracking, stream control, the WebSocket fallback,
  `sendBefore`, `mapError` and typed replies for the routes that lacked them.
- Unified the Rust SDK (`sdks/rust`) and TypeScript SDK (`sdks/typescript`) under
  the `sdks/` layout and consistent `mxr-sdk` package name.

## Remaining follow-up

- `clients/raycast/scripts/export-store.mjs` now depends on the `mxr-sdk` npm
  version in `sdks/typescript/package.json`. The next Store export needs the
  first `mxr-sdk` release on npm. Until then `npm install` stops the export.
