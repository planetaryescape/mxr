# mxr — Release Pipeline Addendum

> This document covers the full CI/CD pipeline: PR checks, release automation, scoped binary builds, Homebrew, changelog generation, and docs build checks.

> **Current state note (`v0.6.374`)**
> The live release flow is: pushes to `main` run `release-please`, merged release PRs create the `vX.Y.Z` tag and a draft GitHub Release, and tag pushes run [.github/workflows/release.yml](../../.github/workflows/release.yml). Artifact builds are scoped by [scripts/release_change_scope.sh](../../scripts/release_change_scope.sh) (including `scripts/publish_crates.sh` and `packaging/homebrew/mxr.rb`): artifact-affecting tags build macOS Apple Silicon, macOS Intel (`x86_64-apple-darwin`, with `--features web-ui` and without `semantic-local`), and Linux x86_64 CLI archives plus self-contained signed and notarised macOS DMGs and signed Tauri updater archives (`latest.json` plus `.app.tar.gz` and `.sig`), upload them to that draft, publish it as Latest, and update the `planetaryescape/homebrew-mxr` tap (formula and cask for both Apple silicon and Intel); docs-only or version-only tags publish the GitHub Release/changelog (not marked Latest) and skip binary artifacts and Homebrew. Supported Cargo installs are `cargo install --git ...` and `cargo install --path .` (with optional `cargo install --path core/chime-player --locked` for notification chimes); crates.io carries only the Rust SDK: the `crates-io` job clears `RUSTC_WRAPPER` and `SCCACHE_GHA_ENABLED`, runs [scripts/publish_crates.sh](../../scripts/publish_crates.sh) after the GitHub Release is published, and uploads `mxr-sdk` pinned to exact versions of `mxr-core`, `mxr-config`, `mxr-protocol` and `mxr-transport`. The app is not published there. The web app is embedded into the CLI release binary. The docs site is built in CI on `site/` changes and deployed separately via Cloudflare Pages Direct Upload (`mxr-mail`, `cf pages deployments create`), not by Vercel or the release workflow. Public macOS releases pass `require_signed_notarized: true` to `desktop-signed.yml`, failing unless Developer ID signing, Apple notarisation, stapling, `spctl` acceptance, `scripts/verify_macos_dylibs.sh`, and signed updater artifacts all pass. Read the checked-in workflows as the source of truth; the sections below include historical design context and earlier release-shape examples.

---

## CI on PRs and main

The checked-in workflow is [.github/workflows/ci.yml](../../.github/workflows/ci.yml).
It uses change detection so docs-only, web-only, and Rust-heavy changes do not
pay the same CI cost. `workflow_dispatch` marks every lane as changed.

A push to `main` does not repeat suites that its pull request already passed.
`scripts/ci_reuse_pr_run.sh` clears a push's lanes when all of these are true:

- the commit is the merge of a pull request
- one successful CI run on the head of that pull request tested exactly the files
  that `main` now has. A run tests a temporary merge commit. GitHub records that
  commit because `ci.yml` calls another workflow of this repository, so `ci.yml`
  must keep at least one such call
- that run started in the last 24 hours and passed every job in the push's lanes.
  A draft run, which skips the heavy suites, does not count. The time limit keeps
  the dependency audits recent
- nothing that decides the build cache keys changed, because pull requests can
  only reuse the caches that `main` saves. That covers Cargo manifests, lockfiles,
  toolchain files and `.cargo` settings, apart from mxr's own version, and also
  `ci.yml`, the Rust cache action and the Raycast extension's Swift packages

In every other case, including a GitHub API error, the push runs its lanes in
full. The always-on checks below run on every push.

Always-on checks:

- secret scan over checked-in files and Git history
- release gate scripts: version gate, bundled Gmail OAuth gate, release workflow policy checks, provider smoke workflow checks, CI workflow checks

Rust-affecting changes run `cargo deny`, architecture-boundary checks,
`cargo fmt`, clippy (which is also the workspace type check), the whole
workspace's nextest run with `semantic-local`, a nextest run of `mxr` and
`mxr-semantic` without it (reusing `target-cli/debug/mxr` for
`scripts/s08c_headless_smoke.py` without a second `cargo build`), SQLx offline
checks, and MSRV checks when the expensive lane is enabled. The full-set
classifier eval runs only when the code that decides a graded answer changes
(`scripts/ci_change_scope.sh`). Because `.cargo/config.toml` sets
`target-dir = "target-cli"`, every root-workspace job
restores its cache with `./.github/actions/rust-cache`, enforced by
`scripts/ci_workflow_test.sh`. The action saves only on `main` and hides
`[workspace.package].version` while `Swatinem/rust-cache` computes its key. Until
25 December 2026 each release changed that version, so every Rust cache got a new
key and was saved again, about 9 GB each time under GitHub's 10 GB limit.
`Test (fast / no semantic)` and Classifier Eval share one cache, because the
eval compiles a subset of the same units. SDK Conformance Suite, Blood SDK and
Build E2E Daemon share another, because all three build `cargo build -p mxr`.

Web-affecting changes run npm audit, typecheck, lint, unit tests, and a focused
Playwright smoke against a real mxr daemon.

Docs-affecting changes run the docs site build:

```bash
cd site
npm ci
node ../scripts/check-npm-audit.mjs audit-allowlist.json
npm run build
```

Legal pages are built as part of the site. There is no separate checked-in
`policy-sync` job today, so policy text changes must update both the root policy
file and the corresponding `site/src/pages/` page in the same PR.

## Desktop app

The macOS app in `clients/desktop/` ships with every release that ships CLI
artifacts (`has_artifacts`; `clients/desktop/**` counts as an artifact change in
`scripts/release_change_scope.sh`).

`.github/workflows/desktop-signed.yml` is a reusable workflow that runs on the
self-hosted `mxr-builder` runner with `.github/actions/self-hosted-rust-home`
so it never touches the developer's toolchain. When `release.yml` calls it as
the `desktop` (`aarch64-apple-darwin`) and `desktop-intel` (`x86_64-apple-darwin`)
jobs after `build-binaries`, each job receives its matching `cli_artifact`,
downloads the macOS CLI archive, and stages `mxr` (as `mxr-engine`) and
`mxr-chime-player` as Tauri `externalBin` sidecars inside `mxr.app/Contents/MacOS/`
so each DMG is self-contained. Release macOS builds compile with
`PCRE2_SYS_STATIC=1` and run `scripts/verify_macos_dylibs.sh` against
`mxr-desktop`, `mxr-engine`, and `mxr-chime-player` so no `/opt/homebrew`
dynamic libraries leak into Hardened Runtime bundles. Each job imports the
Developer ID certificate into a temporary keychain, signs the sidecars, runs
`tauri build --target <triple> --bundles app,dmg` with the version from the tag
and `createUpdaterArtifacts` enabled when `TAURI_SIGNING_PRIVATE_KEY` is present,
verifies the signature (`codesign --verify --deep --strict`, the hardened-runtime
flag, `spctl`), and uploads `mxr-desktop-<version>-<arch>.dmg`, the stable-named
`mxr-desktop-<arch>.dmg` (plus their `.sha256` checksums), and the signed updater
archive `mxr-desktop-<version>-<arch>.app.tar.gz` plus `.sig` as the
`desktop-dmg-<arch>` artifact. `github-release` needs both `desktop` and
`desktop-intel`, runs `scripts/generate_updater_manifest.sh` to publish
`latest.json` covering `darwin-aarch64` and `darwin-x86_64`, and keeps the
release as a draft until every asset is attached. `desktop.yml` keeps
`createUpdaterArtifacts: false` in `tauri.conf.json` so unsigned PR builds
succeed without `TAURI_SIGNING_PRIVATE_KEY`, and calls `desktop-signed.yml` on
manual dispatch without `cli_artifact` to test shell changes without publishing.

The version reaches the desktop shell through `TAURI_CONFIG`, which
`tauri::generate_context!` reads inside a proc macro. sccache cannot see that
read, so the release Macs reused the shell compiled for 0.6.389 in the releases
after it. The updater compared that old version with `latest.json` and offered
the same update at every start. `lib.rs` now names `TAURI_CONFIG` with
`option_env!`, which makes it part of the cache key. "Verify the signature" runs
`mxr-desktop --version` from the DMG and fails when it differs from the release.

The macOS CLI signing and notarisation steps in `release.yml` read the same
`APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `KEYCHAIN_PASSWORD`,
`APPLE_SIGNING_IDENTITY`, `APPLE_API_ISSUER`, `APPLE_API_KEY`, and
`APPLE_API_PRIVATE_KEY` secrets (with fallback to the legacy certificate secrets
`APPLE_CERT_P12_BASE64`, `APPLE_CERT_PASSWORD`, `APPLE_KEYCHAIN_PASSWORD`, and
`APPLE_DEVELOPER_ID`, and the legacy Apple ID notarisation secrets `APPLE_ID`,
`APPLE_TEAM_ID`, and `APPLE_APP_SPECIFIC_PASSWORD`). Public releases pass
`require_signed_notarized: true` to `desktop-signed.yml`, failing before upload
unless the app and DMG pass signing, notarisation, stapling, and `spctl`.

Secrets are optional and the job summary records which level was reached:

| Secrets present | Result |
| --- | --- |
| None of the certificate set | Unsigned dmg |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `KEYCHAIN_PASSWORD` | Signed (Tauri's names, v2.tauri.app/distribute/sign/macos) |
| The above plus `APPLE_API_ISSUER`, `APPLE_API_KEY`, `APPLE_API_PRIVATE_KEY` (the `.p8` contents) | Signed, notarised and stapled. Tauri notarises the app during the build; the workflow notarises and staples the dmg. |

macOS `codesign` talks to Apple's timestamp server. A transient miss fails with
`A timestamp was expected but was not found` even when the certificate and
identity are valid. `scripts/codesign_retry.sh` retries a signing command at
most three times, after 10 then 20 seconds, and only for that timestamp-server
error or `timestamp service is not available`. Verify/display invocations,
other signing errors, and cancellation exits 130/143 fail immediately.
Both helpers wait on the active command and forward INT/TERM to that
process group, then reap it, so wrapper-only cancellation does not leave
`codesign`, backoff `sleep`, or `tauri build` running.
`scripts/with_codesign_retry.sh` puts a `codesign` shim on `PATH` so Tauri's
`Command::new("codesign")` during `tauri build` gets the same retry. Retrying
the sign in place is enough: `--force` replaces a partial signature, and the
compile output stays put. Re-running the whole `tauri build` is unnecessary
and would need a clean `bundle/` directory first. CLI signing in `release.yml`
and the sidecar/DMG signing steps in `desktop-signed.yml` call
`scripts/codesign_retry.sh` directly.

After the dmg's `notarytool submit --wait` succeeds, `scripts/staple_dmg.sh`
attempts stapling at most three times. Only staple exit 68 is retried, after
5 then 15 seconds, to tolerate the observed CloudKit network-loss failure.
Other errors, including cancellation exits 130/143, fail immediately. Successful
stapling must still pass `stapler validate`; validation errors are never retried
or bypassed. This does not resubmit notarization or change signing/secrets and
unsigned fallback conditions. The helper applies to subsequent normal releases;
never move or overwrite an existing release tag to apply it to an older draft.

The `homebrew` job renders `Casks/mxr-desktop.rb` from
`packaging/homebrew/mxr-desktop.rb` with `scripts/render_homebrew_cask.sh` and
commits it to the tap in the same commit as the formula, so the two never race
for the tap's `main`. A failed `desktop` job leaves a draft like a failed
`build-binaries` leg; re-run the failed job.

---

## Release strategy

### Versioning

Semantic versioning (semver). Given `MAJOR.MINOR.PATCH`:

- **PATCH** (0.1.0 → 0.1.1): Bug fixes, dependency updates, docs fixes. No new features. No breaking changes.
- **MINOR** (0.1.1 → 0.2.0): New features, non-breaking additions. New CLI commands, new config options, new keybindings.
- **MAJOR** (0.x → 1.0.0): Breaking changes to CLI interface, config format, IPC protocol, or provider trait API. Pre-1.0, minor versions can include breaking changes (standard Rust convention).

Release-please's JSON extra-file updater sets `site/public/openapi.json`'s
`$.info.version` to the same release version as Cargo. Do not omit this update
from a version-only release PR: OpenAPI CI compares the artifact with the actual
exporter, including its version. The comparison ignores JSON formatting and
object-key order, not routes, schemas or version values. After changing API source,
regenerate the whole artifact rather than updating only its version:

```bash
bash site/scripts/dump-openapi-spec.sh
bash site/scripts/dump-openapi-spec.sh --check
```

The OpenAPI workflow runs an offline fixture using the release-please version
bundled by the current v5 action (17.6.0). It applies the configured real updaters
to Cargo and the API artifact, recompiles the exporter at the fixture version,
checks freshness, and restores only its own temporary edits. This tests version-only
release compatibility without creating a GitHub PR or tag.

### Release trigger

Releases are triggered by a `v{version}` tag, and the tag comes from release-please: pushes to `main` that change artifact-affecting paths (see the scope gate below) run `release-please.yml`, which opens or updates a release PR for `feat:`/`fix:` and breaking-change commits; merging that PR bumps the workspace version, updates `CHANGELOG.md`, and pushes the tag. Do not create tags by hand; a hand-made tag skips the version and changelog bump and can collide with the next release PR. If `.release-please-manifest.json` disagrees with the latest `v*` tag, fix the manifest on `main` before anything else.

`release-please.yml` only runs the release-please job when `scripts/release_change_scope.sh` finds artifact-affecting changes since the last tag, or when the pushed commit is a merged release PR. A run of `feat:` commits that only touch docs therefore produces no release PR. The same holds when only `clients/ios/`, `site/` or `docs/` change: the iPhone app ships to TestFlight through `clients/ios/scripts/release.mjs`, and the site deploys by hand. The job uses `RELEASE_PLEASE_TOKEN`, a PAT, so the tag push fires `release.yml`; tags created with the default `GITHUB_TOKEN` do not trigger other workflows. If that PAT expires, the `release-please.yml` run on `main` fails and the release PR stops updating; the change PR itself stays green, so this is easy to miss. If a tag ever exists without a `release.yml` run, dispatch `release.yml` on the existing tag instead of re-tagging.

release-please creates the GitHub Release as a draft (`"draft": true` in `release-please-config.json`). A draft has no tag on GitHub until it is published, so the config also sets `"force-tag-creation": true`: release-please pushes the tag itself with the PAT (which starts `release.yml`) and leaves the release unpublished. `releases/latest`, `install.sh` and the Homebrew tap only ever see a release after `release.yml` publishes it.

The last step of the `github-release` job runs [scripts/publish_github_release.sh](../../scripts/publish_github_release.sh). It finds the draft for the tag (creating one with `gh release create --draft --verify-tag` if release-please has not), refreshes the notes, runs `gh release upload --clobber`, checks that every archive and `.sha256` is attached with the right size, and only then runs `gh release edit --draft=false --latest`. The `github-release` job is serialized per tag (`concurrency`, no cancel) because `--clobber` deletes an asset before re-uploading it. The job only starts after `release-smoke` and `build-binaries` pass, and `homebrew` needs `github-release`, so the tap is updated only for a published release.

When the scoped diff affects CLI artifacts, the same workflow also builds binaries and updates Homebrew.

For docs-only or version-only tags, `scripts/release_change_scope.sh` sets `cli_changed=false` and `has_artifacts=false`. Those tags still get a GitHub Release and changelog, but they do not build tarballs or update the Homebrew tap. They are published without tarballs by design, and with `--latest=false`, so `releases/latest` and Homebrew keep pointing at the newest release that has tarballs. The guarantee is that Latest and the tap never point at a release missing its assets, not that no release is ever visible without them.

### A new crate and a release can race on Cargo.lock

Every package in this repository takes the workspace version, and the release
PR bumps all of their `Cargo.lock` entries. A branch that adds a crate carries
its lock entry at the version the branch was cut from. If a release merges
before the branch does, `main` gets the new crate one version behind the rest
and every `--locked` build there fails, although the branch's own CI was green:
it ran before the release (v0.6.208 and #858, 2026-11-04).

Right before merging a PR, check the merge it would make:

```bash
git fetch origin main
scripts/check_lockfile_versions.sh --merge-with origin/main
```

It reads the merge from `git merge-tree`, so nothing is checked out or built,
and names any in-repo package off the workspace version. The fix is to rebase,
run `cargo update --workspace --offline` (it rewrites only those versions),
commit `Cargo.lock` and let CI run again. CI also runs the plain form on every
PR.

If the race reaches `main` anyway, the next release PR repairs it. Do not
hand-edit the line on `main` while a release PR is open: that conflicts the
release PR, and release-please leaves a PR whose notes have not changed as it
is. If it does conflict, close it and run `gh workflow run release-please.yml
--ref main`, which opens a fresh one from `main`.

### What a failed release run leaves behind

A run that fails before publication leaves a draft. A re-run on an already published release is different: it writes nothing and fails on purpose when its rebuilt checksums differ from the published ones (or when the asset or checksum lookup fails), leaving the published release untouched and Homebrew not updated.

| Failure | State left | Recovery |
| --- | --- | --- |
| `plan`, `release-smoke` or a `build-binaries` leg fails | Tag and draft release exist; no assets; not visible, not Latest. The previous release stays Latest. | Fix forward, then re-run the failed jobs (`gh run rerun <id> --failed`). If the cause is in the code, ship a fix as the next version (release-please opens the next PR); the stale draft can be deleted with `gh release delete vX.Y.Z` (never `--cleanup-tag`: tags are release-please's). |
| Upload or the asset check in `github-release` fails | Draft with zero or some assets; not visible. | Re-run the failed job. Upload uses `--clobber` and only ever touches a draft, so it converges. |
| `gh release edit --draft=false` fails | Draft with all assets. | Re-run the failed job. |
| `crates-io` fails | Release is published. Some or none of the five crates are on crates.io at this version. | Re-run the failed `crates-io` job. It skips the versions that are already there. |
| `homebrew` fails | Release is published with all assets and Latest; tap is stale. | Re-run the failed `homebrew` job. It only reads the artifacts and the published release. |
| `homebrew-verify` fails or is cancelled | Release is published and the tap is updated; only the macOS install check did not finish. | Re-run the failed `homebrew-verify` job alone (`gh run rerun <id> --failed`). It pushes nothing. |
| A full workflow re-run after a successful publish | Nothing is written: the script sees a published release, confirms its asset names and sizes, and compares the published `.sha256` contents with this run's rebuilt ones. A mismatch (the rebuilt tarball differs) fails the job so Homebrew is not updated from checksums that do not match the published tarballs. A published release that is missing assets is never modified; ship a new version. | None needed when it passes. |

GitHub cancels a job that waits 15 minutes for a hosted runner, which happens to the macOS jobs. [retry-unassigned-jobs.yml](../../.github/workflows/retry-unassigned-jobs.yml) runs [scripts/retry_unassigned_jobs.sh](../../scripts/retry_unassigned_jobs.sh) after the run ends and starts every such job again in one attempt, up to the fifth. All of them must start together: GitHub copies the others into the new attempt without the message that says no runner took them, so a later retry cannot find them. It leaves jobs that ran and failed alone, so when a run also has a real failure it starts only the first such job, and it does not re-run a workflow that concurrency cancelled after other jobs had already started. HTTP 404, 403, and 422 from a run or job that can no longer be retried are logged and leave the retry check green. Transient GitHub API 5xx and network errors are retried, then skipped the same way.

If no `release.yml` run exists for a tag, dispatch it on the existing tag (`gh workflow run release.yml --ref vX.Y.Z`); the script reuses the draft.

### Pre-release checklist

1. The change PR is green on CI and merged. Locally run only the scoped gates (`scripts/pre-pr-rust-gate`, `scripts/cargo-test -p <crate>`); CI is the workspace-wide gate and the developer machine must not repeat it.
2. The release-please PR is merged, which bumps the version, writes the changelog, and pushes the tag.
3. The tag's `release.yml` run is green. Its build-binaries job compiles `-p mxr -p mxr-chime-player -p mxr-mailmerge --release --locked` from a clean checkout, so it also proves the `cargo install --git` channel; nobody needs to rebuild the workspace locally to check it.
4. Post-release verification on a developer machine is download-only: `brew upgrade mxr && mxr version`, and `install.sh` into a temp dir. Neither compiles.

---

## Historical crates.io publishing

This section is retained as historical context from the earlier release design. It is not the current `mxr` release model, which publishes only the Rust SDK.

### Workspace publish order

Crates have dependencies on each other. They must be published in dependency order (leaf crates first):

```
1. mxr-core           # No internal dependencies
2. mxr-protocol       # Depends on: core
3. mxr-store          # Depends on: core
4. mxr-search         # Depends on: core
5. mxr-reader         # Depends on: core
6. mxr-provider-fake  # Depends on: core
7. mxr-provider-gmail # Depends on: core
8. mxr-provider-imap  # Depends on: core
9. mxr-provider-smtp  # Depends on: core
10. mxr-compose       # Depends on: core, store
11. mxr-rules         # Depends on: core, store
12. mxr-export        # Depends on: core, store, reader
13. mxr-sync          # Depends on: core, store, search
14. mxr-ai            # Depends on: core (behind feature flag)
15. mxr-daemon        # Depends on: most crates
16. mxr-tui           # Depends on: core, protocol
17. mxr-cli           # Depends on: core, protocol (the binary crate)
```

### Why publish individual crates?

- `mxr-core` is the stable API that community adapter authors depend on. It MUST be on crates.io as its own crate.
- Individual crates let users depend on just what they need (e.g., a tool that only needs the search engine can depend on `mxr-search`).
- It's the Rust ecosystem convention for workspace projects.

### crates.io API token

Store as a GitHub Actions secret: `CARGO_REGISTRY_TOKEN`. Generated from your crates.io account settings.

### Publish workflow

```yaml
name: Publish to crates.io
on:
  push:
    tags: ['v*']

jobs:
  publish:
    name: Publish crates
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - uses: Swatinem/rust-cache@v2

      - name: Verify version matches tag
        run: |
          TAG_VERSION="${GITHUB_REF#refs/tags/v}"
          CARGO_VERSION=$(grep '^version' Cargo.toml | head -1 | sed 's/.*"\(.*\)"/\1/')
          if [ "$TAG_VERSION" != "$CARGO_VERSION" ]; then
            echo "Tag version ($TAG_VERSION) does not match Cargo.toml version ($CARGO_VERSION)"
            exit 1
          fi

      - name: Publish crates in dependency order
        env:
          CARGO_REGISTRY_TOKEN: ${{ secrets.CARGO_REGISTRY_TOKEN }}
        run: |
          # Publish order: leaf crates first, binary crate last.
          # --no-verify skips rebuild (CI already verified).
          # Sleep between publishes to let crates.io index propagate.
          CRATES=(
            "crates/core"
            "crates/protocol"
            "crates/store"
            "crates/search"
            "crates/reader"
            "crates/providers/fake"
            "crates/providers/gmail"
            "crates/providers/imap"
            "crates/providers/smtp"
            "crates/compose"
            "crates/rules"
            "crates/export"
            "crates/sync"
            "crates/ai"
            "crates/daemon"
            "crates/tui"
            "crates/cli"
          )

          for crate in "${CRATES[@]}"; do
            echo "Publishing $crate..."
            cargo publish --manifest-path "$crate/Cargo.toml" --no-verify
            echo "Waiting for crates.io index to update..."
            sleep 30
          done
```

The `sleep 30` between publishes is necessary because crates.io needs time to index each crate before dependent crates can reference it. 30 seconds is conservative but safe. Some workspace publish tools (like `cargo-workspaces` or `cargo-release`) handle this automatically.

### Alternative: use `cargo-workspaces`

Instead of the manual publish script, use `cargo-workspaces` which handles dependency ordering and index propagation automatically:

```yaml
      - name: Install cargo-workspaces
        run: cargo install cargo-workspaces

      - name: Publish all crates
        env:
          CARGO_REGISTRY_TOKEN: ${{ secrets.CARGO_REGISTRY_TOKEN }}
        run: cargo workspaces publish --from-git --yes
```

`cargo-workspaces` resolves the publish order from the dependency graph and waits for index propagation. Simpler and less error-prone than the manual script. Recommended.

---

## Cross-compiled binary builds

The checked-in workflow builds release archives for Linux x86_64, macOS Apple Silicon (`aarch64-apple-darwin`, with `semantic-local,web-ui`), and macOS Intel (`x86_64-apple-darwin`, with `web-ui` only because `ort-sys` has no prebuilt x86_64 macOS binary). Linux ARM64 remains future packaging work.

### Target matrix

```
linux-x86_64        # x86_64-unknown-linux-gnu
macos-aarch64       # aarch64-apple-darwin (Apple Silicon)
```

No Windows target for v1. mxr depends on Unix sockets, XDG paths, and Unix-native tooling. Windows support is a future consideration, not a launch requirement.

### Binary naming

```
mxr-v0.1.0-linux-x86_64.tar.gz
mxr-v0.1.0-macos-aarch64.tar.gz
```

Each archive contains:
- `mxr` binary
- `mxr-chime-player` helper binary
- `LICENSE-MIT`
- `LICENSE-APACHE`
- `README.md`

### Build workflow

`.github/workflows/release.yml` runs on each `v*` tag, which release-please pushes after its release PR merges. Read the workflow for the exact steps; in order, its jobs are:

1. `plan` (Plan Release) checks that the tag matches the Cargo version and builds the target matrix.
2. `release-smoke` (Release CLI Smoke) runs the release-blocking CLI tests and the fake-provider launch proof, plus the live Gmail smoke when the CLI changed and its test credentials are set.
3. `build-binaries` (Build `<target>`) builds `cargo build --release --locked --target <target> -p mxr -p mxr-mailmerge --features semantic-local,web-ui` with the web SPA embedded. Linux x86_64 builds on `ubuntu-24.04` (pinned so binaries keep a glibc 2.39 floor instead of requiring glibc 2.43 from Ubuntu 26.04). macOS Apple Silicon builds on the self-hosted `mxr-builder` runner, where `.github/actions/self-hosted-rust-home` gives the job its own `CARGO_HOME`, `RUSTUP_HOME` and sccache port so it never touches the developer's toolchain. The macOS binary is signed and notarized, then archived with its SHA256.
4. `desktop` calls `desktop-signed.yml` to build the signed desktop app on the self-hosted `mxr-builder` runner.
5. `github-release` verifies the archive checksums, uploads the assets to the draft release release-please created, and only then publishes it.
6. `homebrew` (Homebrew tap update, Linux) renders the formula and cask, then pushes them to the tap. It runs after `github-release`, because the formula points at download URLs that are only public once the release is published.
7. `homebrew-verify` (Verify Homebrew install, macOS) runs `brew install` for the formula and the cask. It pushes nothing. A macOS runner that is cancelled before it starts leaves the tap updated and only this check missing.

`github-release` does not wait on either Homebrew job. Publishing comes first, so the tap never points at a draft's assets, and a Homebrew failure never unpublishes a release. The cost is that "published" does not mean "tap updated": a release can be live while Homebrew is still on the previous version until `homebrew` succeeds.

The build and signed desktop jobs have no Rust cache or `cache: npm` step: each release runs on a new tag, so a tag cannot restore another tag's cache, and on the self-hosted Mac runner `~/.npm` is already warm on disk (enforced by `scripts/release_workflow_test.sh`).

The macOS CLI builds keep compiled dependencies between releases with sccache, on
the runner's own disk (`SCCACHE_DIR`, 20 GB, set by
`.github/actions/self-hosted-rust-home`). Before 25 December 2026 `release.yml`
sent sccache to the GitHub Actions cache under the release tag, so no later
release could read it: the builds checked that day hit 0 to 11 of about 1,660
compiles. The signed desktop job did not have that setting. It already used
sccache on disk, in the developer's own cache folder, which is how it reused the
0.6.389 shell. Both jobs now use the runner's folder. Linux builds and the smoke
job run on fresh GitHub machines and use no compiler cache.

A cache that lasts between releases can return a stale crate when the crate reads
something sccache cannot see. sccache hashes the compiler, its flags, every source
file and `env!`/`option_env!` variable that rustc reports, and all `CARGO_*`
variables. For the CLI:

- Every in-repo crate except two takes the workspace version, so `CARGO_PKG_VERSION`
  changes in each release and they always compile again. The desktop shell keeps
  one version, which is why it alone went stale. The two exceptions
  (`vendor/hnsw_rs` and `vendor/imap-proto`) read no environment and embed no files.
- `include_str!` and the web app's `include_dir!` expand to file includes that
  rustc reports. The bundled Google and Microsoft client IDs use `option_env!`.
- `sqlx` macros read `.sqlx/` without reporting it. Only `mxr-store` uses them,
  and its version changes in each release.

"Verify the engine and web app are this release's" is the backstop: on both Mac
targets, `scripts/verify_release_binary.sh` fails the release unless the `mxr`
binary contains its own version and the web bundle that this build produced. Keep
that check while the cache lasts between releases. To clear the cache, delete the
`sccache` folder in the runner's Rust home.

Independent packages under `packages/` (nine standalone Rust crates) and the TypeScript SDK under `sdks/typescript/` are versioned in `release-please-config.json` and published via `.github/workflows/publish-packages.yml`: Rust `<crate>-v*` tags publish to crates.io, and `mxr-sdk-v*` tags publish `mxr-sdk` to npm with `id-token: write` OIDC provenance.

Package releases are published without a draft step, and GitHub marks a new release as Latest by default. The config therefore sets `"make-latest": false` for every release that release-please creates. Only `scripts/publish_github_release.sh` marks a release as Latest, after the app downloads are attached. Before this setting, `mxr-sdk-v0.1.9` became Latest on 23 December 2026 and broke the `releases/latest` download links, because `v0.6.370` had no downloads and did not take the marker back. On each package tag, the `latest-release` job in `publish-packages.yml` fails if Latest is not an app release with downloads.

---

## Changelog generation

### Option 1: git-cliff (recommended)

`git-cliff` generates changelogs from conventional commits. Add a `cliff.toml` config:

```toml
# cliff.toml
[changelog]
header = "# Changelog\n\n"
body = """
{% for group, commits in commits | group_by(attribute="group") %}
### {{ group | upper_first }}
{% for commit in commits %}
- {{ commit.message | upper_first }} ({{ commit.id | truncate(length=7, end="") }})\
{% endfor %}
{% endfor %}
"""
trim = true

[git]
conventional_commits = true
filter_unconventional = true
commit_parsers = [
    { message = "^feat", group = "Features" },
    { message = "^fix", group = "Bug Fixes" },
    { message = "^doc", group = "Documentation" },
    { message = "^perf", group = "Performance" },
    { message = "^refactor", group = "Refactoring" },
    { message = "^ci", group = "CI" },
    { message = "^chore", skip = true },
    { message = "^style", skip = true },
]
```

In the current flow, release-please writes `CHANGELOG.md` in the release PR, and `release.yml` runs `git cliff <previous-published-tag>..<tag> --tag <tag>` only to render the GitHub Release body. The range starts at the last published (non-draft) release, so a release that failed and stayed a draft still has its changes in the next release body. GitHub rejects a body over 125,000 characters. When no earlier published release exists, or the ranged notes are over 120,000 characters, the workflow renders `git cliff --current` (the current tag only). If the body is still over the limit, the step fails before anything is uploaded. Nobody generates the changelog or tags by hand.

### Option 2: GitHub's auto-generated release notes

The `softprops/action-gh-release` action can use GitHub's built-in release notes generation. Simpler but less control over formatting. Set `generate_release_notes: true` and remove the manual changelog step.

### Commit convention

Use conventional commits for clean changelog generation:

```
feat: add IMAP adapter
fix: handle expired OAuth token gracefully
docs: add search syntax reference
refactor: simplify sync engine delta tracking
perf: batch Tantivy index commits
ci: add aarch64 Linux build target
chore: update dependencies
```

This should be documented in `CONTRIBUTING.md` and enforced with a commit message lint in CI (optional but recommended):

```yaml
  commit-lint:
    name: Commit Message Lint
    runs-on: ubuntu-latest
    if: github.event_name == 'pull_request'
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0
      - uses: wagoid/commitlint-github-action@v5
        with:
          configFile: .commitlintrc.yml
```

---

## Homebrew

### Homebrew formula

Create a formula that installs from the pre-built binary.

The formula template lives at [packaging/homebrew/mxr.rb](../../packaging/homebrew/mxr.rb). The release workflow renders it with the current version and checksums, then pushes the result to `planetaryescape/homebrew-mxr`.

```ruby
# Formula/mxr.rb
class Mxr < Formula
  desc "Local-first terminal email client"
  homepage "https://github.com/planetaryescape/mxr"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/planetaryescape/mxr/releases/download/v__VERSION__/mxr-v__VERSION__-macos-aarch64.tar.gz"
      sha256 "__SHA256_MACOS_AARCH64__"
    end

    on_intel do
      url "https://github.com/planetaryescape/mxr/releases/download/v__VERSION__/mxr-v__VERSION__-macos-x86_64.tar.gz"
      sha256 "__SHA256_MACOS_X86_64__"
    end
  end

  on_linux do
    depends_on "dbus"

    on_intel do
      url "https://github.com/planetaryescape/mxr/releases/download/v__VERSION__/mxr-v__VERSION__-linux-x86_64.tar.gz"
      sha256 "__SHA256_LINUX_X86_64__"
    end
  end

  def install
    if File.exist?("bin/mxr")
      bin.install "bin/mxr-runtime", "bin/mxr"
    else
      bin.install "mxr"
    end
    bin.install "mxr-chime-player"
    bin.install "mxr-mailmerge"
    prefix.install "LICENSE-MIT"
    prefix.install "LICENSE-APACHE"
    prefix.install "README.md"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/mxr version")
  end
end
```

### Auto-update formula and cask on release

The checked-in release workflow updates the Homebrew tap on `ubuntu-24.04` when CLI artifacts changed, then verifies the tap on `macos-15` in a separate job so a cancelled macOS runner never leaves Homebrew a release behind:

```yaml
  homebrew:
    name: Homebrew tap update
    runs-on: ubuntu-24.04
    needs: [plan, github-release]
    if: needs.plan.outputs.cli_changed == 'true' && needs.github-release.result == 'success'
    outputs:
      has_cask: ${{ steps.cask.outputs.has_cask }}
    steps:
      - uses: actions/checkout@v7
      - uses: actions/download-artifact@v8
        with:
          path: artifacts
          merge-multiple: true
      - name: Render formula
        run: |
          VERSION="${GITHUB_REF#refs/tags/v}"
          bash ./scripts/render_homebrew_formula.sh "$VERSION" artifacts Formula/mxr.rb
      - name: Render cask
        id: cask
        run: |
          VERSION="${GITHUB_REF#refs/tags/v}"
          DMG_CHECKSUM="artifacts/mxr-desktop-${VERSION}-aarch64.dmg.sha256"
          if [ -f "$DMG_CHECKSUM" ]; then
            bash ./scripts/render_homebrew_cask.sh "$VERSION" artifacts Casks/mxr-desktop.rb
            echo "HAS_CASK=true" >> "$GITHUB_ENV"
            echo "has_cask=true" >> "$GITHUB_OUTPUT"
          else
            echo "::warning ::Desktop DMG checksum not found; skipping Homebrew cask update for this release."
            echo "HAS_CASK=false" >> "$GITHUB_ENV"
            echo "has_cask=false" >> "$GITHUB_OUTPUT"
          fi
      - name: Update tap formula and cask
        env:
          COMMITTER_TOKEN: ${{ secrets.HOMEBREW_TAP_TOKEN }}
        run: |
          if [ -z "$COMMITTER_TOKEN" ]; then
            echo "::error ::HOMEBREW_TAP_TOKEN is required to update the Homebrew tap."
            exit 1
          fi
          VERSION="${GITHUB_REF#refs/tags/v}"
          git clone "https://x-access-token:${COMMITTER_TOKEN}@github.com/planetaryescape/homebrew-mxr.git" tap
          mkdir -p tap/Formula tap/Casks
          cp Formula/mxr.rb tap/Formula/mxr.rb
          git -C tap add Formula/mxr.rb
          if [ "${HAS_CASK:-false}" = "true" ] && [ -f Casks/mxr-desktop.rb ]; then
            cp Casks/mxr-desktop.rb tap/Casks/mxr-desktop.rb
            git -C tap add Casks/mxr-desktop.rb
          fi
          if git -C tap diff --cached --quiet; then
            echo "No Homebrew formula or cask changes"
            exit 0
          fi
          git -C tap config user.name "github-actions[bot]"
          git -C tap config user.email "41898282+github-actions[bot]@users.noreply.github.com"
          git -C tap commit -m "mxr ${VERSION}"
          git -C tap push origin HEAD:main

  homebrew-verify:
    name: Verify Homebrew install (macOS)
    runs-on: macos-15
    needs: [plan, homebrew]
    if: needs.plan.outputs.cli_changed == 'true' && needs.homebrew.result == 'success'
    steps:
      - name: Verify Homebrew install
        run: |
          brew update
          brew install planetaryescape/mxr/mxr
          mxr version
      - name: Verify Homebrew cask install
        if: needs.homebrew.outputs.has_cask == 'true'
        run: |
          brew install --cask planetaryescape/mxr/mxr-desktop
          test -d /Applications/mxr.app
          spctl --assess --type execute -vv /Applications/mxr.app || true
          brew uninstall --cask mxr-desktop
```

This pushes updated URLs and SHA256 checksums for `Formula/mxr.rb` on every CLI-affecting release, and updates `Casks/mxr-desktop.rb` when the desktop DMG checksum is present.

### User installation

```bash
# Add tap (one time)
brew tap planetaryescape/mxr

# Install
brew install mxr

# Update
brew upgrade mxr
```

---

## Other package managers (future)

### AUR (Arch Linux)

Create an `mxr-bin` AUR package that installs the pre-built binary, and an `mxr` AUR package that builds from source. This is community-maintained territory, but having the PKGBUILD ready in the repo helps:

```
packaging/
├── aur/
│   ├── mxr-bin/PKGBUILD       # Pre-built binary
│   └── mxr/PKGBUILD           # Build from source
├── homebrew/
│   └── mxr.rb                  # Formula template
└── deb/                         # Future: .deb package
```

### Nix

A `flake.nix` in the repo root enables Nix users to install directly:

```bash
nix profile install github:planetaryescape/mxr
```

This is low effort (the Rust build is straightforward) and serves a vocal segment of the target audience.

### cargo-binstall

If the binary release naming follows the `cargo-binstall` convention (which our naming does), users can install pre-built binaries via:

```bash
cargo binstall mxr
```

No extra work needed if the GitHub Release assets follow the naming pattern `{name}-v{version}-{target}.tar.gz`, which ours do.

---

## Docs site deployment

The release workflow does not deploy the docs site. The docs site lives in
`site/`, builds with Astro/Starlight, and deploys to Cloudflare Pages
(`mxr-mail`, serving `https://mxr.sh` and `https://www.mxr.sh`) as a Direct
Upload project on branch `main`. Merging changes under `site/` to `main` runs
the CI build check but does not auto-deploy production.

Follow the [site deployment steps](../../CONTRIBUTING.md#deploy-the-site).
Check the response headers against the [docs site configuration](19-addendum-docs-site.md).

---

## Release GitHub secrets

| Secret | Purpose |
|---|---|
| `RELEASE_PLEASE_TOKEN` | PAT with `contents:write` + `workflows` so release-please tag pushes trigger `release.yml`. When it expires, `release-please.yml` fails on `main` and release PRs stop updating; rotate it. Never populate it from `gh auth token`. |
| `CARGO_REGISTRY_TOKEN` | crates.io token that publishes the Rust SDK crates (`release.yml`) and the packages under `packages/` (`publish-packages.yml`). It needs the publish-new and publish-update scopes. |
| `HOMEBREW_TAP_TOKEN` | GitHub PAT with push access to the homebrew-tap repo |
| `OUTLOOK_CLIENT_ID` | Optional bundled Outlook OAuth app client id compiled into release artifacts. |
| `APPLE_CERT_P12_BASE64` | Optional Developer ID Application cert exported as `.p12`, then `base64 -i cert.p12 \| pbcopy`. When absent, macOS release artifacts ship unsigned. |
| `APPLE_CERT_PASSWORD` | Optional password used when exporting the `.p12`; required only when `APPLE_CERT_P12_BASE64` is set. |
| `APPLE_KEYCHAIN_PASSWORD` | Optional throwaway password used to unlock the temporary CI keychain; required only when `APPLE_CERT_P12_BASE64` is set. |
| `APPLE_DEVELOPER_ID` | Optional identity name passed to `codesign --sign` — typically `Developer ID Application: Your Name (TEAMID)`. When absent, signing is skipped. |
| `APPLE_ID` | Optional Apple account email for `notarytool submit`; required only for notarization. |
| `APPLE_TEAM_ID` | Optional 10-char alphanumeric team identifier; required only for notarization. |
| `APPLE_APP_SPECIFIC_PASSWORD` | Optional app-specific password generated at appleid.apple.com. Required only for CLI notarization. |
| `APPLE_CERTIFICATE` | Optional base64-encoded Developer ID Application `.p12` certificate used by `.github/workflows/desktop-signed.yml` to sign the macOS desktop DMG. |
| `APPLE_CERTIFICATE_PASSWORD` | Optional password for `APPLE_CERTIFICATE` in `.github/workflows/desktop-signed.yml`. |
| `APPLE_SIGNING_IDENTITY` | Optional Developer ID signing identity name passed to Tauri in `.github/workflows/desktop-signed.yml`. |
| `KEYCHAIN_PASSWORD` | Optional throwaway password for the temporary CI keychain in `.github/workflows/desktop-signed.yml`. |
| `APPLE_API_ISSUER` | Optional App Store Connect API issuer UUID for desktop app and DMG notarization in `.github/workflows/desktop-signed.yml`. |
| `APPLE_API_KEY` | Optional App Store Connect API key id for desktop app and DMG notarization in `.github/workflows/desktop-signed.yml`. |
| `APPLE_API_PRIVATE_KEY` | Optional App Store Connect API `.p8` private key for desktop app and DMG notarization in `.github/workflows/desktop-signed.yml`. |
| `GMAIL_CLIENT_ID` | Optional bundled Gmail OAuth client id. For v1 this is an unverified fallback; official Gmail setup advice is user-created OAuth clients. When set with `GMAIL_CLIENT_SECRET`, it is compiled into release artifacts by default. |
| `GMAIL_CLIENT_SECRET` | Optional bundled Gmail OAuth client secret. Must be set with `GMAIL_CLIENT_ID`, or both omitted. |
| `MXR_GMAIL_TEST_CLIENT_ID` | Optional live Gmail E2E smoke test client id for release runs. |
| `MXR_GMAIL_TEST_CLIENT_SECRET` | Optional live Gmail E2E smoke test client secret. |
| `MXR_GMAIL_TEST_REFRESH_TOKEN` | Optional live Gmail E2E smoke refresh token. When any live smoke secret is absent, release skips the live Gmail smoke. |

For CLI-affecting release tags, deterministic CLI/provider tests remain
release-blocking. Live Gmail smoke, macOS signing, and notarization are
opportunistic: they run when their secrets are configured and skip with a
warning when secrets are absent. Unsigned macOS binaries are accepted for v1;
document the Gatekeeper warning in install/release notes instead of blocking
the release. Docs-only or version-only tags still skip binary artifacts via
`scripts/release_change_scope.sh`. Every release run first verifies that
the tag (for example `v0.5.47`) matches `workspace.package.version` in
`Cargo.toml` via `scripts/release_version_gate.sh`.

---

## Complete release flow (end to end)

```
1. Developer merges a PR with conventional commits (at least one feat:/fix:) to main
2. CI runs on main: secret scan, release gate scripts, and any changed Rust/web/docs
   lanes that the PR did not already pass on the same files
3. release-please.yml opens or updates the release PR (version bump in
   Cargo.toml, Cargo.lock, manifest, CHANGELOG.md)
4. Developer merges the release PR (gh pr merge --squash --admin)
5. release-please pushes vX.Y.Z using RELEASE_PLEASE_TOKEN and creates the
   GitHub Release as a draft (no manual tag, version bump or changelog step)
6. Tag push triggers release.yml:
   a. Verify tag version matches Cargo.toml version
   b. If artifacts changed, build Linux x86_64 (`ubuntu-24.04`), macOS Apple Silicon (`mxr-builder`), and macOS Intel (`x86_64-apple-darwin`) CLI binaries plus the macOS desktop DMGs (`desktop` and `desktop-intel` calling `desktop-signed.yml` on `mxr-builder`)
   c. If artifacts changed, generate SHA256 checksums, upload binaries, desktop DMGs, updater archives, and checksums to the draft release, verify them, and publish it as Latest with the changelog (docs-only or version-only tags publish the release without binary assets and with `--latest=false`)
   d. If artifacts changed, update Homebrew formula and desktop cask, and publish the Rust SDK to crates.io (after publication)
7. Done. Users can now:
   - cargo install --git https://github.com/planetaryescape/mxr --tag vX.Y.Z --locked mxr
   - brew install planetaryescape/mxr/mxr
   - brew install --cask planetaryescape/mxr/mxr-desktop
   - Download binary or desktop DMG from GitHub Releases
```

After merging changes to the site or CLI help snapshots, [publish the docs](#docs-site-deployment) separately.

Production traffic does not go through Vercel. `site/vercel.json` turns off the
deployments that the old Vercel project started for each push.

---

## Decision records

**D066: Semantic versioning with conventional commits**

**Chosen**: Semver for versions. Conventional commits for changelog generation via git-cliff.

**Why**: Semver is the Rust ecosystem standard. Conventional commits enable automated changelog generation, which saves manual effort on every release. git-cliff is a Rust-native tool that parses conventional commits into grouped changelogs. The alternative (manually writing changelogs) doesn't scale and is error-prone.

**D067: Native release builds for current binary targets**

**Chosen**: Build Linux x86_64 natively on Linux runners and macOS Apple Silicon natively on macOS runners. Keep `cross` available only if future Linux ARM64 or musl targets return.

**Why**: This matches `.github/workflows/release.yml`: the current matrix is `x86_64-unknown-linux-gnu` and `aarch64-apple-darwin`, both with `semantic-local,web-ui` enabled and never `langfuse`, the developer-only feature that traces model calls (D150); CI's Clippy job fails if `opentelemetry` enters that feature set's dependency tree. The macOS build runs on a self-hosted runner (`mxr-builder`) on a developer's Mac, as that user. It gets a `CARGO_HOME`, `RUSTUP_HOME` and sccache server port of its own under the runner's tool cache, set by the local action `.github/actions/self-hosted-rust-home`: on the user's own, rust-cache's save step deleted `~/.cargo/bin/rustup` and every unpacked crate after each release, which broke the user's builds mid-compile, and the first run killed the user's sccache server. Neither `release-smoke` nor the build job uses `Swatinem/rust-cache`: releases run on new tags and caches are scoped to the ref, so a tag cache cannot be restored by later releases (enforced by `scripts/release_workflow_test.sh`); `sccache` handles compile reuse. The older musl/cross plan was useful launch thinking, but it is not the present release contract.

**D068: Workspace publish via cargo-workspaces**

**Chosen**: Use `cargo-workspaces` to publish all crates in dependency order with automatic index propagation handling.

**Why**: Manual publish scripts are fragile (wrong order, insufficient sleep between publishes, partial failures). `cargo-workspaces` resolves the dependency graph automatically, waits for crates.io index propagation, and handles the workspace publish as a single atomic-ish operation. It's the standard tool for Rust workspace releases.

**D069: Homebrew tap with auto-update on release**

**Chosen**: Maintain a separate `homebrew-mxr` tap repository. Auto-update the formula via `bump-homebrew-formula-action` on every release.

**Why**: Homebrew is the standard package manager for macOS power users (our target audience). A tap is simpler than getting into homebrew-core (which requires popularity thresholds). Auto-updating the formula eliminates a manual step from the release process. The formula installs pre-built binaries for speed.

**D070: No Windows builds in v1**

**Chosen**: No Windows target for initial releases.

**Why**: mxr depends on Unix sockets for daemon IPC, XDG directory conventions, `xdg-open` for browser launching, and Unix-native tools. Windows support would require significant platform abstraction work (named pipes instead of Unix sockets, different directory conventions, different process management). The target audience (terminal power users running vim) is overwhelmingly on Linux and macOS. Windows support can be added later if demand justifies the effort, or via WSL which works today.

**D071: cargo-binstall compatibility for free**

**Chosen**: Name binary release assets following the cargo-binstall naming convention.

**Why**: Zero extra work. If the GitHub Release assets are named `{name}-v{version}-{target}.tar.gz` (which ours are), cargo-binstall can install pre-built binaries automatically. This gives users a fast install path (`cargo binstall mxr`) without the 5+ minute source build, and it requires no infrastructure beyond what we already build.
