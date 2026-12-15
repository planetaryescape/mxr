---
title: Conformance tests
description: Reusable adapter checks exported from mxr-provider-fake.
---

## Purpose

`mxr-provider-fake` exports conformance helpers so adapter authors can verify that a provider satisfies the mxr trait contract before wiring it into the daemon.

## Sync conformance

```rust
use mxr_provider_fake::conformance;

conformance::run_sync_conformance(&provider).await;
```

The sync checks validate:

- `sync_labels` returns usable labels
- Initial sync returns messages with bodies
- Cursors advance
- Attachments can be fetched when present
- Mutation methods succeed
- Label management works when label support is advertised

## Send conformance

```rust
use mxr_provider_fake::conformance;

conformance::run_send_conformance(&provider).await;
```

The send checks validate:

- Sending returns a receipt
- Timestamps are sane
- Draft save does not fail

## Canonical fixtures

`mxr-provider-fake::fixtures` also exports:

- Canonical fixture dataset
- Sample draft
- Sample from-address

Use those to build provider-specific tests around your adapter.

## Package conformance

Some mxr behavior comes from standalone public crates that live under `packages/`
in this repository and publish independently to crates.io. Their conformance
tests live with each package under `packages/<name>`, not inside the adapter
suite. Each package owns the portable contract; mxr owns only the local
execution policy around that contract.

| Behavior | Package | Source | mxr consumer |
|---|---|---|---|
| RFC 5256 / JWZ threading | [`mail-threading`](https://crates.io/crates/mail-threading) | [`packages/mail-threading`](https://github.com/planetaryescape/mxr/tree/main/packages/mail-threading) | `mxr-sync` |
| RFC 2369 / RFC 8058 unsubscribe headers | [`list-unsubscribe`](https://crates.io/crates/list-unsubscribe) | [`packages/list-unsubscribe`](https://github.com/planetaryescape/mxr/tree/main/packages/list-unsubscribe) | `mxr-mail-parse` |
| Gmail-style search parser and AST | [`mail-query`](https://crates.io/crates/mail-query) | [`packages/mail-query`](https://github.com/planetaryescape/mxr/tree/main/packages/mail-query) | `mxr-search` |
| mbox and Maildir formats | [`mailbox-formats`](https://crates.io/crates/mailbox-formats) | [`packages/mailbox-formats`](https://github.com/planetaryescape/mxr/tree/main/packages/mailbox-formats) | `mxr-export` |

Check which package backs a local behavior:

```bash
cargo tree -p mxr-sync -i mail-threading
cargo tree -p mxr-mail-parse -i list-unsubscribe
cargo tree -p mxr-search -i mail-query
cargo tree -p mxr-export -i mailbox-formats
```

Use `packages/<name>/testdata/` for portable JSON fixtures and coverage matrices.
Use `mxr-provider-fake::conformance` for provider adapter behavior.
