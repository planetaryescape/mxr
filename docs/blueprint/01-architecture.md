# mxr — System Architecture

## High-level architecture

mxr is a daemon-backed system. The daemon is the brain. Everything else is a client.

```
┌──────────────┐     unix socket      ┌──────────────────────────────┐
│   TUI        │◄────────────────────►│         Daemon               │
│  (ratatui)   │                      │                              │
└──────────────┘                      │  ┌─────────┐ ┌───────────┐  │
                                      │  │  Sync   │ │  Rules    │  │
┌──────────────┐     unix socket      │  │ Engine  │ │  Engine   │  │
│   CLI        │◄────────────────────►│  └────┬────┘ └───────────┘  │
│  (mxr search │                      │       │                     │
│   mxr export │                      │  ┌────┴────┐ ┌───────────┐  │
│   etc.)      │                      │  │  Store  │ │  Search   │  │
└──────────────┘                      │  │ (SQLite)│ │ (Tantivy) │  │
                                      │  └─────────┘ └───────────┘  │
┌──────────────┐     unix socket      │                              │
│  Scripts /   │◄────────────────────►│  ┌──────────────────────┐   │
│  Shell hooks │                      │  │     Providers        │   │
└──────────────┘                      │  │  ┌───────┐ ┌──────┐  │   │
                                      │  │  │ Gmail │ │ SMTP │  │   │
                                      │  │  └───────┘ └──────┘  │   │
                                      │  └──────────────────────┘   │
                                      └──────────────────────────────┘
```

### Why daemon-backed?

We considered having the TUI be the entire application (like mutt or aerc). We rejected this because:

1. **Background sync**: Sync should happen whether or not the TUI is open. A daemon handles this naturally.
2. **Multiple clients**: TUI, CLI, scripts, and future frontends all talk to the same engine through the same protocol. No data races, no duplicated logic.
3. **Headless operation**: You can run mxr on a server (no display) for sync + rules + automation, then connect from any terminal.
4. **Clean separation of concerns**: The TUI only handles rendering and input. Business logic lives in the daemon. This makes both easier to test and maintain.
5. **Platform potential**: This is what makes mxr a platform rather than a single binary with everything tangled together.

### Daemon lifecycle

- `mxr` (no subcommand) starts the TUI. If the daemon isn't running, the TUI starts it automatically as a background process.
- `mxr daemon` starts the daemon explicitly (for systemd/launchd integration, headless servers, etc.).
- `mxr daemon --foreground` handles SIGINT and SIGTERM with the daemon's normal ordered shutdown, so a supervisor can stop it and start the same profile again.
- Idle shutdown drains service workers cleanly. If a relationship-analytics backlog exceeds the shared shutdown deadline, that queued analytics work may be cancelled; acknowledged mail remains persisted.
- Supervisors should retain a forced-stop deadline because already-running blocking work may not be cancellable.
- `mxr sync`, `mxr search`, `mxr export`, etc. are CLI commands that connect to the running daemon.
- `mxr doctor` runs diagnostics (config validation, connection tests, daemon health).
- If the daemon isn't running when a CLI command executes, it either starts it temporarily or errors with a helpful message.

### IPC protocol

Communication between clients and the daemon is **JSON over a Unix domain socket**. We chose this over:

- **gRPC**: Too heavy for a local tool. Adds protobuf compilation, code generation, and a runtime dependency.
- **HTTP/REST**: Unnecessary overhead for local IPC. No need for HTTP semantics.
- **Raw binary protocol**: Harder to debug, harder for community tooling to interact with.
- **Named pipes**: One-directional, not suitable for request-response.

JSON over Unix socket is simple, debuggable (`socat` can talk to it), and fast enough for local communication. The implemented protocol is `IpcMessage { id, payload }`, where `payload` is `Request`, `Response`, or `DaemonEvent`.

### IPC contract buckets

The protocol should be read in four buckets:

1. `core-mail`: stable mail/runtime capabilities
2. `mxr-platform`: accounts, rules, saved searches, subscriptions, semantic runtime
3. `admin-maintenance`: status, events, logs, doctor, bug reports, operational controls
4. `client-specific`: not part of daemon IPC; belongs in TUI/web/CLI shaping layers

The daemon serves reusable truth and workflows, not screen payloads.

### Core and companion boundary

mxr core owns mail truth and authority. Companion processes provide interpretation and orchestration.

| Core mail and platform responsibilities | Companion candidates |
|---|---|
| Accounts, credentials, providers, sync, messages, threads, labels, and attachments | LLM drafting and summarization |
| Draft persistence, composition formats, MIME assembly, and sending | Mail merge and campaign orchestration |
| Lexical search, saved searches, deterministic rules, dry-runs, undo, and mutation safety | Analytics, relationship insights, and semantic enrichment |

HTML and plain-text body handling remain core because they are standard email composition formats. Template expansion across recipient data is orchestration and belongs in a companion.

A companion is an ordinary process that talks to mxr through structured CLI output or the existing JSON IPC contract. It does not run inside the daemon, receive provider credentials, or bypass mutation validation. Read-only companions receive only the data their operation requires. A companion that creates drafts or requests other mutations goes through the same preview, persistence, and approval path as the CLI, TUI, web app, or another first-party client.

This is not a plugin ABI, registry, installer, or lifecycle manager. Existing built-in capabilities are not extracted merely to make the diagram cleaner. New companion candidates should first prove the boundary through the existing Unix and IPC seams; an in-repo migration needs a separate product and engineering case.

Socket location: `$XDG_RUNTIME_DIR/mxr/mxr.sock` (Linux) or `~/Library/Application Support/mxr/mxr.sock` (macOS).

### Transport seam

The wire protocol is frozen; the byte stream underneath it is pluggable. The `mxr-transport` crate holds the seam — object-safe traits over a boxed byte stream, in the same spirit as the mail-provider adapter system:

```
clients (CLI, TUI, MCP, web gateway, scripts)
        │  Connector::connect() -> BoxedIo          (mxr-transport)
        ▼
FROZEN protocol: IpcMessage / Request / ResponseData / DaemonEvent + IpcCodec
        ▲
        │  ServerTransport::bind() -> TransportListener::accept() -> (BoxedIo, PeerInfo)
        ▼
adapters: UDS (default) · in-memory duplex (tests) · TCP-loopback+token · stdio
          [community transports out-of-process via `mxr daemon dial-stdio` / `cmd://`]
```

- `ServerTransport::bind` owns the socket lifecycle (bind, `chmod 0600`, stale-socket cleanup, successor detection); the daemon keeps the pid file and the search-index singleton lock, which are daemon — not transport — lifecycle. Graceful shutdown is ordered: `stop_accepting` (refuse new clients so they get connection-refused, not a hang) → drain in-flight connections → `cleanup` (ownership-guarded unlink, last).
- `TransportListener::accept` returns the byte stream plus `PeerInfo`. `PeerAuth::UnixPeer` always carries *real* OS peer credentials (an accept that can't read them fails that connection closed rather than fabricating an identity); `LocalProcess` marks the in-memory/in-process/stdio case; the token-bearing transport (TCP) carries `TokenRequired`. Auth evidence is per-transport (the Tailscale lesson). `accept` is contractually **cancel-safe** — the accept loop polls listeners with `select_all` and drops the losers each round; an adapter must not lose a connection when its `accept` future is dropped. `PeerInfo` is threaded into the dispatch context alongside `ClientKind`; the serve core's connection-scoped `ConnectionAuth` gate (`crates/daemon/src/serve.rs`) reads it — a `TokenRequired` peer gets an `Auth` error (and no events) on every request until a successful `Authenticate`, while UDS/memory/stdio start trusted.
- The serve core (lanes, task-per-connection, event fan-out, panic guard) is shared and generic over the stream; adapters only produce connections.
- `mxr-client` is generic over a `Connector`; the daemon builds transports through `build_transports` (`crates/daemon/src/server.rs`) — always UDS, plus TCP-loopback+token when `[transports.tcp]` is configured — and its accept loop iterates the `Vec` of listeners with per-round rotation for fairness. `mxr daemon --stdio` serves exactly one connection over stdin/stdout instead.
- The HTTP bridge (`mxr-web`) is a REST/WS presentation gateway that *consumes* the client transport — it is not a `ServerTransport` implementation (decision D052).
- **Address resolution: one source for `unix://`.** For a `unix://` address the daemon's bind, autostart, the liveness/stale probe, doctor's reachability, and the request path all resolve through `TransportAddr::resolve` (precedence `MXR_DAEMON_ADDR` > `MXR_SOCKET_PATH` > per-instance default), so start / probe / request never disagree. `tcp://` and `cmd://` are **request-path overrides only**: the CLI dials the configured connector for requests, but autostart and the stale-socket probe are skipped and continue to operate on the default UDS instance (a TCP/`cmd` daemon manages its own lifecycle — you start it yourself, or the `cmd://` bridge does). The standalone `mxr-tui` / `mxr-web` / `mxr-mcp` clients resolve through the shared `TransportAddr::resolve_unix_socket` — `unix://` only, with `tcp://`/`cmd://` rejected with a clear message rather than silently ignored. See `docs/blueprint/20-transports.md` for the full transport reference.

### Subcommand structure

```
mxr                     # Opens TUI (starts daemon if needed)
mxr daemon              # Start daemon explicitly
mxr daemon --foreground # Start in foreground (for debugging / systemd)
mxr sync                # Trigger one-shot sync for the default account
mxr sync --all           # Trigger sync for all enabled sync-capable accounts
mxr sync --account NAME # Sync specific account
mxr search "query"      # CLI search, outputs results to stdout
mxr compose             # Open $EDITOR for new message
mxr export THREAD_ID    # Export thread (default: markdown)
mxr export THREAD_ID --format llm  # Export for LLM context
mxr doctor              # Run diagnostics
mxr accounts            # List configured accounts
mxr config              # Show resolved config
```

This means scripts and cron jobs can use `mxr search` and `mxr export` without the TUI. That's what makes mxr a platform, not just a GUI.

## Crate map (Cargo workspace)

```
mxr/
├── Cargo.toml                    # Workspace root
├── crates/
│   ├── core/                     # Types, internal model, traits, errors
│   │                             # No dependencies on other mxr crates.
│   │                             # This is the foundation everything builds on.
│   │
│   ├── store/                    # SQLite persistence via sqlx
│   │                             # Migrations, queries, connection management.
│   │                             # Depends on: core
│   │
│   ├── search/                   # Tantivy indexing and query engine
│   │                             # BM25, field boosts, saved searches, query parser.
│   │                             # Indexes the reader's cleaned text, not raw HTML.
│   │                             # Depends on: core, reader
│   │
│   ├── provider-gmail/           # Gmail API adapter (MailSyncProvider + MailSendProvider)
│   │                             # OAuth2 flow, history.list delta sync, batch API.
│   │                             # Depends on: core, mail-parse, outbound
│   │
│   ├── provider-imap/            # IMAP adapter (MailSyncProvider only, first-party)
│   │                             # CONDSTORE/QRESYNC + UID fallback + IDLE.
│   │                             # Depends on: core, mail-parse
│   │
│   ├── provider-outlook/         # Outlook adapter (MailSyncProvider + MailSendProvider)
│   │                             # Microsoft Graph sync plus outbound rendering.
│   │                             # Depends on: core, outbound
│   │
│   ├── provider-smtp/            # SMTP send adapter (MailSendProvider only)
│   │                             # Via lettre. Depends on: core, outbound
│   │
│   ├── provider-fake/            # In-memory test double (both traits)
│   │                             # Deterministic, no network. For tests and adapter authors.
│   │                             # Depends on: core
│   │
│   ├── mail-parse/               # Shared RFC 5322/mail parsing helpers
│   │                             # Depends on: core
│   │
│   ├── outbound/                 # Shared outbound message rendering/building
│   │                             # Markdown render, attachments, RFC 5322 assembly.
│   │                             # Depends on: core, html-worker
│   │
│   ├── llm/                      # LLM provider clients and prompt/result DTOs
│   │                             # Mail-model-free; callers pass plain data.
│   │                             # Depends on: no mxr crates
│   │
│   ├── assistant/                # The in-app assistant: agent loop, approval
│   │                             # gate, ask_user, prompt. Tools come from the daemon.
│   │                             # Depends on: llm
│   │
│   ├── sync/                     # Sync engine: orchestrates providers ↔ store ↔ search
│   │                             # Delta tracking, conflict resolution, snooze wake loop.
│   │                             # Depends on: core, store, search
│   │
│   ├── compose/                  # $EDITOR workflow, frontmatter parsing, draft UX
│   │                             # Draft management, context blocks, body regions shared by clients.
│   │                             # Depends on: core, mail-parse, outbound
│   │
│   ├── composer/                 # The composer's check stage: graders that say whether
│   │                             # a draft did what its case required. Pure: plain text in.
│   │                             # Depends on: compose, humanizer, llm, protocol
│   │
│   ├── deliveries/               # Package-tracking and delivery extraction from mail
│   │                             # Depends on: core, llm, reader, store
│   │
│   ├── html-worker/              # Runs untrusted mail HTML parsing in a resource-limited
│   │                             # helper process (`mxr __html-worker`): supervisor,
│   │                             # wire format, limits, restart and fallback.
│   │                             # Depends on: no mxr crates
│   │
│   ├── reader/                   # Reader mode: HTML→text, signature stripping,
│   │                             # quote collapsing, boilerplate removal.
│   │                             # Depends on: html-worker
│   │
│   ├── rules/                    # Deterministic rules engine
│   │                             # Condition evaluation, action dispatch, dry-run, replay.
│   │                             # Depends on: core
│   │
│   ├── export/                   # Thread export in multiple formats
│   │                             # Markdown, JSON, mbox, LLM context.
│   │                             # Depends on: core, reader
│   │
│   ├── relationship/             # Relationship analytics and recipient intelligence
│   │                             # Uses local mail state, reader text, and optional LLM DTOs.
│   │                             # Depends on: core, store, reader, llm
│   │
│   ├── safety/                   # Local reply/composition safety checks
│   │                             # Pure checks over caller-provided message/reply context.
│   │                             # Depends on: core, reader, relationship, outbound, html-worker
│   │
│   ├── protocol/                 # IPC types: Request, Response, Command enums
│   │                             # Shared between daemon and all clients.
│   │                             # Depends on: core
│   │
│   ├── transport/                # Transport seam: ServerTransport / TransportListener
│   │                             # / Connector traits over a boxed byte stream,
│   │                             # PeerInfo auth evidence, TransportCapabilities,
│   │                             # unix:// addressing; UDS + in-memory adapters.
│   │                             # Depends on: no mxr crate (pure byte-stream)
│   │
│   ├── client/                   # Shared daemon IPC connection: connect + frame +
│   │                             # correlate + read events, kinded ClientError.
│   │                             # Generic over a transport Connector. Also owns the
│   │                             # daemon's socket, pid and identity files, which
│   │                             # the daemon writes and the CLI reads.
│   │                             # Depends on: protocol, transport, config, core
│   │
│   ├── cli/                      # The `mxr` command line (mxr-cli): clap surface,
│   │                             # commands, output, daemon autostart and restart.
│   │                             # A daemon client; in-process needs go through
│   │                             # the DaemonHost trait the `mxr` binary implements.
│   │                             # Depends on: client, protocol, config, core, store,
│   │                             #             search, tui, web, mcp, providers'
│   │                             #             auth helpers; never the `mxr` package
│   │
│   ├── daemon/                   # Background process: socket server, sync loop,
│   │                             # snooze waker, rules executor, search indexer.
│   │                             # The root `mxr` package: its lib is the daemon,
│   │                             # its bin links the lib and cli.
│   │                             # Depends on: core, store, search, sync, compose,
│   │                             #             rules, export, protocol, client,
│   │                             #             transport, mail-parse, providers
│   │
│   ├── mcp/                      # First-party MCP server; tools call the daemon
│   │                             # over IPC (source=mcp) through client.
│   │                             # Depends on: core, protocol, client, config, mail-parse
│   │
│   └── tui/                      # Ratatui frontend: panes, vim navigation,
│   │                             # command palette, keybinding dispatch.
│   │                             # Depends on: core, protocol, client, config,
│   │                             #             compose, reader, html-worker, keymap,
│   │                             #             mail-parse
│   │
│   └── web/                      # HTTP/WebSocket bridge client over daemon IPC.
│                                 # Depends on: core, protocol, client, config,
│                                 #             compose, mail-parse
│
├── migrations/                   # SQLite migrations (used by store crate)
├── config/
│   └── default.toml              # Default configuration
├── tests/                        # Integration tests
├── docs/
│   └── blueprint/                # This document set
├── .github/
│   └── workflows/                # CI: build, test, lint, fmt
├── LICENSE-MIT
├── LICENSE-APACHE
├── README.md
└── CONTRIBUTING.md
```

### Crate dependency rules

These are strict. Violations should be caught in code review:

1. **`core` depends on nothing internal.** It is the leaf node. All other crates depend on it.
2. **`protocol` depends only on `core`.** It defines the IPC contract between daemon and clients.
3. **`transport` depends on no internal mxr crate.** It is a pure byte-stream seam (`ServerTransport` / `TransportListener` / `Connector` traits, `PeerInfo` auth evidence, `TransportCapabilities`, `unix://` addressing, UDS + in-memory (`test-util`) adapters), depending only on `tokio` / `async-trait` / `thiserror` / `tracing`. A `protocol` dependency may arrive in phase 5 with the additive `Authenticate` request. `client` and `daemon` may depend on `transport`; `transport` must not depend on daemon, store, search, sync, semantic, or provider crates. The wire protocol stays frozen — transports abstract only where bytes come from.
4. **`client` depends only on `protocol`, `transport`, `config` and `core` at runtime.** It is the one shared IPC connection (connect + frame + correlate + read events, kinded `ClientError`), generic over a transport `Connector`. Test fixtures may dev-depend on `core` (as provider crates dev-depend on `provider-fake`), but no other runtime dependency is allowed. The daemon (for its CLI/internal client), `tui`, `web`, and `mcp` may depend on `client`; `client` must not depend on daemon, store, search, sync, semantic, or provider crates.
4. **Provider crates depend on `core` plus shared mail utility crates only.** Today that means `mail-parse` and `outbound`. Gmail, IMAP, SMTP, Outlook, and fake adapters do NOT depend on store, search, sync, daemon, TUI, or web.
4. **`store` depends only on `core`, and `search` depends only on `core` and `reader`.** They are storage backends, not business logic. `search` takes its document text from `reader` so search matches what the reader shows.
5. **`semantic` owns embeddings and dense retrieval.** It may depend on `core`, `config`, `reader`, and `store`. It must not depend on daemon, TUI, or provider crates.
6. **`llm` owns LLM provider clients and prompt/result DTOs.** It deliberately depends on no internal crates; higher layers pass plain data into it.
6a. **`assistant` owns the in-app assistant's loop, approval gate and prompt.** It depends only on `llm`. Mail reaches it only through the `ToolHost`, `ChatModel` and `TurnSink` traits the daemon implements (with the MCP tools run in-process), so it can't bypass the daemon's dispatch, safety policy or activity log.
7. **`relationship` owns relationship analytics and recipient intelligence.** It may depend on `core`, `store`, `reader`, and `llm`. It must not depend on protocol, daemon, clients, sync, search, semantic, or provider crates.
8. **`safety` owns local reply/composition safety checks.** It may depend on `core`, `reader`, `relationship`, `outbound` (to check a draft as it will be rendered and sent), and `html-worker`. It must not depend on store, protocol, daemon, clients, sync, search, semantic, or provider crates.
9. **`sync` depends on `core`, `store`, `search`.** It orchestrates data flow between providers and local state.
10. **`daemon` is the integration point.** It depends on most crates. This is expected and acceptable — it's the application entry point.
10a. **`cli` is a client of the daemon and never depends on the `mxr` package.** Commands reach the daemon over IPC. The few that run the daemon itself or read its store, logs and config in-process do so through the `DaemonHost` trait in `cli`, which the `mxr` binary (`crates/daemon/src/cli_host.rs`) implements over the daemon library. A daemon library edit then never rebuilds `mxr-cli`, while a `cli` edit still recompiles the root `mxr` package because `[lib]` and `[[bin]]` share `[dependencies]`. `scripts/check_architecture_boundaries.sh` enforces the declared `[dependencies]` and `[target.*.dependencies]` workspace crate boundaries fail-closed across `[workspace].members`, resolving `package = ...` aliases while keeping non-path published forks such as `mxr-async-imap` allowed.
11. **`tui` and `web` are clients.** They may depend on `core`, `protocol`, and client-local utility crates such as `config`, `compose`, `reader`, `html-worker`, and `mail-parse`, but they must not depend on daemon, store, search, sync, semantic, or provider crates.
11a. **`html-worker` depends on no internal crate.** Every crate that parses mail HTML (`reader`, `reading`, `safety`, `outbound`, `tui` and the daemon) defines its parses as `Job`s from it, so the parse runs in a child process under memory, CPU and time limits (chapter 7). `outbound` may depend on it although it may not depend on `reader`.
12. **Architectural seams are Cargo seams.** Do not fake crate boundaries with `#[path]` source inclusion; use real workspace crates and normal path dependencies.

### Package surface

- The repo-root package `mxr` is the install/product surface.
- Internal crates under `crates/` are workspace implementation details and default to `publish = false`.
- The IMAP adapter depends on the published `mxr-async-imap` fork from crates.io; vendored source is not part of the workspace boundary model.

### Key dependencies (external crates)

| Concern | Crate | Why this one |
|---|---|---|
| Async runtime | `tokio` | Standard for Rust async. Full-featured, well-maintained. |
| SQLite | `sqlx` | Async, compile-time checked queries, not an ORM. Fits "correctness beats cleverness." We considered sea-orm (too much magic) and rusqlite (not async). |
| Full-text search | `tantivy` | Rust-native search engine, Lucene-inspired. BM25 natively, faceted search, scales to millions of docs. We considered SQLite FTS5 but it's too basic for our search ambitions. |
| TUI framework | `ratatui` + `crossterm` | The standard for Rust TUI apps. More control than Bubbletea (Go) for complex multi-pane UIs. |
| Email parsing | `mail-parser` (Stalwart) | Best Rust email parser. Handles MIME, attachments, encoding edge cases. |
| SMTP | `lettre` | Mature, async-capable Rust mail sending library. |
| HTTP client | `reqwest` | For Gmail API calls. We chose raw reqwest over the generated `google-gmail1` crate because the generated crate is bloated and awkward. Raw HTTP + serde gives full control. |
| OAuth2 | `oauth2` crate | Standard OAuth2 flow implementation for Rust. |
| Markdown → HTML | `comrak` | Rust CommonMark/GFM parser and renderer. |
| Fuzzy matching | `nucleo` | Extracted from the Helix editor. Faster than skim/fzf matching. Powers the command palette. |
| Credential storage | `keyring` | Cross-platform system keyring access. Tokens and passwords never stored in config files. |
| Config | `toml` + `serde` | Standard for Rust CLI tools. |
| Unique IDs | `uuid` v7 | UUIDv7 is time-sortable, so primary keys are naturally ordered by creation time. |
| Bitflags | `bitflags` | For MessageFlags (read, starred, draft, etc.). Efficient storage as integer. |
| Error handling | `thiserror` + `anyhow` | `thiserror` for typed errors in libraries, `anyhow` for application-level error propagation. |
| Logging/tracing | `tracing` + `tracing-subscriber` | Structured logging with span support. Better than `log` for async daemon debugging. |
| HTML to text | `html2text` | Built-in fallback for HTML→plain text conversion. Users can override with external tool (w3m, lynx). |

## Stored home assessments keep projections consistent

The daemon's `handler/assessments.rs` owns canonical home resolution. Core owns
`MailAssessment`; store persists current and retained policy versions with
message/account deletion cascades. Arrivals retain immutable first placement
and first-seen history. Projections apply live inbox, snooze, done and expiry
state over the stored home.

Input fingerprints include complete thread observations and actual cached body
and predecessor text values. A SQLite input revision rejects publication if an
observed input changes during resolution. Assessment writes do not advance that
revision. Startup and ingest initialize historical mail in bounded pages;
projection loaders reconcile the threads they need. Evaluation and fallback
reports only read stored answers and never initialize them.

## Compact projections avoid repeated source reads

List paths read stored facets before they load full source threads. Only
missing or changed candidates are materialized. These projections are
rebuildable inputs. They do not store a Messages response:

- Schema 102 maintains `ask_view_summaries` transactionally with authoritative
  asks. Lists read compact verdicts and context; detail retains source evidence.
- Schema 103 maintains one `outbound_recipients` row per supporting outbound
  message/address. New-sender checks use account/address lookups instead of
  reparsing all sent recipients.
- Schema 104 stores per-thread `conversation_summaries` and candidate ID sets.
  Reads validate source and view revisions, account, policy, timezone, owned
  addresses, shape configuration and valid-time interval. Facet writes at the
  same source generation have their own invalidation clock. Publication checks
  the observed revisions in the writer statement; partial message deletion
  removes the whole thread synopsis.

The daemon keeps decoded history facts in memory and reuses them after it
validates their source, facet and view clocks. A cache hit checks the token
once. A rebuild compares the token before and after its read, and does not keep
a build that spans a change. Turns, Done state, people links, contact facts,
ranking and filters stay live. List previews read
body text in a batch without attachment metadata. Conversation detail keeps its
complete read.

The short-lived mode-response cache is a separate layer. It validates the
daemon mutation generation, store change feed, local hour and age, and renews
recently read views before they expire. A response-cache hit does not prove
that an independently rebuilt view meets its budget. Prepared history facts do
not prove it either.

Verify those boundaries with the commands and cache-state checklist in
[Measure local mail views](../contributing/mail-view-performance.md). The
[October audit](../research/mail-view-performance-2026-10-26.md) records the
measurements and remaining cold-All variance.
