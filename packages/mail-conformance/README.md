# mail-conformance

`mail-conformance` is a black-box conformance test suite and CLI for email clients.

It runs any email client against a harness-owned loopback IMAP4rev1 and SMTP server, verifies observable wire and local-state invariants, and outputs side-by-side comparison scorecards across apps.

## Why this suite exists

Email has strong RFCs for message formats and server protocols, but no cross-client behavioural test suite. Clients diverge quietly on RFC 5256 threading, `UIDVALIDITY` resets, mid-sync TCP drops, BCC header stripping, CRLF header injection, and HTML script sanitisation.

`mail-conformance` tests real binaries as black boxes over the wire so different clients can run the same tests on the same synthetic mailbox.

## Architecture

Each test case starts an isolated environment on `127.0.0.1`:

- A loopback IMAP4rev1 server supporting `AUTH=PLAIN`, `AUTH=ANONYMOUS`, `LOGIN`, `UIDPLUS`, `MOVE`, `SPECIAL-USE`, `NAMESPACE`, `IDLE`, `LITERAL+`, and RFC 7162 `CONDSTORE` (`HIGHESTMODSEQ`, `MODSEQ`, `CHANGEDSINCE`), plus fault injection for `UIDVALIDITY` resets and mid-FETCH TCP drops.
- A loopback RFC 5321 SMTP capture server that records `MAIL FROM`, `RCPT TO`, and raw `DATA` bytes for wire-level assertions.
- A shadow mailbox state oracle that asserts server-side flag, folder, and draft convergence after client mutations.
- A thin JSON-over-stdio driver process that translates standard operations (`capabilities`, `setup`, `sync`, `list_messages`, `read_message`, `list_threads`, `search`, `mutate`, `save_draft`, `send`, `reply`, `teardown`) into each client's own CLI or API.

## Profiles and test coverage

The suite ships 24 tests across 6 capability-gated profiles:

| Profile | Tests | What it verifies |
|---|---|---|
| `core` | 6 | Initial IMAP sync, RFC 2047 and UTF-8 headers, multipart/alternative and RFC 2231 attachments, malformed and nested RFC 822 MIME, flag mutations (`\Seen`, `\Flagged`), folder moves (`Archive`, `Trash`). |
| `threading` | 4 | Multi-hop `References` chains, out-of-order sibling replies under a missing root (JWZ phantom root), cyclic and self-referencing headers, header-distinct separation vs headerless `Re:` fallback. |
| `sync-recovery` | 4 | Incremental new-message arrival, remote flag changes and server expunges, `UIDVALIDITY` reset and UID renumbering, mid-FETCH TCP disconnect recovery with zero duplicates. |
| `compose-send` | 4 | SMTP envelope and header validity, BCC wire delivery with `Bcc:` header stripping, reply `In-Reply-To` and `References` headers, draft save and IMAP `\Draft` sync. |
| `search` | 3 | Lexical sender and subject queries, unread and boolean filters after flag changes, full-text search across decoded Base64 UTF-8 bodies. |
| `safety` | 3 | CRLF header injection defence in outbound subjects, RFC 2369 and RFC 8058 one-click unsubscribe extraction, inert handling of `<script>` XSS and prompt-injection payloads. |

Tests skip cleanly when a driver does not declare a required capability. The suite also supports tracked expected failures via `--xfail xfail.toml`, reporting `XFAIL` for known gaps and `XPASS` when a gap closes.

## Install and run

Build or install the CLI:

```bash
cargo install mail-conformance
```

List all 24 tests:

```bash
mail-conformance list
```

Run the suite against a driver:

```bash
mail-conformance run --driver "python3 drivers/python-reference-driver.py"
```

Run a subset of profiles and write JSON or JUnit XML:

```bash
mail-conformance run \
  --driver "python3 drivers/mxr-driver.py" \
  --profile core,threading,sync-recovery \
  --format json \
  --out mxr-report.json
```

Compare multiple apps side by side:

```bash
mail-conformance compare mxr.json himalaya.json notmuch.json neomutt.json python-ref.json
```

## Bundled drivers

The `drivers/` directory ships five working drivers:

- `drivers/mxr-driver.py` runs the real `mxr` daemon and CLI against an isolated temporary profile.
- `drivers/himalaya-driver.py` runs Himalaya v3 via a local binary or Docker image.
- `drivers/notmuch-mbsync-driver.py` runs `notmuch` and `mbsync` (`isync`) against a local Maildir.
- `drivers/neomutt-driver.py` runs NeoMutt in batch SMTP send mode.
- `drivers/python-reference-driver.py` runs a zero-dependency Python 3 stdlib reference baseline (`imaplib`, `smtplib`, `email`).

## Driver protocol

Drivers read one JSON request object per line from `stdin` and write one JSON response object per line to `stdout`:

```json
{"op": "capabilities"}
{"ok": true, "result": {"name": "my-client", "version": "1.0.0", "core": true, "flags": true, "folders": true, "threading": true, "sync_recovery": true, "search": true, "search_unread": true, "drafts": true, "draft_sync": true, "send": true, "reply": true, "unsubscribe": true}}
```

Errors return `{"ok": false, "error": "reason"}`. See `src/protocol.rs` for the full typed schema.

## Verified cross-app scorecard

Measured on 15 December 2026 against the same loopback IMAP4rev1 and SMTP harness:

| App | Pass | Fail | Skip | Score (applicable) | Notable finding |
|---|---:|---:|---:|---:|---|
| `mxr` (0.6.327) | 24 | 0 | 0 | 24/24 (100%) | Passes all 6 profiles (including RFC 5256 sibling replies under a missing root, fixed in `mail-threading 0.1.5`). |
| `himalaya` (v3.0.0) | 18 | 1 | 5 | 18/19 (95%) | Fails `safety.html_xss_and_prompt_injection_inert` (prints raw `<script>` HTML to output). Skips threading and unsubscribe. |
| `notmuch` (0.37) + `mbsync` (`isync` 1.4.4) | 17 | 1 | 6 | 17/18 (94%) | Fails `sync.uidvalidity_reset` (`Unable to recover from UIDVALIDITY change`). Skips compose, send, reply, drafts, and unsubscribe. |
| `neomutt` (20220429, SMTP batch profile) | 2 | 1 | 21 | 2/3 (67%) | Fails `safety.header_injection_neutralised` (writes raw `\r\n` from `-s` onto the SMTP wire, forging `X-Injected` and `Bcc` headers). |
| `python-reference` (Python 3.14) | 24 | 0 | 0 | 24/24 (100%) | Stdlib reference baseline (`imaplib`, `smtplib`, `email`). |

## License

Dual-licensed under MIT or Apache-2.0.
