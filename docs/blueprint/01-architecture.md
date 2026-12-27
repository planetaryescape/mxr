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
- After the drain, the process waits at most one second for blocking work that is still running, such as a semantic embedding batch, and then exits. The vectors of an interrupted batch are not saved. The semantic backfill adds them after 30 minutes with no new mail in an account, or `mxr semantic reindex` adds them at once.
- Supervisors should still retain a forced-stop deadline.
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
- `TransportListener::accept` returns the byte stream plus `PeerInfo`. `PeerAuth::UnixPeer` always carries *real* OS peer credentials (an accept that can't read them fails that connection closed rather than fabricating an identity); `LocalProcess` marks the in-memory/in-process/stdio case; the token-bearing transport (TCP) carries `TokenRequired`. Auth evidence is per-transport (the Tailscale lesson). `accept` is contractually **cancel-safe** — the accept loop polls listeners with `select_all` and drops the losers each round; an adapter must not lose a connection when its `accept` future is dropped. `PeerInfo` is threaded into the dispatch context alongside `ClientKind`; the serve core's connection-scoped `ConnectionAuth` gate (`core/daemon/src/serve.rs`) reads it — a `TokenRequired` peer gets an `Auth` error (and no events) on every request until a successful `Authenticate`, while UDS/memory/stdio start trusted.
- The serve core (lanes, task-per-connection, event fan-out, panic guard) is shared and generic over the stream; adapters only produce connections.
- `mxr-sdk` is generic over a `Connector`; the daemon builds transports through `build_transports` (`core/daemon/src/server.rs`) — always UDS, plus TCP-loopback+token when `[transports.tcp]` is configured — and its accept loop iterates the `Vec` of listeners with per-round rotation for fairness. `mxr daemon --stdio` serves exactly one connection over stdin/stdout instead.
- The HTTP bridge (`mxr-web`) is a REST/WS presentation gateway that *consumes* the client transport — it is not a `ServerTransport` implementation (decision D052).
- **Address resolution: one source for `unix://`.** For a `unix://` address the daemon's bind, autostart, the liveness/stale probe, doctor's reachability, and the request path all resolve through `TransportAddr::resolve` (precedence `MXR_DAEMON_ADDR` > `MXR_SOCKET_PATH` > per-instance default), so start / probe / request never disagree. `tcp://` and `cmd://` are **request-path overrides only**: the CLI dials the configured connector for requests, but autostart and the stale-socket probe are skipped and continue to operate on the default UDS instance (a TCP/`cmd` daemon manages its own lifecycle — you start it yourself, or the `cmd://` bridge does). The standalone `mxr-tui` / `mxr-web` / `mxr-mcp` clients resolve through the shared `TransportAddr::resolve_unix_socket` — `unix://` only, with `tcp://`/`cmd://` rejected with a clear message rather than silently ignored. See `docs/blueprint/20-transports.md` for the full transport reference.

## Workspace boundaries

[Cargo.toml](../../Cargo.toml) defines the workspace. The [architecture check](../../scripts/check_architecture_boundaries.sh) owns the dependency rules. CI also checks that Rust modules follow their normal file paths.

The root package is the install surface. The CLI reaches the daemon over IPC. The daemon implements the CLI's `DaemonHost` trait for work that must run in the same process. A daemon edit can therefore leave `mxr-cli` cached.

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

The store keeps decoded home and asks facets per message until an assessment,
an assessment input or the time zone changes. A Done changes none of them, so
the next rail or Now build reads no facet again.

The mode-response cache is a separate layer. It validates the daemon mutation
generation, store change feed and local hour, so an answer never predates a
change. Age alone does not make a reader wait: a view older than 60 seconds is
served as it is and rebuilt behind the answer. Clients get `modes_changed` if
the rebuild says something different. After 15 minutes without a rebuild the
reader waits for a new one. A response-cache hit does not prove that an
independently rebuilt view meets its budget. Prepared history facts do not
prove it either.

Verify those boundaries with the commands and cache-state checklist in
[Measure local mail views](../contributing/mail-view-performance.md). The
[October audit](../research/mail-view-performance-2026-10-26.md) records the
measurements and remaining cold-All variance.
