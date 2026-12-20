# Publish Packages cannot publish mxr-client to npm

**Status:** open · **Severity:** medium · **Found:** 2026-12-17 · **Updated:** 2026-12-20

The `publish-npm` job in `.github/workflows/publish-packages.yml` failed on all
three runs for `mxr-client`:

| Run | Trigger | Error |
|---|---|---|
| 50135075142 | tag `mxr-client-v0.1.1`, 17 December | `ENEEDAUTH` |
| 50255255841 | manual dispatch, 18 December | `E404` on `PUT https://registry.npmjs.org/mxr-client` |
| 50255636891 | tag `mxr-client-v0.1.2`, 18 December | `E404` on `PUT https://registry.npmjs.org/mxr-client` |

The two `E404` runs used the `NPM_TOKEN` secret. npm rejected that token. The
token stored in 1Password also returns 401. The repository no longer has an
`NPM_TOKEN` secret (`gh secret list` on 20 December), so the next run takes the
OIDC path. That path needs a trusted publisher on npm.

The `planetaryescape` npm account published `mxr-client@0.1.2` by hand on
19 December 2026 at 23:41 UTC, without provenance (`npm view mxr-client@0.1.2 dist.attestations` is empty).
`0.1.1` was never published.

## Fix

1. On npmjs.com, add a trusted publisher to `mxr-client`: repository
   `planetaryescape/mxr`, workflow `publish-packages.yml`. See
   [npm trusted publishing](https://docs.npmjs.com/trusted-publishers).
2. Keep `id-token: write` on the job. `scripts/release_workflow_test.sh` checks it.
3. Run the next `mxr-client-v*` tag, or dispatch **Publish Packages** for
   `mxr-client` when npm does not have the version in `packages/mxr-client/package.json` yet.

## How to check

```bash
gh run list --workflow publish-packages.yml --limit 3
npm view mxr-client versions --json
npm view mxr-client dist.attestations --json
```

A fixed workflow publishes the tagged version with a provenance attestation.
