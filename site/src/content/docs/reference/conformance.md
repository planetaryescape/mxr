---
title: Conformance tests
description: Cross-app email client conformance suite and provider adapter checks.
---

## Cross-app email client conformance (`mail-conformance`)

[`mail-conformance`](https://crates.io/crates/mail-conformance) ([`packages/mail-conformance`](https://github.com/planetaryescape/mxr/tree/main/packages/mail-conformance)) is a black-box, RFC 2119-traced conformance suite that tests any email client over harness-owned loopback IMAP4rev1/rev2 (`CONDSTORE`, `QRESYNC`, `UIDPLUS`, `MOVE`, `SPECIAL-USE`, `NAMESPACE`, `IDLE`, `UTF8=ACCEPT`, implicit TLS, `STARTTLS`, `STRIPTLS`, pre-TLS injection, and fault injection), SMTP, HTTP/HTTPS trap, POP3, and JMAP servers.

It runs 101 tests across 14 capability-gated profiles (83 `MUST` / `MUST NOT`, 18 `SHOULD`, 41 negative or adversarial) against any client that implements the JSON-over-stdio driver protocol, and generates side-by-side Markdown scorecards and RFC traceability matrices:

```bash
cargo install mail-conformance
mail-conformance list
mail-conformance matrix --out spec-matrix.md
mail-conformance run --driver "python3 packages/mail-conformance/drivers/mxr-driver.py"
mail-conformance compare mxr.json himalaya.json notmuch.json neomutt.json python-ref.json
```

Bundled drivers cover `mxr`, Himalaya v3, `notmuch + mbsync`, NeoMutt (SMTP send), and a Python 3 stdlib reference baseline.

Measured 5-app scorecard against the full 101-test loopback harness (16 December 2026). Scores use full-suite totals (`passed / 101` and `must_passed / 83`) so skipped protocols and capabilities are not hidden:

| App | Pass | Fail | Skip | MUST Score | Overall | Key findings |
|---|---:|---:|---:|---:|---:|---|
| `mxr` (v0.6.338) | 101 | 0 | 0 | 83/83 (100.0%) | 101/101 (100.0%) | Passes every test across all 14 profiles: core (including custom IMAP keywords), MIME torture, threading, sync recovery (QRESYNC, IDLE push, `NOMODSEQ`, Modified UTF-7, `OVERQUOTA`), compose/send (including draft CRUD), transport TLS (implicit TLS, STARTTLS, STRIPTLS refusal, pre-TLS injection isolation, strict auth), search, safety (including live RFC 8058 POST and forged `Authentication-Results`), modern EAI (`UTF8=ACCEPT`, `SMTPUTF8`), stateful fuzz, iMIP, JMAP (session discovery, `cannotCalculateChanges` recovery, `EmailSubmission/set`), POP3 (`UIDL` sync, `DELE` commit on `QUIT`), and crypto-MIME. |
| `himalaya` (v3.0.0) | 58 | 10 | 33 | 47/83 (56.6%) | 58/101 (57.4%) | Passes 14/16 sync-recovery, 6/7 search, 2/2 crypto-mime, and 2/2 stateful-fuzz. Fails UW-IMAP 6-level torture, 250-level bomb, `--to` CRLF injection, Mailsploit NUL, BiDi RLO, raw `<script>` output, missing `INTERNALDATE` fallback, and `\Draft` flag on `--save Drafts`. |
| `notmuch` (0.37) + `mbsync` (1.4.4) | 51 | 15 | 35 | 42/83 (50.6%) | 51/101 (50.5%) | Passes 7/7 search, 4/7 transport-tls, 2/2 stateful-fuzz, and 2/2 crypto-mime. `mbsync 1.4.4` crashes with SIGSEGV (exit 139) on pre-TLS STARTTLS injection and fails `UIDVALIDITY` reset; `notmuch` fails `References` vs `In-Reply-To`, duplicate `Message-ID` drop, epoch-1970 missing Date, Mailsploit LF, BiDi RLO, and path traversal. |
| `neomutt` (20220429, SMTP batch) | 9 | 1 | 91 | 9/83 (10.8%) | 9/101 (8.9%) | Passes 7/14 compose-send and 2/7 transport-tls in SMTP batch mode. Fails CRLF header injection in `-s`. |
| `python-reference` (Python 3.14) | 101 | 0 | 0 | 83/83 (100.0%) | 101/101 (100.0%) | Stdlib reference baseline covering all 14 profiles. |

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

## Cross-SDK conformance (`sdks/conformance`)

[`sdks/conformance`](https://github.com/planetaryescape/mxr/tree/main/sdks/conformance) verifies client SDKs across languages and wire transports against a real isolated `mxr` daemon and a fault-injecting proxy. Each SDK implements a small JSON-lines driver using only its public API.

Run all available drivers from the repository root, or run one driver directly:

```bash
bash scripts/check-sdk-conformance.sh
node sdks/conformance/runner.mjs run --driver "node sdks/conformance/drivers/ts-http.mjs"
```

Six drivers pass the suite:

| SDK | Driver | Transport |
| --- | --- | --- |
| Rust (`mxr-sdk`) | `sdks/conformance/drivers/rust` | Direct IPC |
| TypeScript (`mxr-sdk`) | `sdks/conformance/drivers/ts-http.mjs` | HTTP and SSE |
| TypeScript (`mxr-sdk/node`) | `sdks/conformance/drivers/ts-ipc.mjs` | Direct IPC |
| Swift (`MxrHTTP`) | `sdks/conformance/drivers/swift-driver` (`MxrSwiftHTTPDriver`) | HTTP and SSE |
| Swift (`MxrIPC`) | `sdks/conformance/drivers/swift-driver` (`MxrSwiftIPCDriver`) | Direct IPC |
| Blood (`mxr_sdk`) | `sdks/conformance/drivers/blood` | Direct IPC |

The 15-case suite checks profile and own-host discovery, `selection_changed` detection, protocol handshakes, safe-read retry without retrying mutations, HTTP 401 token-refresh deduplication, request timeouts and cancellation, workspace conflict detection, live event reconnects with lag and unknown-event tolerance, mail read and search roundtrips, SHA-256 verified attachment download, and recoverable archive preview, submit, and wait workflows. See the [SDKs guide](/guides/sdks/) for setup and usage.
