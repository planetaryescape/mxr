---
title: Public Rust crates
description: Build on mxr with the Rust SDK, or use its standalone email crates.
---

mxr ships one user-facing CLI alongside companion binaries (`mxr-chime-player` and `mxr-mailmerge`). Most workspace crates stay private on purpose.

## Build an app on mxr with the Rust SDK

[`mxr-sdk`](https://crates.io/crates/mxr-sdk) is the Rust SDK. It gives
your app typed access to every daemon operation, live events and a fake daemon
for tests. The mxr terminal interface uses the same public API.

```bash
cargo add mxr-sdk
```

Read the [API documentation](https://docs.rs/mxr-sdk) and the
[example app](https://github.com/planetaryescape/mxr/blob/main/sdks/rust/examples/inbox.rs).
Below 1.0 any release can change the API, so pin an exact version if you need
upgrades to be deliberate. `mxr-core`, `mxr-config`, `mxr-protocol` and
`mxr-transport` are on crates.io only because the SDK depends on them.

The npm package with the same name is the
[TypeScript client](/reference/bridge/#typescript-client-mxr-sdk). See the
[SDKs guide](/guides/sdks/) for Rust, TypeScript, Swift, Blood, and the shared conformance suite.

## Standalone email crates

Nine smaller email crates are public Rust packages hosted under `packages/` in
this repository and published independently to crates.io.

## Check what mxr consumes

```bash
cargo tree -p mxr-search -i mail-query
cargo tree -p mxr-sync -i mail-threading
cargo tree -p mxr-mail-parse -i list-unsubscribe
cargo tree -p mxr-export -i mailbox-formats
cargo tree -p mxr -i mail-signs
cargo tree -p mxr -i mail-judge
cargo tree -p mxr-updates -i mail-codes
cargo tree -p mxr-deliveries -i mail-parcels
```

What you get: the exact registry crate version currently wired into this mxr checkout.

Do not assume the newest crates.io release is the version mxr consumes.
Docs-only and metadata patch releases can ship without requiring mxr to
move immediately. Check the two surfaces separately:

```bash
# Version pinned by this mxr checkout:
cargo tree -p mxr-search -i mail-query

# Registry metadata from Cargo's local index/cache:
cargo info mail-query
```

What you get: the app-consumed version first, then Cargo's registry
metadata for the package. If you need the release-sensitive newest
version, confirm on crates.io as well.

| Crate | Contract | Source | mxr consumer |
|---|---|---|---|
| [`mail-query`](https://crates.io/crates/mail-query) | Gmail-style search parser and typed AST | [`packages/mail-query`](https://github.com/planetaryescape/mxr/tree/main/packages/mail-query) | `mxr-search` |
| [`mail-threading`](https://crates.io/crates/mail-threading) | RFC 5256 / JWZ client-side threading | [`packages/mail-threading`](https://github.com/planetaryescape/mxr/tree/main/packages/mail-threading) | `mxr-sync` |
| [`list-unsubscribe`](https://crates.io/crates/list-unsubscribe) | RFC 2369 / RFC 8058 unsubscribe header parsing | [`packages/list-unsubscribe`](https://github.com/planetaryescape/mxr/tree/main/packages/list-unsubscribe) | `mxr-mail-parse` |
| [`mailbox-formats`](https://crates.io/crates/mailbox-formats) | mbox variants and Maildir reader/writer | [`packages/mailbox-formats`](https://github.com/planetaryescape/mxr/tree/main/packages/mailbox-formats) | `mxr-export` |
| [`mail-signs`](https://crates.io/crates/mail-signs) | Context words and phrases around values in email | [`packages/mail-signs`](https://github.com/planetaryescape/mxr/tree/main/packages/mail-signs) | `mxr`, `mail-judge`, `mail-codes`, `mail-parcels` |
| [`mail-judge`](https://crates.io/crates/mail-judge) | On-device email classification with reasons | [`packages/mail-judge`](https://github.com/planetaryescape/mxr/tree/main/packages/mail-judge) | `mxr`, `mxr-core` |
| [`mail-codes`](https://crates.io/crates/mail-codes) | On-device sign-in code extraction | [`packages/mail-codes`](https://github.com/planetaryescape/mxr/tree/main/packages/mail-codes) | `mxr-updates` |
| [`mail-parcels`](https://crates.io/crates/mail-parcels) | On-device parcel and tracking extraction | [`packages/mail-parcels`](https://github.com/planetaryescape/mxr/tree/main/packages/mail-parcels) | `mxr-deliveries` |
| [`mail-conformance`](https://crates.io/crates/mail-conformance) | Cross-app 101-test black-box IMAP, SMTP, TLS, POP3, and JMAP email client conformance suite | [`packages/mail-conformance`](https://github.com/planetaryescape/mxr/tree/main/packages/mail-conformance) | Conformance runner for `mxr` and other clients |

## Use one directly

Add the package you need:

```bash
cargo add mail-query
cargo add mail-threading
cargo add list-unsubscribe
cargo add mailbox-formats
cargo add mail-signs
cargo add mail-judge
cargo add mail-codes
cargo add mail-parcels
cargo install mail-conformance
```

What you get: the standalone package, not the mxr daemon, store, or provider model.

## Know the boundary

The crate owns the portable contract. mxr owns local execution policy.

`mail-query`, for example, parses Gmail-style search syntax into an AST. mxr then maps that AST onto SQLite, Tantivy, and semantic search. Parser support does not always mean Gmail-identical execution over local data.

Inspect the two sides separately:

```bash
cargo info mail-query
rg -n "mail_query|register_filter|QueryNode" core/search
```

What you get: package metadata from crates.io, then the mxr-specific execution layer that consumes it.

## Maintain the docs

When one of these crates publishes a new patch, update package docs under
`packages/<name>/` first. Then decide whether mxr needs a dependency bump in
the root `Cargo.toml`.

```bash
rg -n "mail-query|mail-threading|list-unsubscribe|mailbox-formats|mail-signs|mail-judge|mail-codes|mail-parcels|mail-conformance" \
  Cargo.toml core/*/Cargo.toml packages/*/Cargo.toml Cargo.lock README.md CONTRIBUTING.md docs site/src/content/docs
```

What you get: every mxr doc or manifest that names the public crates.
Patch claims about mxr's consumed version only when `Cargo.toml` or
`Cargo.lock` changes.

## See also

- [Conformance tests](/reference/conformance/)
- [Search workflow](/guides/search/)
- [CLI concepts](/reference/cli/concepts/)
