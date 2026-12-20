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
The same hand publish created `0.0.0-stage` 75 seconds earlier. npm describes
it as a "Temporary package placeholder for staged publishing". It is not a
release.

On 20 December an agent filled in the trusted publisher form on npmjs.com for
the account owner. npm asked for an authenticator code twice and then
temporarily suspended the account after a security-sensitive action. No
publisher was saved. Wait until npm lifts the suspension, and let the account
owner add the publisher.

## Fix

1. Add a trusted publisher to `mxr-client` for repository
   `planetaryescape/mxr` and workflow `publish-packages.yml`. The job uses no
   GitHub environment. Use the package settings on npmjs.com, or an npm with the
   `trust` command (npm 11.18 has it), signed in as the package owner:

   ```bash
   npm trust github mxr-client --repository planetaryescape/mxr \
     --file publish-packages.yml --allow-publish
   npm trust list mxr-client
   ```

   See [npm trusted publishing](https://docs.npmjs.com/trusted-publishers).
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
