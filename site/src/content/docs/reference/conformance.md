---
title: Conformance tests
description: Cross-app email client conformance suite and provider adapter checks.
---

## Cross-app email client conformance (`mail-conformance`)

[`mail-conformance`](https://crates.io/crates/mail-conformance) ([`packages/mail-conformance`](https://github.com/planetaryescape/mxr/tree/main/packages/mail-conformance)) is a black-box conformance suite that tests any email client over loopback IMAP4rev1 (`CONDSTORE`, `UIDPLUS`, `MOVE`, `SPECIAL-USE`, `IDLE`, fault injection) and SMTP.

It runs 24 tests across 6 profiles (`core`, `threading`, `sync-recovery`, `compose-send`, `search`, `safety`) against any client that implements the JSON-over-stdio driver protocol, and produces side-by-side Markdown scorecards:

```bash
cargo install mail-conformance
mail-conformance list
mail-conformance run --driver "python3 packages/mail-conformance/drivers/mxr-driver.py"
mail-conformance compare mxr.json himalaya.json notmuch.json neomutt.json python-ref.json
```

Bundled drivers cover `mxr`, Himalaya v3, `notmuch + mbsync`, NeoMutt (SMTP send), and a Python 3 stdlib reference baseline.

Measured cross-app scorecard against the same loopback IMAP4rev1 and SMTP harness:

| App | Pass | Fail | Skip | Score (applicable) | Finding |
|---|---:|---:|---:|---:|---|
| `mxr` (0.6.327) | 24 | 0 | 0 | 24/24 (100%) | Passes all 6 profiles. |
| `himalaya` (v3.0.0) | 18 | 1 | 5 | 18/19 (95%) | Fails HTML XSS sanitisation; skips threading and unsubscribe. |
| `notmuch` (0.37) + `mbsync` (1.4.4) | 17 | 1 | 6 | 17/18 (94%) | Fails `UIDVALIDITY` reset recovery; skips compose and unsubscribe. |
| `neomutt` (20220429, SMTP batch) | 2 | 1 | 21 | 2/3 (67%) | Fails CRLF header injection in `-s`. |
| `python-reference` (Python 3.14) | 24 | 0 | 0 | 24/24 (100%) | Stdlib reference baseline. |

## Provider adapter conformance (`mxr-provider-fake`)

`mxr-provider-fake` exports internal conformance helpers so adapter authors can verify that a provider satisfies the mxr trait contract before wiring it into the daemon.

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
