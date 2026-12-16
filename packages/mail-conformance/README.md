# mail-conformance

`mail-conformance` is a black-box, RFC 2119-traced conformance test suite and CLI for email clients.

It runs any email client against harness-owned loopback IMAP4rev1/rev2, SMTP, HTTP/HTTPS trap, POP3, and JMAP servers, verifies observable wire and local-state invariants, and generates side-by-side comparison scorecards and RFC traceability matrices across apps.

## Why this suite exists

Email has strong RFCs for message formats and server protocols, but no shared cross-client behavioural test suite. Real clients diverge on RFC 5256 threading, `UIDVALIDITY` resets, `NOMODSEQ` fallbacks, partial TCP truncation, pre-TLS STARTTLS injection, CRLF header injection, Mailsploit RFC 2047 control bytes, BiDi spoofing, attachment path traversal, and RFC 8058 unsubscribe safety.

`mail-conformance` tests real binaries as black boxes over the wire so different clients can run the same 101 tests against the same synthetic mailbox and fault injectors.

## Architecture

Each test case starts an isolated loopback environment on `127.0.0.1`:

- A loopback IMAP4rev1/rev2 server with dynamic capability toggles (`AUTH=PLAIN`, `LOGIN`, `UIDPLUS`, `MOVE`, `SPECIAL-USE`, `NAMESPACE`, `IDLE` live push, `LITERAL+`, `CONDSTORE`, `QRESYNC` with `VANISHED (EARLIER)`, `UTF8=ACCEPT`, Modified UTF-7, real recursive MIME `BODYSTRUCTURE`, full `SEARCH` with `OR`/`NOT`/dates/Base64/QP/`BADCHARSET`, `EXAMINE` read-only enforcement, `STORE (UNCHANGEDSINCE)` + `[MODIFIED]`), implicit TLS, `STARTTLS`, `STRIPTLS` downgrade, pre-TLS response injection, and fault injection (`UIDVALIDITY` reset, mid-FETCH disconnect, partial-literal truncation, mid-FETCH `EXPUNGE`, `NOMODSEQ`, `* BYE`, `[ALERT]`, `NO [OVERQUOTA]`).
- A loopback RFC 5321/6409/3207/6531 SMTP capture server with implicit TLS, `STARTTLS`, `STRIPTLS`, real `AUTH PLAIN`/`LOGIN`, `SMTPUTF8` negotiation, strict `<CRLF>` and 998-octet wire auditing, dot-unstuffing, `4xx`/`5xx` fault injection, and partial `RCPT TO` rejection.
- A loopback HTTP and HTTPS trap server for zero-egress tracking-pixel, CSS, `<base>`, `<meta refresh>`, and EFAIL exfiltration checks plus live RFC 8058 `List-Unsubscribe=One-Click` POST verification.
- Loopback RFC 1939 POP3 and RFC 8620/8621 JMAP servers backed by the same shadow mailbox oracle.
- Ephemeral self-signed `127.0.0.1`/`localhost` TLS certificates with both PEM and lowercase SHA-256 leaf fingerprints passed in `setup`.
- A thin JSON-over-stdio driver process translating standard operations into each client's own CLI or API.

## Profiles and RFC 2119 coverage

The suite ships 101 tests across 14 capability-gated profiles (83 `MUST` / `MUST NOT`, 18 `SHOULD`, 41 negative or adversarial):

| Profile | Tests | MUST / MUST NOT | Negative | What it verifies |
|---|---:|---:|---:|---|
| `core` | 12 | 11 | 1 | Initial IMAP sync, RFC 2047 Base64/Q, adjacent LWSP collapse and split UTF-8, multipart/alternative, RFC 2231 continuations and exact binary attachment download, malformed/minimal MIME and nested RFC 822 isolation, RFC 5322 groups/comments/obsolete dates/INTERNALDATE fallback, flags, folder moves, non-`MOVE` fallback, folder CRUD, custom IMAP keywords. |
| `mime-torture` | 11 | 4 | 6 | 6-level UW-IMAP torture tree, 250-level nested multipart bomb, Quoted-Printable soft breaks and malformed `=ZZ`, Windows-1252 in ISO-8859-1, Shift_JIS, invalid UTF-8 recovery, `multipart/related` inline CID, missing closing boundary, RFC 3676 `format=flowed; delsp=yes`, empty plain fallback to HTML, obsolete colon whitespace. |
| `threading` | 8 | 6 | 3 | Distinct-subject `References` chains, phantom-root sibling grouping, late-arrival phantom-root healing, 2-node and 3-node cycles plus self-references, header-distinct separation vs headerless `Re:` fallback, localized prefixes (`AW:`, `SV:`, `Re[2]:`), `References` precedence over conflicting `In-Reply-To`, duplicate `Message-ID` preservation. |
| `sync-recovery` | 16 | 13 | 8 | `BODY.PEEK` unseen preservation, incremental new arrivals, remote flag and expunge convergence, expunge clearing search and threads, `UIDVALIDITY` reset, mid-FETCH TCP disconnect, partial literal truncation, mid-FETCH `EXPUNGE` MSN shift, `NOMODSEQ` fallback, `QRESYNC` `VANISHED (EARLIER)`, `IDLE` live push, `.` delimiter and `INBOX.` namespace, sparse UID gaps, `* BYE` and `[ALERT]`, `OVERQUOTA`, Modified UTF-7 folder names (`&` as `&-`). |
| `compose-send` | 14 | 14 | 5 | Outbound wire headers and CRLF, BCC wire delivery and `Bcc:` header stripping, reply `In-Reply-To`/`References`, `Reply-To` precedence, `Reply-All` self/alias deduplication, forward binary attachment integrity, binary and 0-byte attachments, draft save/sync/update/delete without duplicates, 998-octet line limit, SMTP dot-stuffing, `4xx` vs `5xx` handling, partial `RCPT TO` rejection, lossless `mboxrd` `>From ` escaping. |
| `transport-tls` | 7 | 7 | 3 | IMAP implicit TLS, SMTP implicit TLS, IMAP `STARTTLS`, SMTP `STARTTLS` + post-upgrade `EHLO`, `STRIPTLS` downgrade refusal with zero credential leak, pre-TLS response injection isolation, bad credential rejection (`AUTHENTICATIONFAILED` / `535`). |
| `search` | 7 | 3 | 1 | Lexical sender/subject matching with zero false positives, `is:unread` after mutations and boolean `OR`/NOT filters, Unicode UTF-8 body search in Base64, QP and HTML-only body indexing, attachment filename search, plus-addressed email tokenisation, `NO [BADCHARSET]` graceful fallback. |
| `safety` | 12 | 12 | 11 | Outbound CRLF/bare-LF header injection in Subject and recipients, Mailsploit NUL/CRLF RFC 2047 display-name spoofing, duplicate `From:` and `Sender:` confusion, Unicode BiDi RLO `U+202E`, attachment path traversal (`../../`, `..\\`, `/tmp/`, NUL), HTML/SVG XSS and prompt-injection inertness, zero-egress tracking pixels/CSS/`<base>`/`<meta refresh>`, EFAIL multipart HTML isolation, RFC 8058 unsubscribe extraction, SSRF/HTTP-downgrade/`mailto:` `bcc` rejection, live RFC 8058 HTTPS POST execution, forged `Authentication-Results` rejection below `Received`. |
| `modern-eai` | 3 | 2 | 1 | RFC 6532 raw UTF-8 headers, IMAP `ENABLE UTF8=ACCEPT` and UTF-8 folders, SMTP `SMTPUTF8` negotiation and refusal when unadvertised. |
| `stateful-fuzz` | 2 | 2 | 0 | Deterministic 12-step interleaved sync/flag/arrival/move/expunge shadow-oracle convergence, concurrent `MarkRead` + `Archive` race safety. |
| `imip` | 2 | 2 | 0 | RFC 5545 / RFC 6047 `text/calendar` `VEVENT` parsing (`METHOD=REQUEST`, `UID`, `SUMMARY`) and `METHOD=REPLY` RSVP submission. |
| `jmap` | 3 | 3 | 1 | RFC 8620/8621 `/.well-known/jmap` discovery and sync, `cannotCalculateChanges` recovery, `EmailSubmission/set`. |
| `pop3` | 2 | 2 | 0 | RFC 1939 `UIDL` deduplicated leave-on-server sync, `DELE` + `QUIT` commit. |
| `crypto-mime` | 2 | 2 | 1 | OpenPGP `multipart/signed` and `multipart/encrypted` passthrough, S/MIME wrapped signature boundary safety. |

Tests skip cleanly when a driver does not declare a required capability. Tracked expected failures use `--xfail xfail.toml` (`XFAIL` for known gaps, `XPASS` when a gap closes).

## Install and run

Install the CLI:

```bash
cargo install mail-conformance
```

List all 101 tests or generate the RFC 2119 specification traceability matrix:

```bash
mail-conformance list
mail-conformance matrix --out spec-matrix.md
```

Run the full suite against a driver:

```bash
mail-conformance run --driver "python3 drivers/python-reference-driver.py"
```

Filter by profile, RFC 2119 level (`must`, `must-not`, `should`, `may`), or test ID substring and emit JSON or JUnit XML:

```bash
mail-conformance run \
  --driver "python3 drivers/mxr-driver.py" \
  --profile core,mime-torture,threading,sync-recovery,compose-send,safety \
  --level must \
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
- `drivers/neomutt-driver.py` runs NeoMutt in batch SMTP send mode (including attachments, implicit TLS, and STARTTLS).
- `drivers/python-reference-driver.py` runs a zero-dependency Python 3 stdlib reference baseline covering all 14 profiles and 101 tests.

## Driver protocol

Drivers read one JSON request object per line from `stdin` and write one JSON response object per line to `stdout`:

```json
{"op": "capabilities"}
{"ok": true, "result": {"name": "my-client", "version": "1.0.0", "core": true, "flags": true, "folders": true, "threading": true, "sync_recovery": true, "search": true, "send": true, "reply": true}}
```

Errors return `{"ok": false, "error": "reason"}`. See `src/protocol.rs` for the full typed schema (all 35 capability flags and optional operations).

## Verified 5-app scorecard

Measured on 16 December 2026 against the full 101-test loopback harness (83 `MUST` / `MUST NOT`, 18 `SHOULD`). Scores use the full suite (`passed / 101` and `must_passed / 83`) so skipped protocols and capabilities count honestly against full email conformance:

| App | Pass | Fail | Skip | MUST Score | Overall | Notable findings |
|---|---:|---:|---:|---:|---:|---|
| `mxr` (v0.6.338) | 101 | 0 | 0 | 83/83 (100.0%) | 101/101 (100.0%) | Passes every test across all 14 profiles: core (including custom IMAP keywords), MIME torture, threading, sync recovery (QRESYNC, IDLE push, `NOMODSEQ`, Modified UTF-7, `OVERQUOTA`), compose/send (including draft CRUD), transport TLS (implicit TLS, STARTTLS, STRIPTLS refusal, pre-TLS injection isolation, strict auth), search, safety (CRLF injection, Mailsploit, duplicate `From:`, BiDi RLO, path traversal, zero-egress privacy, RFC 8058 SSRF/HTTP-downgrade blocking, live one-click POST, forged `Authentication-Results`), modern EAI (`UTF8=ACCEPT`, `SMTPUTF8`), stateful fuzz, iMIP (`REQUEST`/`REPLY`), JMAP (session discovery, `cannotCalculateChanges` recovery, `EmailSubmission/set`), POP3 (`UIDL` sync, `DELE` commit on `QUIT`), and crypto-MIME. |
| `himalaya` (v3.0.0) | 58 | 10 | 33 | 47/83 (56.6%) | 58/101 (57.4%) | Passes 14/16 sync-recovery, 6/7 search, 2/2 crypto-mime, and 2/2 stateful-fuzz. Fails UW-IMAP 6-level torture and 250-level bomb (`message-too-complex`), `--to` CRLF injection, Mailsploit NUL, BiDi RLO, raw `<script>` output, missing `INTERNALDATE` fallback, and `\Draft` flag on `--save Drafts`. Skips threading, iMIP, JMAP, POP3, and most TLS/safety/EAI tests. |
| `notmuch` (0.37) + `mbsync` (`isync` 1.4.4) | 51 | 15 | 35 | 42/83 (50.6%) | 51/101 (50.5%) | Passes 7/7 search, 4/7 transport-tls, 2/2 stateful-fuzz, and 2/2 crypto-mime. `mbsync 1.4.4` crashes with SIGSEGV (exit 139) on pre-TLS STARTTLS response injection and fails `UIDVALIDITY` reset; `notmuch` fails `References` over `In-Reply-To`, duplicate `Message-ID` retention, epoch-1970 missing Date, Mailsploit LF, BiDi RLO, and path traversal. |
| `neomutt` (20220429, SMTP batch) | 9 | 1 | 91 | 9/83 (10.8%) | 9/101 (8.9%) | Passes 7/14 compose-send and 2/7 transport-tls (SMTP TLS/STARTTLS) in batch mode. Fails CRLF header injection in `-s` (forges `Bcc:` header); skips sync, MIME, threading, search, iMIP, JMAP, and POP3. |
| `python-reference` (Python 3.14) | 101 | 0 | 0 | 83/83 (100.0%) | 101/101 (100.0%) | Stdlib reference baseline covering all 14 profiles (IMAP, SMTP, TLS/STARTTLS, POP3, JMAP, iMIP, EAI, Crypto-MIME). |

## License

Dual-licensed under MIT or Apache-2.0.
