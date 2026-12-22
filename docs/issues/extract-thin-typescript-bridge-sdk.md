# Switch Raycast Store export onto the published `mxr-client` npm package

**Status:** open · **Severity:** low · **Found:** 2026-12-17 · **Updated:** 2026-12-23

`packages/mxr-client` (`mxr-client`) holds the canonical OpenAPI-generated
bridge types (`src/generated.ts`), the runtime-agnostic typed client
(`createMxrClient`, `MxrError`, `BridgeRequestError`, `parseBridgeError`,
`parseWorkspace`, `SseParser`, `subscribeBridgeEvents`, `fetchLocalToken`),
and the Node disk-discovery entrypoint (`mxr-client/node`).

## Completed

- Settled and verified the public `createMxrClient` API through `apps/web`,
  `apps/raycast`, and `scripts/check-mxr-client.sh` (`publint --strict` and
  `attw --profile esm-only`).
- Published `mxr-client` publicly on npm, wired `packages/mxr-client` into
  `release-please-config.json` (`mxr-client-v*`) and
  `.github/workflows/publish-packages.yml` (`publish-npm` with OIDC provenance),
  and verified automated OIDC publishing with `mxr-client@0.1.6` (run
  `51107571467`).
- Rebuilt the Raycast extension on the public entry points and fixed the gaps
  it found: `connectMxr()` follows a paired host, the types require a workspace
  where the bridge does, and a chosen profile never falls back to another one.
- Moved every daemon call in the web app, which the desktop app also shows, to the
  client. That added mailbox tracking, stream control, the WebSocket fallback,
  `sendBefore`, `mapError` and typed replies for the routes that lacked them.

## Remaining follow-up

- `apps/raycast/scripts/export-store.mjs` now depends on the `mxr-client` npm
  version in `packages/mxr-client/package.json`. The next Store export needs the
  release after `0.1.6` on npm. Until then `npm install` stops the export.
- Keep `crates/client` (`mxr-client`) internal (`publish = false`) and defer
  SDKs for other languages until external builders ask for them.
