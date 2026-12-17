# Publish the TypeScript bridge client SDK (`@planetaryescape/mxr-client`)

**Status:** open · **Severity:** low · **Found:** 2026-12-17

`packages/mxr-client` (`@planetaryescape/mxr-client`) now holds the canonical
OpenAPI-generated bridge types (`src/generated.ts`), the runtime-agnostic
typed client (`createMxrClient`, `BridgeRequestError`, `parseBridgeError`,
`parseWorkspace`, `SseParser`, `subscribeBridgeEvents`, `fetchLocalToken`) and
the Node disk-discovery entrypoint (`@planetaryescape/mxr-client/node`). Both
`apps/web` and `apps/raycast` consume it directly in this repository.

## Remaining work before public npm release

- Settle the public `createMxrClient` API after dogfooding in `apps/web` and
  `apps/raycast`.
- Flip `packages/mxr-client/package.json` from `"private": true` to public and
  add a release/publish job.
- Switch `apps/raycast/scripts/export-store.mjs` from vendoring
  `src/shared/mxr-client/` to depending on the published npm package once it is
  on npm.
- Keep `crates/client` (`mxr-client`) internal (`publish = false`) and defer
  SDKs for other languages until external builders ask for them.
