# Switch Raycast Store export onto the published `mxr-client` npm package

**Status:** open · **Severity:** low · **Found:** 2026-12-17 · **Updated:** 2026-12-20

`packages/mxr-client` (`mxr-client`) holds the canonical OpenAPI-generated
bridge types (`src/generated.ts`), the runtime-agnostic typed client
(`createMxrClient`, `MxrError`, `BridgeRequestError`, `parseBridgeError`,
`parseWorkspace`, `SseParser`, `subscribeBridgeEvents`, `fetchLocalToken`),
and the Node disk-discovery entrypoint (`mxr-client/node`).

## Completed

- Settled and verified the public `createMxrClient` API through `apps/web`,
  `apps/raycast`, and `scripts/check-mxr-client.sh` (`publint --strict` and
  `attw --profile esm-only`).
- Published `mxr-client@0.1.2` publicly on npm by hand and wired
  `packages/mxr-client` into `release-please-config.json` (`mxr-client-v*`) and
  `.github/workflows/publish-packages.yml` (`publish-npm` with OIDC provenance).
  The workflow cannot publish yet. See
  [mxr-client-npm-publish-fails.md](mxr-client-npm-publish-fails.md).

## Remaining follow-up

- Switch `apps/raycast/scripts/export-store.mjs` from vendoring
  `src/shared/mxr-client/` to depending on the published `mxr-client` npm
  package once the Raycast Store submission updates its `package.json`.
- Keep `crates/client` (`mxr-client`) internal (`publish = false`) and defer
  SDKs for other languages until external builders ask for them.
