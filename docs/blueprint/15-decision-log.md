# mxr — Decision Log

Every significant design decision, what alternatives were considered, and why we chose what we chose. This exists so that a coding agent (or future contributor) doesn't re-debate settled decisions. Smaller choices inside the code live in [`docs/code-decisions/`](../code-decisions/README.md).

---

## D001: Language — Rust over Go

**Chosen**: Rust

**Considered**: Rust, Go, TypeScript, Python

**Why Rust**:
- Tantivy (full-text search engine) is a Rust library with no equivalent quality in other languages. Go has Bleve (decent but slower, less featureful).
- Ratatui is more capable than Go's Bubbletea for complex multi-pane TUIs.
- Ecosystem fit: mail-parser, lettre, sqlx, comrak, nucleo are all excellent Rust crates for this specific project.
- No GC: predictable memory for a long-running daemon.
- Single small binary.

**Why not Go**: Go would give faster iteration (faster compiles, simpler concurrency, lower learning curve for contributors). If search wasn't a core differentiator, Go would have been the recommendation. The compile time and borrow checker friction are real costs for a side project.

**Why not TypeScript**: TUI options weaker. Ink exists but less polished. Runtime dependency (Node).

**Why not Python**: Performance for large mailboxes. Textual is decent but can't match ratatui.

---

## D002: Architecture — Daemon-backed, not monolithic

**Chosen**: Separate daemon process with TUI/CLI as clients over Unix socket.

**Considered**: Monolithic binary (TUI IS the app), daemon-backed.

**Why daemon**:
- Background sync works whether or not TUI is open
- Multiple clients (TUI, CLI, scripts, web UI) share one engine
- Headless operation on servers
- Clean separation of concerns (TUI handles rendering, daemon handles logic)
- Makes it a platform, not just a GUI

**Why not monolithic**: mutt and aerc are monolithic. It works but sync stops when you close the app, scripts can't access data, and you can't run headless.

**IPC choice**: JSON over Unix socket. Not gRPC (too heavy for local IPC, adds protobuf dependency), not HTTP (unnecessary overhead), not raw binary (harder to debug).

---

## D003: Database — sqlx over ORMs

**Chosen**: sqlx with compile-time checked queries

**Considered**: sqlx, rusqlite, sea-orm, diesel

**Why sqlx**:
- Async (works with tokio)
- Compile-time checked queries (catches schema drift at build time, fits "correctness beats cleverness")
- Not an ORM — you write SQL directly, no magic
- Good migration support

**Why not rusqlite**: Not async. Would need to spawn blocking tasks for every DB call.

**Why not sea-orm**: Too much ORM magic. We want explicit SQL we can read and understand.

**Why not diesel**: Heavy macro usage, code generation complexity. Better for larger teams, overkill for this project.

**SQLite specifically because**: Local-first. No external database server. Single file. Well-understood. Fastest possible local persistence.

---

## D004: Search — Tantivy over SQLite FTS5

**Chosen**: Tantivy as primary search engine. FTS5 kept as lightweight fallback.

**Considered**: Tantivy only, FTS5 only, Tantivy + FTS5 fallback

**Why Tantivy**:
- Rust-native, Lucene-inspired, purpose-built search engine
- BM25 ranking with field boosts
- Faceted search, boolean queries, phrase matching
- Scales to 100k+ documents without performance issues
- "Blazing fast search" is a first-class product feature, not an afterthought

**Why not FTS5 alone**: Basic BM25, no field boosts, limited query syntax, slow on large corpora. It's a database feature, not a search engine.

**Why keep FTS5**: Near-zero maintenance cost (triggers keep it synced). Useful as fallback for simple queries when Tantivy isn't available. Safety net for reindexing.

**Key design rule**: SQLite is the source of truth. Tantivy stores denormalized search documents. Search results resolve back to SQLite IDs. Tantivy index is always rebuildable from SQLite.

---

## D005: Vector search — NOT in v0.1

**Chosen**: Defer vector/hybrid search to Phase 2.

**Why defer**:
- Embeddings pipeline, vector persistence, incremental updates, model packaging, local inference performance, and ranking fusion tuning all create a second system before the first is proven
- BM25 via Tantivy is already better search than any terminal email client ships today
- Adds significant complexity and binary size (ML model)

**When we do build it**: candle for local embeddings (all-MiniLM-L6-v2), usearch or hnsw_rs for ANN index, RRF (Reciprocal Rank Fusion) for combining BM25 and vector results.

---

## D006: Gmail API — Direct API over gws CLI

**Chosen**: Direct Gmail REST API via reqwest + oauth2 crate

**Considered**: Google Workspace CLI (gws), direct API, generated google-gmail1 crate

**Why direct API**:
- Full control over OAuth2 flow
- history.list for efficient delta sync (Gmail's killer feature)
- Batch requests (up to 100 API calls in one HTTP request)
- Structured JSON responses deserialized into our types
- No external binary dependency
- Proper typed error handling

**Why not gws CLI**: It's a CLI wrapper — shelling out + parsing stdout is fragile. Pre-1.0 with expected breaking changes. External dependency breaks single-binary story. Can't do efficient delta sync. Error handling becomes string matching.

**Why not google-gmail1 crate**: Bloated, awkward API. Auto-generated code that's hard to debug. Raw reqwest is cleaner for the endpoints we need.

---

## D007: Provider traits — Split MailSyncProvider / MailSendProvider

**Chosen**: Two separate traits (sync and send)

**Considered**: Single EmailProvider trait, split traits

**Why split**:
- SMTP can only send. A single trait would force it to implement sync methods it can't support.
- Gmail can do both sync and send.
- IMAP does sync while SMTP handles send.
- The type system should reflect reality, not pretend every provider does everything.

**Account model consequence**: An account has separate sync_backend and send_backend fields. A user might sync via Gmail but send via their company's SMTP relay. This is a real-world configuration.

---

## D008: Label model — Unified organizer surface, explicit folder seam

**Chosen**: Labels as the unified organizer surface in the app model, with explicit honesty seams for folder-backed providers (`LabelKind::Folder`, provider IDs, `SyncCapabilities.mutate.labels == false`).

**Considered**: Labels only (flatten everything), labels + separate mailbox_membership + flags, labels + ProviderMeta blob

**Why this approach**:
- App logic sees labels: clean, unified, simple.
- We initially tried stuffing everything into Envelope, but that polluted the canonical model with provider-specific concerns.
- IMAP folder membership has different semantics than Gmail labeling (COPY+DELETE vs label add/remove). Flattening too aggressively causes subtle bugs.
- Provider truth stays visible through provider-scoped IDs, sync cursors, capability flags, and folder-vs-label distinction.

**ProviderMeta note**: The type/schema remain as a reserved escape hatch, but current sync/store flows do not materially depend on it at runtime.

---

## D009: Compose — $EDITOR with YAML frontmatter

**Chosen**: Open $EDITOR with a markdown file. YAML frontmatter for metadata (to, cc, subject). Markdown body converted to multipart on send.

**Why $EDITOR**: Users already know how to write in their editor. Don't compete with neovim/helix/vim. This is one of the strongest product bets.

**Why YAML frontmatter**: Hugo/Obsidian/Jekyll pattern — widely known. Human-readable. Easy to parse (serde_yaml). Separates routing metadata from body cleanly.

**Context block for replies**: The original thread is included as a commented-out block below the compose area. This solves "I need to reference the original while writing" without building a split-pane multiplexer.

**Why not split pane / tmux-style**: Target users already run tmux or a tiling WM. Building a terminal multiplexer inside an email client is massive scope for marginal benefit. Violates "mxr is an email client, not a terminal multiplexer." The context block solves 80% of the reference need with minimal code.

---

## D010: HTML rendering — Distraction-free, plain text first

**Chosen**: Strip HTML to plain text. Reader mode strips further. No images. Browser escape hatch.

**Considered**: Terminal HTML rendering (sixel/kitty images), embedded terminal browser, plain text only, configurable external renderer

**Why plain text first**: "Distraction-free email is a feature, not a limitation." Newsletters hijack attention with flashy banners, tracking pixels, animated GIFs. Stripping to plain text shows just the words.

**Why no terminal images**: Inconsistent terminal support (sixel, kitty protocol). Gimmicky. Contradicts distraction-free philosophy. Terminal email clients have survived 30 years without inline images.

**Browser escape hatch**: `o` keybinding opens original HTML in system browser via xdg-open. Covers the 5% of emails that need rich rendering.

**Configurable external renderer**: Power users can set `html_command = "w3m -T text/html -dump"` for better table handling. Built-in default uses html2text crate.

---

## D011: Reader mode — Strip to human content

**Chosen**: Active stripping of signatures, quoted replies, legal boilerplate, tracking junk.

**Why**: The rendering pipeline already converts HTML to text. Reader mode is one more pass on top. Same pipeline serves search indexing (cleaner text), thread export (tighter LLM context), and future rules matching.

**Implementation**: Regex patterns and heuristics, NOT ML. `-- \n` for signatures (RFC 3676), `>` prefixes and "On ... wrote:" for quotes, keyword matching for boilerplate.

**Display**: Stats shown in status bar ("reader mode: 342 → 41 lines") to reinforce value on every message.

---

## D012: Unsubscribe — One-key via RFC 2369

**Chosen**: Parse List-Unsubscribe header at sync time. `U` keybinding with confirmation.

**Why this works**: RFC 2369 List-Unsubscribe is a standard header that most legitimate newsletters include. RFC 8058 adds one-click HTTP POST. Most Substack/Mailchimp/ConvertKit newsletters support this. The user never leaves the terminal.

**Fallback**: If header absent, scan HTML body for unsubscribe links (lower confidence).

**Storage**: UnsubscribeMethod enum stored as JSON on the messages table. Parsed once at sync time, instant when user hits `U`.

---

## D013: Snooze — Local-first, Gmail archive integration

**Chosen**: Local snooze with Gmail archive on snooze, inbox restore on wake.

**Why local**: Gmail API has no snooze endpoint. Snooze in Gmail web is internal only. Local implementation is actually better — full control, works offline, extensible (conditional snooze later via rules).

**Gmail integration**: On snooze, message is archived on Gmail (INBOX label removed). On wake, INBOX label re-applied. State is consistent across mxr and Gmail web.

**Implementation**: `snoozed` SQLite table. Daemon runs a wake loop checking every 60 seconds.

---

## D014: Rules engine — Deterministic data first, scripts later

**Chosen**: Rules as serializable data (Conditions + Actions), not scripts.

**Why data first**: Rules must be inspectable, replayable, idempotent, and dry-runnable. "Show me what this rule would do" must work before "run this rule." Users need trust before they rely on automation. Scripts are escape hatches (shell hooks), not the foundation.

**Phasing**: v0.2 declarative rules, v0.3 shell hooks, future scripting runtime (Lua/Rhai).

---

## D015: Adapter strategy — historical note, later overridden

**Chosen at the time**: First-party Gmail sync + SMTP send. Community adapters for everything else.

**Why not build IMAP**: IMAP is not the maintainer's use case. Building for checkbox coverage instead of actual usage leads to poor quality. The architecture is clean enough that IMAP is a great community adapter candidate.

**Why not IMAP first**: We considered this because IMAP is the open standard. Rejected because Gmail is the actual use case, Gmail API is significantly better for sync (delta via history.list), and IMAP requires more complex state management (UIDVALIDITY, connection pooling, IDLE).

**Adapter kit**: The project provides traits, a fake provider, conformance tests, fixture data, and a "how to build an adapter" doc. Otherwise "extensible" is just words.

---

## D016: Name — mxr

**Chosen**: mxr (pronounced "mixer" or as letters)

**Why**: Short, distinctive, terminal-friendly, easy to type, available on crates.io, no CLI binary conflicts, no significant GitHub repo conflicts. Subtle connection to MX records. "Mixer" works as metaphor (multiple backends, mail + automation).

**Rejected names**:
- `mailx`: Already a standard Unix command. Would conflict in $PATH.
- `helo`: Taken on crates.io (v0.0.0 name squatter).
- `vox`: Name overloaded in GitHub (VoxelSpace, VoxCPM).
- `kite`: Taken on crates.io (search engine library).
- `letterbox`: SEO muddied by Letterboxd movie site.

---

## D017: IPC protocol — JSON over Unix socket

**Chosen**: JSON request/response over Unix domain socket.

**Considered**: gRPC, HTTP REST, raw binary, named pipes

**Why JSON over Unix socket**: Simple, debuggable (socat can talk to it), fast enough for local IPC, no external dependencies, easy for community tools to interact with.

**Implemented shape**: `IpcMessage { id, payload }`, where `payload` is `Request`, `Response`, or `DaemonEvent`.

**Boundary rule**: The daemon serves reusable truth/workflows. Client-specific shaping stays in clients. The protocol now tracks four conceptual buckets: `core-mail`, `mxr-platform`, `admin-maintenance`, `client-specific` (the last one should stay out of daemon IPC).

**Why not gRPC**: Too heavy for local tool. Adds protobuf compilation, code generation, runtime dependency.

**Why not HTTP**: Unnecessary overhead. No benefit of HTTP semantics for local process communication.

---

## D018: Encryption — Defer entirely, use standard protocols when ready

**Chosen**: No encryption in v1. When implemented, use PGP and/or age, not custom crypto.

**Considered**: SSH key-based custom encryption (mxr-to-mxr only), PGP integration, age integration, autocrypt.

**Why not custom SSH encryption**: Creates a proprietary protocol only mxr users can read. Zero utility at launch (network effect problem). Rolling your own crypto protocol is universally advised against.

**Future plan**: PGP integration with good UX (make existing standards not suck), potentially age support for users who hate PGP. mxr's angle on encryption is UX, not protocol invention.

---

## D019: Vim motions — Wire ourselves, no drop-in crate

**Chosen**: Implement vim navigation keybindings manually in the event loop.

**Why**: No "vim navigation for ratatui" drop-in exists. But the surface area is small (~20 keybindings for navigation). It's a match statement, not a framework. The real design work is the configurable keymap layer and action dispatch system.

**Multi-key sequences** (like `gg`): Small state machine with 500ms timeout. ~50 lines of code.

**Key architectural insight**: Keybindings and command palette both dispatch through the same Action enum. Build the action dispatch system once, both input methods use it.

---

## D020: Embedded terminal multiplexer — Rejected

**Chosen**: Don't build split panes. Users have tmux/zellij/tiling WMs.

**Why not**: Target users already have terminal multiplexing. Building one inside mxr is massive scope, violates "mxr is an email client, not a terminal multiplexer." The context block in compose files solves the reference problem with minimal code.

---

## D021: Drizzle ORM — Not applicable

**Noted**: Drizzle was suggested early in planning. It's a TypeScript ORM. We're building in Rust. Not applicable. The Rust equivalent discussion led to choosing sqlx (see D003).

---

## D022: Cloud backend — Rejected

**Chosen**: Local daemon, not cloud.

**Why**: The entire pitch is "local-first." A cloud backend contradicts the core value prop, adds infrastructure cost, and creates a dependency. The daemon runs locally. No cloud required.

---

## D023: Google Workspace CLI as adapter foundation — Rejected

**Noted**: gws CLI (https://github.com/googleworkspace/cli) was the original idea for Gmail integration. Rejected in favor of direct Gmail API (see D006). The gws CLI should be treated as if it doesn't exist.

---

## D024: Progressive body indexing — SUPERSEDED by D049

~~**Chosen**: Index headers/snippets at sync time. Index body text when the body is fetched (on first read).~~

~~**Why**: Keeps initial sync fast (headers only). Search works immediately against subjects and snippets. Gets richer as the user reads messages. Bodies are the expensive part — fetching all of them upfront would make initial sync very slow for large mailboxes.~~

Superseded by D049. Bodies and body text are now indexed at sync time.

---

## D049: Eager body fetch replaces lazy hydration

**Chosen**: Fetch envelope + body together during sync. No on-demand body fetching.

**Considered**: Keep lazy hydration with better prefetch, eager fetch for recent + lazy for old.

**Why eager**:
- Lazy hydration caused visible "Loading..." in TUI when opening messages — violates "blazing fast" UX
- Network calls at read time mean offline access only works for previously-read messages
- Progressive search indexing meant body text wasn't searchable until opened
- The complexity of maintaining two fetch paths (sync + on-demand) wasn't justified

**Trade-offs accepted**:
- Initial sync downloads more data (~2-5x per message for Gmail Full vs Metadata format)
- Storage grows proportionally to mailbox size, not reading habits
- Sync is slightly slower per batch (offset by eliminating background prefetch)

**What changed**:
- `SyncBatch.upserted` is now `Vec<SyncedMessage>` (envelope + body paired)
- `fetch_body` removed from `MailSyncProvider` trait
- Gmail uses `MessageFormat::Full` instead of `Metadata`
- IMAP uses `BODY.PEEK[]` instead of `BODY.PEEK[HEADER]`
- Body prefetch loop removed from daemon
- `GetBody` handler reads from SQLite only, no provider call
- Search indexes body text immediately during sync

---

## D050: Hybrid search — English default, multilingual opt-in, lazy model delivery

**Chosen**:

- Tantivy BM25 stays the default lexical path
- local semantic retrieval is added as an optional second retrieval path
- `bge-small-en-v1.5` is the default local profile
- `multilingual-e5-small` is opt-in
- `bge-m3` is optional advanced install only
- model weights are lazy-downloaded into the mxr data dir
- dense ANN state is rebuildable from SQLite, not treated as canonical storage
- BM25 + dense retrieval fuse with Reciprocal Rank Fusion

**Considered**:

- always-default multilingual profile
- shipping model weights inside the binary
- `sqlite-vec` as the primary dense retrieval engine
- cloud-only embeddings

**Why this choice**:

- English default keeps first-use download and CPU cost smaller for the common case
- multilingual still matters, but opt-in avoids penalizing every user
- lazy model delivery preserves the single-binary install story without making the binary huge
- SQLite remains the canonical store for chunks, embeddings, and profile state
- a rebuildable sidecar ANN index matches the existing Tantivy pattern
- RRF gives robust hybrid ranking without forcing incompatible score spaces into fake normalization

**Why not always-default multilingual**:

- larger default footprint
- slower first enable for users who do not need it
- weaker product default for the majority-English use case

**Why not bundled model weights**:

- binary size balloons immediately
- every user pays for every profile whether they use it or not

**Why not cloud-first embeddings**:

- breaks the local-first story
- adds network latency and privacy concerns to core search

---

## D051: Workspace boundaries — real crates, one product surface

**Chosen**:

- keep the repo-root package `mxr` as the install/product surface
- make the logical seams under `crates/` real workspace crates
- default internal crates to `publish = false`
- enforce seams with normal Cargo dependencies, not `#[path]` source inclusion

**Why**:

- architectural seams only matter if Cargo enforces them
- one product package is simpler for users than publishing a constellation of crates
- private workspace crates avoid accidental coupling without creating crates.io noise
- daemon remains the integration root, which is correct for the application architecture

**Trade-offs accepted**:

- more `Cargo.toml` files in the repo
- one new shared utility crate (`mxr-outbound`) exists because outbound message building is a real seam shared by compose and send adapters
- clients still use some local utility crates (`config`, `compose`, `reader`, `mail-parse`) even though they remain runtime clients of the daemon

**What changed**:

- `crates/daemon/src/lib.rs` no longer source-includes pseudo-crates via `#[path]`
- internal seams are normal workspace crates with path dependencies
- shared mail parsing moved into `mxr-mail-parse`
- shared outbound message building moved into `mxr-outbound`
- `mxr-search` no longer owns store-backed saved-search service glue

---

## D052: HTTP bridge is a gateway, not a transport adapter (transport-adapters Q1)

**Chosen**: The HTTP/WebSocket bridge (`mxr-web`) *consumes* the client transport (`Connector`); it is NOT a `ServerTransport` implementation. Browser-native access stays REST+WS over the bridge.

**Considered**: Make the bridge a WS-binary byte-stream `ServerTransport` so browsers speak the raw IPC frame protocol; keep it a gateway.

**Why gateway**:
- Discovery measured the bridge: ~100 lines are transport plumbing, ~5,500 are presentation (per-route handlers, view-model assembly, SPA serving, OpenAPI, security posture). Forcing it to implement the same trait as UDS would misshape the trait around a presentation layer.
- The ecosystem premium is on the protocol, not transport pluggability (the Podman/varlink regret: v1 shipped a novel RPC layer, the ecosystem wouldn't rewrite Docker-API tooling, v2 deleted it for Docker-compatible REST). mxr freezes the wire protocol and abstracts only the byte stream.
- Typed-transport RPC (tarpc's `Transport` over Rust-typed messages) would exclude curl/jq/scripts/non-Rust agents — against mxr's CLI-first JSON shape.

**Trade-offs accepted**:
- A future non-REST browser client that wants raw frames would need a WS-binary adapter added then (revisit only if it appears).
- The bridge's security posture (bearer token, loopback enforcement) is not shared with the trait, but it is directly reusable by a future TCP adapter.

---

## D053: Transport traits live in a new `mxr-transport` leaf crate (transport-adapters Q4)

**Chosen**: A new `crates/transport` (`mxr-transport`) crate owns the transport seam — `ServerTransport` / `TransportListener` / `Connector` traits, `PeerInfo`, `TransportCapabilities`, `unix://` addressing, and the UDS + in-memory adapters. It is a pure byte-stream crate depending on **no** internal `mxr-*` crate (only `tokio` / `async-trait` / `thiserror` / `tracing`); a `mxr-protocol` dependency may arrive in phase 5 with the additive `Authenticate` request.

**Considered**: Put the traits inside `mxr-protocol`; a new leaf crate.

**Why a new crate**:
- Keeps `mxr-protocol` a pure wire contract (types + codec). Transport is "where bytes come from," a different concern; co-locating them would blur the frozen-protocol boundary.
- Transport carries no protocol types today (traits deal only in byte streams and peer/auth evidence), so it stays even leaner than protocol — a genuine leaf.
- Mirrors the provider adapter system's crate shape (a leaf crate of object-safe traits, capability flags, a fake/in-memory reference impl behind a feature) — the discovery's explicit template.
- `mxr-client` and `mxr` (daemon) depend on it; `tui`/`web`/`mcp` reach it only transitively through `mxr-client` and still cannot depend on the daemon.

**Trade-offs accepted**:
- One more workspace crate. Justified: the seam is real and shared by both a client (`Connector`) and the daemon (`ServerTransport`), exactly the case for a leaf crate.

**What changed**:
- `UdsServerTransport` absorbed the UDS socket lifecycle (bind, `chmod 0600`, stale-socket cleanup, successor detection) that was inline in `server.rs`; the pid file and index-lock singleton stayed daemon-level.
- `IpcConnection` became generic over a `Connector` (`connect_with`); the path constructor builds a `UnixConnector` internally.
- `PeerInfo` (UDS peer credentials) is threaded into the dispatch context; no policy reads it yet (phase 5's token gate does). `PeerAuth::UnixPeer` always carries real creds — a `peer_cred` failure fails that connection closed rather than fabricating an identity — so phase-5 policy can trust a `UnixPeer` match.
- The conformance corpus runs every scenario over four harnesses: the socketpair/duplex carriers plus the real UDS and in-memory transports through `bind`/`accept`/`connect`.
- **`MXR_DAEMON_ADDR` single-source resolution**: the daemon bind, autostart, the socket probe, doctor's reachability, and the request path all resolve through the same `TransportAddr::resolve` (precedence `MXR_DAEMON_ADDR` > `MXR_SOCKET_PATH` > per-instance default), so start / probe / request never disagree. The standalone `mxr-tui` / `mxr-web` / `mxr-mcp` clients stay on `mxr_config::socket_path()` this phase; their `MXR_DAEMON_ADDR` adoption lands in phase 5.

---

## D054: Phase 5 transports — TCP+token, stdio, `cmd://`; token gate in the serve core; no protocol-version bump

**Chosen**: Ship three transports with opposite trust models and one additive protocol request.

- **5a — TCP loopback + token** (`TcpServerTransport` / `TcpConnector`): binds loopback only and **refuses non-loopback outright** (Q2: no in-daemon remote — off-machine reach is `dial-stdio` over SSH). Its accept surfaces `PeerAuth::TokenRequired`.
- **5b — stdio server** (`mxr daemon --stdio`): serves exactly one connection over stdin/stdout, `PeerAuth::LocalProcess` (the spawner authenticates), stdout carries only frames. Cannot run alongside a socket daemon (same exclusive state).
- **5c — `cmd://` connector** (`CmdConnector`): spawns a command and wraps its stdio as the byte stream (kill-on-drop, stderr passthrough), so `MXR_DAEMON_ADDR="cmd://ssh -T host mxr daemon dial-stdio"` works for the CLI. Argv is whitespace-split — no shell quoting.
- **5d — in-process bridge**: **deferred**. The win is latency-only (Q5 is "optional, recommended, no behavior change"); it requires rethreading `mxr-web`'s ~50 `socket_path` call sites onto a `Connector`, a self-contained web-crate refactor carved out to bound this change's blast radius.

**Auth gate**: `Request::Authenticate { token }` → `ResponseData::Authenticated`. The gate is **connection-scoped state in the serve core** (not the transport, which stays protocol-free; not the stateless dispatcher, which has no connection notion). A `TokenRequired` peer gets `IpcErrorKind::Auth` on every request — and no events — until a successful `Authenticate`; the `Authenticated` ack is sent inline so it always precedes any buffered event. UDS/memory/stdio start trusted and are byte-for-byte unchanged (pinned by corpus no-auth tests, so an accidental token-gate on UDS fails loudly).

**Token store**: the IPC token is a **dedicated** secret, distinct from the HTTP bridge token — `MXR_DAEMON_TOKEN` (env) **>** `<config_dir>/daemon-token` (0600, atomic `O_EXCL` create, 0600 re-asserted on read), via `mxr_config::resolve_daemon_token`. Reusing the bridge token would be a privilege leak: the bridge's `/api/v1/auth/local-token` endpoint hands its token to any loopback caller. The gate's comparison is constant-time (`constant_time_eq`). The `TcpConnector` also refuses non-loopback targets so the token is never sent in plaintext to a remote host (the server refuses non-loopback binds; the client closes the other half).

**No `IPC_PROTOCOL_VERSION` bump** (stays 4): the change is additive-only; an old client never emits `Authenticate`, and the only transport that requires it (TCP) is new, so no existing UDS exchange changes shape. The build-id handshake (`daemon_requires_restart`) already forces a restart on any binary upgrade, so a bump would only add spurious restart churn.

**Client adoption**: the CLI builds its connector from `MXR_DAEMON_ADDR` (`unix://`/`tcp://`/`cmd://`); autostart and the stale-socket probe are skipped for the non-unix schemes (they manage their own reachability). TUI/web/MCP route socket resolution through the shared `TransportAddr::resolve_unix_socket` (re-exported from `mxr-client`) — `unix://` only, `tcp://`/`cmd://` rejected with a clear message (support can follow demand).

**Conformance**: scenarios 1–13 gain a fifth harness (real TCP+token, post-`Authenticate`); scenario 14 is a bespoke auth matrix (pre-auth reject / bad token reject / good token unlock) plus no-auth pins for the four implicit-trust transports.

---

## D055: Abstract the byte stream, not the RPC layer (transport-adapters)

**Chosen**: A transport adapter produces a connected `AsyncRead + AsyncWrite` byte stream plus peer/auth evidence — nothing more. The wire protocol (`IpcMessage` / `Request` / `ResponseData` / `DaemonEvent` + `IpcCodec` framing) is frozen above every adapter.

**Considered**: A typed `Transport` trait over Rust-typed messages (tarpc's model); abstracting the RPC layer itself.

**Why byte-stream-level**:
- The ecosystem premium is on the protocol, not transport pluggability. Podman v1 shipped a novel RPC layer (varlink); the ecosystem wouldn't rewrite Docker-API tooling and v2 deleted it for Docker-compatible REST over UDS. Freezing the message protocol and abstracting only the listener/dialer is the pattern successful projects (Docker, LSP, MCP, systemd) converge on.
- A typed-RPC transport (tarpc) excludes curl/jq/scripts/non-Rust agents — directly against mxr's CLI-first JSON shape. A byte stream carries the same JSON frames everywhere, so every adapter is scriptable.
- The serve core (lanes, task-per-connection, event fan-out, panic guard, `EventsLagged`) stays shared and generic over the stream; adapters only produce connections, so backpressure and the conformance corpus never fragment per adapter.

**Trade-offs accepted**: adapters cannot negotiate protocol shape per transport — intentional; the protocol is the invariant.

---

## D056: Auth evidence is part of the transport contract (`PeerInfo`) (transport-adapters)

**Chosen**: `TransportListener::accept` returns `(BoxedIo, PeerInfo)`; `PeerInfo` carries `PeerAuth` — `UnixPeer { uid, gid, pid }` | `LocalProcess` | `TokenRequired` (additive). The transport surfaces identity evidence; the serve core decides policy.

**Considered**: accept returns bytes only, and the daemon re-derives peer identity out-of-band.

**Why in the contract**:
- The Tailscale lesson (`safesocket`): identity evidence is per-transport (UDS peer creds, a pipe SID, a token) and must be surfaced by the abstraction, not just bytes. A transport that hides it forces the daemon to special-case each carrier.
- `UnixPeer` always means the OS reported real credentials for this connection — a `peer_cred` failure fails that connection closed rather than fabricating the variant, so phase-5's token gate can match `UnixPeer` and *know* the creds are genuine.

**Trade-offs accepted**: a new transport with a novel identity kind adds a `PeerAuth` variant. Additive by construction — existing variants are undisturbed.

---

## D057: Transport-contract conformance in `mxr-transport`; protocol conformance stays in the daemon (transport-adapters, phase 6)

**Chosen**: Split the reusable conformance suite. `mxr-transport` (feature `conformance`) exports `run_transport_conformance` / `run_token_auth_conformance` — the **transport contract** (bind/accept/`stop_accepting`/`cleanup`, cancel-safety, a bidirectional stream, `PeerInfo`↔capability coherence), protocol-free. The daemon keeps the **protocol** corpus (`crates/daemon/src/serve/ipc_conformance.rs`) — id correlation, out-of-order completion, lane back-pressure, event fan-out, framing edges, the `Authenticate` gate.

**Considered**: One suite. Per the phase-6 spec's original 6a option, export a minimal fake-provider-backed `AppState` + serve loop from `mxr-test-support` so out-of-tree adapters run the *protocol* corpus against their own transport.

**Why the split**:
- An out-of-tree transport crate must prove conformance "without reading daemon source" and "depending only on `mxr-transport`" (phase-6 exit criteria). Requiring a daemon serve core + `AppState` + a fake provider would pull essentially the whole daemon into an adapter's dev-dependencies — the opposite of a leaf-crate kit.
- Protocol behavior is transport-independent by construction, and the in-tree corpus already proves it by running every scenario over the real UDS / in-memory / TCP transports. An adapter author re-running it would test the daemon, not their adapter. What they actually need to prove is that their byte stream and its lifecycle behave — exactly the transport suite.
- **The transport suite covers the protocol's byte-envelope requirement**, so the split leaves nothing untested out-of-tree. `run_transport_conformance` round-trips a payload at the codec's 16 MiB max-frame size each way (a documented `MAX_PROTOCOL_FRAME_BYTES` const mirroring `crates/protocol/src/codec.rs`, so the leaf crate needs no `mxr-protocol` dependency). A transport capped below the cap would pass a small round-trip yet fail the daemon's near-limit-frame scenario in production — the large-frame check catches that at the transport layer. It also asserts tri-coherence between `connector.auth_token()`, `capabilities.auth.token`, and the accepted `PeerAuth` (a mismatch would make the IPC client send an unwanted `Authenticate` handshake), and cancel-safety across a parked-then-dropped `accept`.
- Mirrors the provider kit's `run_sync_conformance<P>` shape: generic functions in the reference-impl leaf crate, consumed via one dev-dependency and a `#[tokio::test]`. Proven end-to-end by an out-of-tree scratch crate that implements its own transport and passes the suite (including the 16 MiB envelope) depending only on `mxr-transport`.

**Trade-offs accepted**: two conformance entry points instead of one. Justified — they test genuinely different contracts (byte-stream lifecycle vs. protocol semantics) and have different, correct homes.

---

## D058: `SyncNow { background }`, live sync progress, and one analytics repair per backfill (issue #179)

**Chosen**: Sync becomes ack-and-run, with progress readable from the status row and from events, and one shared finalizer for every sync path.

- **`Request::SyncNow { account_id, background }`** (`#[serde(default)]`, so an older client's wire bytes still mean the old blocking call). `background: true` marks the account as syncing, spawns the pass, and acks. `false` is unchanged: the daemon answers when the pass is over, still detaching at `MANUAL_SYNC_TIMEOUT`. **No `IPC_PROTOCOL_VERSION` bump** — additive only, same reasoning as D054, and the build-id handshake already forces a restart on any binary upgrade.
- **`AccountSyncStatus.progress: Option<SyncProgressData>`** (`current`, `total`, `message`) — live, in daemon memory, never persisted. It changes several times per page, which is not worth a write per step, and it means nothing once the daemon that reported it is gone. Non-daemon status builders (`mxr doctor` reading the store directly) report `None`.
- **Engine progress hook**: `SyncEngine::sync_account_reporting(provider, sink)` with `mxr_sync::SyncProgress` (`PageFetched` / `PageStored` / `PageIndexed`). The sink is a plain `&(dyn Fn + Send + Sync)`, so `mxr-sync` keeps no dependency on the protocol or the daemon. Only `PageStored` adds to the run's count — the same page is reported three times.
- **One finalizer**: `loops::SyncPass` + `begin_sync_pass` / `run_sync_pass` / `finalize_sync_pass`. The sync loop, the manual handler, and the detached-sync reaper all use it, so all three write the same status, complete the same log row, emit the same events, and run the same post-sync fan-out. Before this the reaper skipped the fan-out entirely and the manual handler ran a partial one.
- **Analytics repair once per backfill**: `incremental_analytics_backfill` is skipped while `has_more` or the initial backfill cursor is still live, and the skip is recorded as a **debt on the account** (`SyncRun::analytics_repair_owed`) that the first pass to find the backfill over settles. Measured at 82-106s per call on a 50k database *regardless of page size* — it is a whole-table `WHERE column IS NULL` repair, not an incremental one. Running it per page put roughly ten minutes of writer contention behind a 26s seed, and a real Gmail account paging 500 messages at a time paid it every page. Deferring the *work* is safe because the steps filter the whole table, so the settling run repairs every row the earlier pages left — but deferring the *decision* is not something the post-sync fan-out can own: the fan-out only runs for a page that carried messages, and a provider ends a backfill with an empty final page (Gmail when the page after a `nextPageToken` turns out empty, IMAP when the last UID chunk is all deleted). Nothing else in the daemon runs the repair — there is no startup call — so a missed settling run would leave analytics wrong until a later sync happened to land messages. The decision therefore lives in `finalize_sync_pass`, which runs for every pass including empty ones, and the repair is spawned from there rather than from `post_sync_fanout`. Rules and delivery scanning stay per page — they scale with the page, not the mailbox, and users expect labels promptly.
- **Detach reaper aborts on no progress, not on elapsed time**: the grace period now measures silence. A 50k backfill legitimately outlives any grace worth giving a wedged sync, so elapsed time cannot tell the two apart; the progress counter can.

**Considered**: having `background: true` just wake the account's sync loop (`idle_notify`) and ack. Rejected — the wake is indistinguishable from "sync started", so a client that acks and polls could read the account as idle before the loop picked the work up, and the reaper's missing fan-out would have stayed unfixed.

**Trade-offs accepted**: `mxr sync` without `--wait` now reports only that a sync started; failures after that point show on the status row rather than in the command's exit code. That is what `--wait` is for, and it is the honest shape for an operation that runs for minutes.

**Two states, not one, for "the account is busy"**: `sync_in_progress` is now `has_more || a background sync is queued`. A background `SyncNow` is acked before its pass has taken the provider lock, and in that window another pass can finish and would otherwise write "idle" over a client's live request. The claim that keeps that flag true is an RAII guard, released on drop, so a panic in the spawned pass or the runtime dropping it at shutdown cannot leave an account permanently "already syncing".

---

## D059: On a natural-key match the STORED `MessageId` wins, and the whole page follows it (issue #179 follow-up)

**Chosen**: `upsert_envelope_tx` reports what it did to the row — a `StoredEnvelope { id, vacated_thread_id }` — and the sync path rewrites its in-memory copy to match. `messages` has a `UNIQUE (account_id, provider_id)` natural key, so an envelope whose id derivation changed between releases (the 0.4.52 `from_provider_id` → `from_scoped_provider_id` switch, and any future change) resolves to a row that already exists under a different id. That row keeps its id; `Store::apply_sync_upserts` takes the page by `&mut` and points the envelope, the body, and the body's attachments at the stored id before writing them, and `SyncEngine` reads `upserted_message_ids` back off the page after storing it — so the lexical index entry, reply pairs, `NewMessages`, and semantic ingest all name the same id as the rows.

**Considered**: re-keying the stored row to the incoming id. Rejected — `messages.id` is referenced by bodies, attachments, labels, keywords, reply pairs, snoozes, semantic chunks, and the search index; rewriting it means re-keying every dependent row inside the sync transaction, and any table missed leaves an orphan. Keeping the stored id touches nothing already on disk.

**Why it mattered**: dependents were written against the *incoming* id, which no `messages` row had, so the page failed on a foreign key — pinned by a test that asserted the failure. Reachable in practice as soon as a demo or fake profile's cursor is reset, and by design for anyone upgrading across an id-derivation change.

**The same read closes a second gap**: the upsert overwrites `messages.thread_id`, so once it has run nothing else knows which thread a re-threaded message left. The prior value comes back with the id, and the sync engine adds it to `threads_changed` — tombstoned when the move emptied the thread — so a client drops the metadata it cached for a thread that no longer holds the message. Previously only the thread the message *joined* was reported, and the vacated one was caught only when the JWZ rethread pass happened to touch it (which providers with native threading never run).

**Trade-offs accepted**: `Store::upsert_envelope`/`upsert_envelope_with_direction` now return the stored `MessageId`. Callers that write dependent rows afterwards must use it; callers writing a genuinely new message can ignore it. Two production callers do write dependents — the sync engine and `ingest_sent_message` (the Sent copy filed after a send) — and both follow the returned id. Every other call site in the tree is test setup. Audit them by temporarily marking `typed_id!`'s struct `#[must_use]` and running `cargo check --workspace` (no `--all-targets`, so `#[cfg(test)]` code stays out): the workspace lints turn the dropped value into an error at exactly the production sites that ignore it.

---

## D060: A pid is not a daemon — identity is proven before a signal, and re-proven when it goes out (issue #179 follow-up)

**Chosen**: The daemon writes a `daemon.identity` TOML record beside `daemon.pid` (`pid`, `started_at`, canonical `exe`, `instance`, `config_dir`, `data_dir`), and the two discovery paths carry opposite defaults.

- **Pid-file path: trusted unless disproven.** Only this profile's daemon writes this profile's pid file, so the profile is already established and the one thing left to rule out is pid recycling. The identity record answers that by start time. A record that names a different pid, or another profile, *contradicts* the file rather than saying nothing — the two are written and cleared together, so disagreement means one is stale, and it is a rejection. With no record at all the fallback is the weak "is argv[1] `daemon`", deliberately indifferent to flags and to which build it is. Anything unreadable counts as still ours.
- **`ps`-scan path: distrusted unless proven.** Nothing on the file system vouches for the pid, so the executable is matched by canonical path (not file name) and the candidate's environment must resolve the same profile as ours. A pid adopted this way gets a record stamped for it, so the next run has something exact to check.
- **The evidence travels with the pid and is re-run with the signal in hand.** Verification and signalling are seconds apart — the status probe between them can take five, and asking a wedged daemon for status is itself a reason for it to exit — so a pid handed to another process in that window would otherwise be signalled on a stale observation. Start time is re-checked always; for a scan-found pid, so are the executable and profile that identified it. The SIGKILL escalation re-checks too.

**Considered**: matching on the command line alone, which is what shipped before. Rejected by the bug: every mxr checkout builds a binary called `mxr` and `mxr demo` pins one instance name across every profile, so two checkouts (or two demo profiles) restarted and killed each other's daemons.

**Why the record sits beside the pid file rather than inside it**: a binary older than this change still reads `daemon.pid` as the plain number it has always been. A missing record is normal and simply drops the caller back to the weaker check.

**Trade-offs accepted**:
- Reading another process's environment is platform-specific and lossy. Linux uses `/proc/<pid>/environ`; macOS has no procfs and the kernel interface needs `unsafe`, which this workspace denies, so it parses `ps -E` text — split on where the next `KEY=` begins, because every macOS profile lives under "Application Support" and whitespace splitting truncated exactly the demo profiles this check exists for. A value that cannot be recovered makes the caller decline rather than adopt.
- Every unprovable case fails toward *not* signalling and starting a fresh daemon. A stranded daemon is recoverable; a killed neighbour is not.

**Addendum, 2026-08-20 (retro fix wave)**: the no-record fallback is no longer indifferent to *every* flag. It now also rejects a command line that spells out an `--instance` name that is not ours, in either spelling clap accepts. Rationale: "is argv[1] `daemon`" says yes to every mxr daemon on the machine, so a pid recycled onto a neighbouring profile's daemon passed the only check standing between it and a `SIGTERM`. Autostart always passes the marker, so a disagreeing name is the one thing a command line can say on the subject.

It is weighed as evidence, not proof — `--instance` is a marker the daemon parses and discards, and the profile still comes from the inherited environment — so it is confined to *verification*, where a wrong "no" drops through to the `ps` scan and the daemon can still be adopted by canonical executable and environment. The pre-signal re-check deliberately does **not** consult it: that check runs only where the start times agree or are both missing, and its "no" goes straight to clearing the lifecycle files of a daemon it never signalled, with no scan behind it. A name that is absent, value-less, or contains whitespace (unreconstructable from `ps` output) is not a mismatch. Both `ps` command-line probes gained `-ww` in the same change, because a truncated command line reads as a name that disagrees.

**The honesty half of the same change**: a client cannot tell "no accounts" from "the daemon ran out of time reading its database" unless the daemon says so, so `ResponseData::Status` carries `degraded: bool` and every renderer prints `unknown` instead of a zero. `FeatureHealthReport` gained `search`, taken once per report so a finding and the health block cannot disagree. And `mxr doctor --check` exits on `healthy`, which agents and CI read — so `healthy` now means no Error-severity finding, tying the exit code to the thing the report already prints as an error.

---

## D061: Companion processes, not a plugin framework

**Chosen**: Keep canonical mail state and mutation authority in mxr. Put specialized interpretation and orchestration in ordinary out-of-process companions that consume CLI JSON/JSONL or daemon IPC. mxr does not load companion code, maintain a plugin registry, manage companion installation or lifecycle, or expose provider credentials.

**Boundary**:
- Core owns accounts, provider access, sync, messages, threads, labels, attachments, drafts, composition formats, MIME assembly, sending, dry-runs, undo, and mutation validation.
- Companion candidates include LLM assistance, analytics, semantic enrichment, mail merge, and other specialized workflows.
- HTML and plain-text body support are core email capabilities. Expanding a template over recipient data is companion orchestration.
- A companion may analyse data or propose drafts and mutations. mxr remains responsible for validating, persisting, previewing, and executing them.

**Considered**:
- Keep every first-party capability inside the daemon.
- Build a managed plugin system with discovery, installation, lifecycle hooks, and an in-process ABI.
- Leave companion tools to scrape human-readable output or access the local database directly.

**Why companions over a plugin framework**:
- Preserves the Unix model: structured data crosses a documented process boundary and tools may be written in any language.
- Keeps optional dependencies, external services, failures, and release cadence outside the core mail runtime.
- Prevents extensions from bypassing provider abstraction, mutation safety, or the canonical store.
- Uses seams mxr already needs for its own clients instead of creating a second extension architecture.
- Allows strategically important first-party tools without making them required for reliable core mail.

**Migration rule**: This decision is not a mandate to extract existing built-in capabilities. Start with new, clearly bounded companions and improve the structured interfaces they require. Move an existing capability only when there is a concrete product or engineering benefit, not for architectural symmetry.

**Trade-offs accepted**: Companion installation and version compatibility are less seamless than an in-process framework. Cross-process calls add modest overhead, and rich UI integration may require additional protocol work. These costs are preferable to a privileged plugin runtime and a second package ecosystem.

## D095: The desk is the web app's home; arrival order is one key away

**Chosen**: The web app opens on the desk: You owe, Due, Waiting on and New from people, each row saying why it's there. Badges count only work: desk (owed plus due), reply queue and screener. Unread counts are gone from the sidebar and labels. The arrival-order inbox stays one key away (`g i`), and a setting makes it home instead.

**Considered**: Keeping the inbox as home with a desk tab; an unread-count badge beside the desk badge.

**Why**: Deferral is daily for most people, and "unread" gets misused as a todo flag (Microsoft Research, CHIIR 2019). The daemon already knows who is owed what, and leading with arrival order hid that. Counts on newsletters and receipts add anxiety without adding work.

**Trade-offs accepted**: A new user sees an unfamiliar home. The inbox setting covers people who prefer arrival order. (v0.6.36; `21-web-experience.md`)

## D096: One natural-time parser; clients store the previewed instant

**Chosen**: `mxr_core::natural_time` is the only phrase-to-time parser. It resolves in local time, or in the browser's IANA zone for web requests. The daemon's `ResolveTime` previews a phrase. Every client sends the chosen resolved instant (RFC3339) to mutations, never the words.

**Considered**: Keeping per-surface parsers; re-parsing the phrase at commit time.

**Why**: Five parsers disagreed, and one resolved "tomorrow 9am" as 09:00 UTC. Re-parsing at commit lets the stored time drift from what the user saw. (v0.6.34)

## D097: Mail kinds are rule-based, explainable, and corrected per sender

**Chosen**: One classifier (`mail_kind::classify`) places mail as People, Reading or Paper trail, and returns the rule that fired as a human reason. A one-key correction is stored per sender as a screener disposition (Allow, Feed, PaperTrail, Deny). Reading and Paper trail are views over the inbox, and sync keeps INBOX for their mail.

**Considered**: LLM classification; per-domain corrections; a separate kinds table.

**Why**: Users turn off categorisation that is opaque, on by default, or can't be fixed (Apple Mail categories, Spark, Notion Mail). Screener dispositions were already durable, per-sender state.

**Trade-offs accepted**: Rules miss edge cases that a model might catch, but every miss is visible and fixable in one key. (v0.6.38)

## D098: Sweeps commit only what their preview listed

**Chosen**: A sweep's dry run returns a single-use, scope-bound preview token. The commit archives preview ids ∩ still in the place ∩ unpinned. Each chunk rechecks pins and place membership under a per-account gate, taken after the provider lock. A whole-place sweep's confirm opens on Cancel.

**Why**: Rerunning the selection at commit time swept mail that a concurrent sender move or a reused rowid had added. The dry-run rule in `AGENTS.md` means what was previewed is what changes. (v0.6.38, v0.6.39, v0.6.41)

## D099: Done means archived, read, and gone until someone writes again

**Chosen**: Desk Done (`e`, the row check, or a short swipe) depends on the lane:
- You owe and New from people: archive, mark read, and dismiss.
- Waiting on: mark read and dismiss.
- Due: resolve the promise and dismiss, unless another promise on the thread is open.

Reply-later is cleared. A dismissal lasts until any new message is stored in the thread (a rowid/count watermark, not a Date header). Undo restores the per-message state exactly.

**Considered**: Permanent dismissal; Date-header watermarks.

**Why**: BK asked to "resolve an item… no action for me… don't bring it up again and mark read". New mail is new information, so it returns. Kept over permanent dismissal in D105. (v0.6.40)

## D100: Summaries belong in the list; the reader keeps the ask and the facts

**Chosen**: People rows in the desk, inbox, labels, reply queue and owed page show a one-line gist and the ask. The reader shows the verified-ask highlight, facts and promises, and shows a gist only for long threads (4 or more messages, or over 400 words). `GetThreadGists` answers from the cache. Missing gists go to a bounded background writer (people only, newest first, de-duplicated, with backoff). A gist is announced only if its thread gained no message while it was written.

**Why**: BK: "what's the use of me seeing the summary when I've already opened the email?" A summary is a triage tool. AI must never block reading or slow the list. (v0.6.42)

## D101: Delight is rare, earned and optional; feel never costs speed

**Chosen**:
- Low tide appears once per clearing, and is a still frame under reduced motion.
- Sound is synthesised locally, off by default, and follows the daemon chime setting. It never plays on navigation, in a background tab, or for held keys.
- Key hints appear after three pointer uses, once per action ever.
- No points, streaks or scolding copy.
- Keyboard-repeated actions never animate, and held keys never repeat destructive actions.

**Why**: Delight that is frequent, forced or slow becomes noise (Kowalski, Freiberg; Asana's frequency setting; Superhuman on game design over gamification). Speed is what users pay for. (v0.6.39)

## D102: Experience scores are graded independently and measured at real scale

**Chosen**: The experience rubric (v2) requires:
- Scores of 2 or more cite evidence checked by a grader who didn't build the work.
- Section-A scores of 3 need a five-day dogfooding log.
- Real-scale budgets (desk, owed, places, list scroll, new SQL) are measured read-only on a real, large mailbox and recorded with date and size.

**Why**: The v1 pass was self-graded, missed whole dimensions (triage at a glance, shared keys), and was scored on demo data. The worst bugs, a 120-second `mxr owed` and an 88k-row owed list, showed only on a real 110k-message mailbox. (2026-09-30)

## D103: `mxr owed` is the desk's You owe lane; `--all` keeps the raw list

**Chosen**: `ListOwedReplies` returns the desk's You owe lane for one account by default, computed by the desk itself (`get_desk_at`), in the lane's order: mail from people, in the inbox, from someone you have written to, with dismissals, snoozes and reply-later times respected. `older_than_days` and `within_days` narrow it by the latest message from them. `expected_days` is your usual reply time to that person (one day without history), and `usual_seconds` says when that history exists. `all: true` (`mxr owed --all`, `?all=true` on the bridge) returns the previous raw list from the store: every thread whose latest inbound has no later outbound, ranked by contact cadence. `is:owed-reply` in search keeps matching the raw set. The CLI, TUI Owed lens and web Owed page all use the default.

**Considered**: Pushing the desk's filters into the owed SQL as a second implementation; leaving `mxr owed` raw and documenting the difference.

**Why**: On a real 110k-message mailbox the raw list held 89,030 threads, mostly automated and archived mail, while the desk showed 7. Two answers to "who do I owe" taught people to distrust both. Reusing the desk computation keeps one rule and costs 32 to 47 ms in process on that mailbox (the raw path took about 210 ms for 50 rows). Scripts that relied on the wide list keep it behind one flag.

**Trade-offs accepted**: The default only sees conversations active in the last 30 days, like the desk, apart from reply-later returns. Older unanswered threads need `--all`. (2026-10-02)

## D104: Allow makes a person, not a conversation; the Screener is for strangers

**Chosen**:
- Being "in conversation" requires an actual exchange: you sent mail to them (To, Cc or Bcc, per the window or the contacts table), or you replied in that conversation. A screener Allow alone no longer counts.
- An allowed sender is still a person (`mail_kind::classify`), so their mail from someone you have never written to lands in New from people, and moves to You owe once you write. New from people keeps an allowed sender's mail for the desk's whole 30-day window, not only the 7 days it gives strangers, so Allow never takes a conversation off the desk.
- The Screener is for strangers: anyone you have written to is never screened. The screener queue and the desk's screener count both leave out senders you have sent mail to (To, Cc or Bcc), where sent mail follows the desk's rule: stored as outbound, or of unknown direction from one of the account's own addresses.

**Considered**: Keeping Allow as an exchange; a separate "trusted" disposition.

**Why**: Allowing someone says "this is a person I want to hear from", not "I owe them". Counting it as a conversation put first-time senders BK had only screened into You owe. The queue listed everyone with no decision, including people BK writes to: 1,131 of 9,195 queued senders on the real mailbox, and the demo's You owe people as "first-time senders". (2026-10-02)

## D105: Done comes back when someone writes again, by choice

**Chosen**: Desk Done keeps D099's semantics. A dismissal lasts until any new message is stored in the conversation, then the conversation returns to its lane.

**Considered**: Permanent dismissal, so a thread marked Done never returns.

**Why**: A new message is new information, and a permanent Done would hide replies that need an answer. To stop hearing from a sender, the screener (Deny, Feed, Paper trail) is the tool, not Done. Settled with D103 and D104 when the open questions in `21-web-experience.md` were closed. (2026-10-02)

## D107: Email is five modes, each with its own verb

**Chosen**: mxr treats email as five apps sharing one inbox: Messages (reply or start a conversation), To do (do it, schedule it, tick it off), Updates (glance and let go), Reading (read now or later, or unsubscribe) and Archive (file it, find it later). Each mode has its own verbs and rhythm. The full model is [22-email-modes.md](22-email-modes.md).

**Considered**: Keeping the desk plus places (Reading, Paper trail) and adding more places; a single smart inbox ranked by importance.

**Why**: Each kind of mail already has its own action, and the current app makes the user apply the wrong one: a sign-in alert from a person-looking sender sits in You owe as if it needed a reply, and admin with a deadline has no home at all. Places were organised by who sent the mail; modes are organised by what the user does with it.

**Trade-offs accepted**: Five modes plus Inbox is more navigation than one list. The desk stays as the one place to start the day, so a user who never opens a mode still sees what needs them.

## D108: One email can be in several modes, and handoff carries it forward

**Chosen**: A message is in every mode whose aspect it has (the conversation, the task and its deadline, the fact, the article, the record). Each mode keeps its own done state, with the `desk_dismissals` watermark, so done in one mode never clears another. Handoff passes an item to the next mode ("move to To do" after replying, "this needs me" from Updates). The provider archive happens only when the last mode holding the message lets it go.

**Considered**: One mode per message, chosen by precedence (as desk lanes dedupe today); archive as the shared done for every mode.

**Why**: An accountant's "send the signed form by Friday" is a conversation and a deadline at once. Forcing one mode loses one of them, and a shared archive means replying would silently drop the to-do.

**Trade-offs accepted**: Membership is a computed set, not a label, so a client can't read it from the provider. The delayed provider archive can surprise someone who checks Gmail directly; Inbox (everything) shows what modes still hold.

## D109: The rail is the five modes, with Inbox as the everything view

**Chosen**: The web and TUI rail lists Now (the desk), Messages, To do, Updates, Reading and Archive, then Inbox in arrival order. Reply queue, Waiting on and Owed become filters in Messages. Paper trail splits into Updates and Archive. Snoozed becomes a state each mode shows, with the cross-mode list under More. Screener, Invites, Deliveries and Subscriptions move into their mode or under More.

**Considered**: Keeping the current rail (`Sidebar.tsx`: Desk, Inbox, Reply queue, Waiting on, Snoozed, Reading, Paper trail, Screener); adding To do as one more entry.

**Why**: The current rail is a Gmail-style folder list organised by mail mechanics (flags, labels, timers). Users navigate by what they want to do. Adding To do alone would make nine entries and leave the mechanics in charge.

**Trade-offs accepted**: Existing routes and keys (`g q`, `g w`, `g p`) move or redirect, and the keymap parity test must change in the same release for web and TUI.

## D110: The desk is a cross-mode now view, not a sixth place

**Chosen**: The desk shows people you owe a reply (from Messages), to-dos and promises due soon (from To do), and one Updates digest a day (amended by D112: two cuts a day, with the latest as one card). It holds no item of its own: acting on a row acts in the row's mode. New from people moves into Messages.

**Considered**: Retiring the desk in favour of opening on Messages; keeping New from people on the desk.

**Why**: Starting the day needs one answer to "what needs me now?" across modes (D095 still holds). A desk that owns items would be a sixth mode with its own rules, which is how owed and desk counts drifted apart.

**Trade-offs accepted**: The desk's lanes become a composition of mode queries, so its speed budget (D1, under 300 ms warm) now covers to-do and digest reads too.

## D111: Classification is rules first, then the user's own model, with a reason on every item

**Chosen**: Placement runs in layers. Sender rules (`mail_kind::classify`) and screener dispositions set the base mode: Allow is Messages, Feed is Reading, PaperTrail is Updates or Archive, Deny is no mode. Deterministic message rules add aspects (admin verbs, due phrases, schema.org, receipts, invites). The user's configured model then decides what rules can't: whether there is a task, its due words, whether it's a notification. Due words must appear verbatim and are resolved by `natural_time`, never by the model. Corrections are stored per message and per sender and beat every layer. Every item says why it's there and what decided it. Background classification uses a loopback endpoint unless the user opts in for this feature explicitly.

**Considered**: Rules only (D097 as it stood); a model for everything.

**Why**: D097 kept kinds rule-based because users abandon opaque categories they can't fix, and that stays true for the sender's base mode. But sender rules can't see that one message from a person is a sign-in alert, or that a billing email has a deadline; those are message-level facts. Layering keeps every placement explainable and correctable, keeps working with AI off (the default), and keeps mail on the user's machine unless they configured otherwise (`GistPolicy::pin`, `llm_endpoint_is_local`, `relationship_data_allowed`).

**Trade-offs accepted**: This amends D097 and the "no automatic LLM classification" line in `21-web-experience.md` for message aspects only. A local model is slower and less accurate than a hosted one, so accuracy is measured on BK's real mail (counts only) before model placement counts toward the rubric.

## D112: Each mode shows an email its own way, not as a list of subject lines

**Chosen**: Each mode has its own unit, extracted data, up-front actions, rhythm and end state, set by the research in `docs/research/email-modes/`: Messages shows a person with topics inside (group threads keyed by thread, CC-only threads in Updates); To do shows an instruction (verb plus object) on a runway to its act-by date with one labelled button; Updates shows a briefing by source in two fixed cuts a day (08:00, 16:30), with Now showing the latest cut as one card; Reading shows readable items in an edition with a Later shelf; Archive shows records under an answer box. One key map covers Now and every mode, with `e` as done here everywhere. This amends D110's "one Updates digest a day". The full design is [22-email-modes.md](22-email-modes.md).

**Considered**: Five modes that each list emails with the same row (sender, subject, snippet) and only differ by membership; one digest a day.

**Why**: BK: "otherwise we'll end up with 5 good categorizations that just show lists again like traditional emails." Taskmaster found a marker that says "something to do" without saying what did not help planning; HEY, Shortwave and SaneBox fold notifications to one row per source; refinding studies favour records found by search over messages filed by hand. Fitz, Kushlev et al. found a few fixed batches a day helped where hourly did nothing, and a parcel update is stale by the next morning.

**Trade-offs accepted**: Five views and their extractors are more code than five filters, and each view's quality depends on extraction accuracy, which is measured on BK's real mail (rubric v3) before the shape counts as done.

## D113: Each mode indexes the part of the email it cares about

**Chosen**: Content units are extracted once per message (new text without quotes and signatures, article or link sections, record fields, attachment text, the gist). A typed, versioned recipe per mode in `crates/semantic` picks units, windowing and a context prefix: Messages indexes each message's new text prefixed with person and topic, plus the gist; To do one instruction chunk plus the body; Updates one fact chunk per message, deduplicated by template; Reading section-aware chunks and link items, embedded lazily; Archive a field chunk plus PDF text, leaving identifiers to BM25. Chunks are tagged with every mode they serve, embeddings are keyed by a hash of the chunk text, a baseline (header plus new text) is indexed at sync and enriched after classification, and messages carry recipe and classification versions so only stale ones reindex through the resumable index job. One embedding model and one ANN index per profile stay; search gains a mode filter beside `allowed_source_kinds`.

**Considered**: Keeping one recipe for all mail (`build_chunks`: a header chunk plus 120-word windows with 30-word overlap); a separate index per mode; recipes as user config from the start.

**Why**: One recipe re-embeds quoted history in every reply, splits a record's fields across windows, and spends embedding work on newsletters that are never read. Keying embeddings by text means a message in several modes costs one embedding per distinct chunk. A table in code can be versioned and tested; config can follow once the recipes settle.

**Trade-offs accepted**: Two passes per message (baseline, then enrichment) and a version stamp to track. Each recipe replaces today's chunking only when a local retrieval eval on BK's mail (top-5 hit rate, counts only) shows it at least as good.

## D114: Model work runs in a fast tier and a smart tier

**Chosen**: Bulk, low-nuance work (mode classification, Updates facts, baseline index extras) runs on the fast tier, the local model by default. Nuanced extraction (To do fields, Archive record fields, Messages' ask) runs on the smart tier: the user's cloud model when they configured one with their own API key, otherwise local with the fields marked unchecked. Only mail already classified into that mode reaches the smart tier. Config is `llm.tiers.fast` and `llm.tiers.smart`, each an `LlmOverrideConfig` inheriting from `[llm]`, with a fixed feature-to-tier table in code; `llm.overrides` stays for the features it covers today, with precedence override, then tier, then base. Each tier is pinned per request as `GistPolicy::pin` does; a cloud tier needs an API key, and enabling it names the tier and what it sends. Amounts and dates must appear verbatim and are checked in code, dates go through `natural_time`, the provenance chip names the model, and results are cached by content hash. Sign in with ChatGPT is parked until OpenAI publishes data terms for plan usage (`docs/issues/chatgpt-plan-usage-data-terms.md`).

**Considered**: One model for everything; a per-feature override for each new mode feature; Sign in with ChatGPT as the cloud credential.

**Why**: BK decided this on 2026-10-02. Classification reads every message, so it belongs on a local model; extraction of amounts, deadlines and links is where a stronger model pays, and restricting it to mail already in To do, Archive or Messages keeps the cloud's share small and bounded. A fixed table keeps the privacy story explainable; per-feature overrides for every new feature would multiply settings nobody tunes.

**Trade-offs accepted**: Users without a cloud model get local extraction with more unchecked fields. The default tier per task is not fixed in advance: `mxr modes eval --extract` compares local and cloud on the user's own mail and records counts, not content. A user may run both tiers in the cloud with no local model (BK, 2026-10-02): `[llm]` on a cloud endpoint plus `allow_cloud_background_classification = true`, with the opt-in stating that every incoming message is sent. No mode feature may require a local LLM server.

## D115: Every mode item has a relevancy window derived from its content

**Chosen**: Each item in To do, Updates, Reading and Now carries `relevant_from`, `relevant_until` and a `window_source`. The end comes from code, never a model: schema.org (`Event.endDate`, `Offer.validThrough`, `ParcelDelivery.expectedArrivalUntil`, `Invoice.paymentDueDate`), ICS `DTEND`, Gmail's `availabilityEnds`, or quoted words resolved by `natural_time`, with a per-kind default table (a one-time code 10 minutes, a verify link 3 days, a sign-in alert 2 days, a bill due plus 14 days, an offer 7 days) configurable per kind and per sender. Past its window an item leaves To do, Updates and Now on its own: to-dos move to an `expired` state, facts drop out of cuts and never break through, and record-worthy items file to Archive. Expiry never touches a to-do the user made or edited, never archives at the provider, and is shown as one "N expired since you last looked" line with restore, never a badge. Messages don't expire; the turn decays to Quiet. Nothing past its window enters Now. The design is "Items have a relevancy window, and the first run uses it" in [22-email-modes.md](22-email-modes.md).

**Considered**: One age window for everything (the desk's `DESK_WINDOW_DAYS = 30` today); no expiry, with "was due" rows and a reschedule-all button as Todoist does; letting a model judge staleness.

**Why**: BK, 2026-10-02: notifications "don't dismiss even after the thing is clearly stale... Notifications have a relevancy period." His store has 63 of 83 active deliveries with no event for over 30 days, because the active list has no age bound, and 50 unanswered RSVP requests, all for events already over. Android (`setTimeoutAfter`), ActivityKit (`staleDate`), Wallet (`expirationDate`, with expired passes hidden to a list you can unhide) and Gmail's deal annotations all put the end on the item; iOS notifications have no end time, which is why stale alerts linger. One age window is too long for a code and too short for a passport. Dates from code keep D111's rule that models don't invent dates.

**Trade-offs accepted**: The defaults without a source are judgement and will be wrong for some senders, so restores from the Expired list are counted to tune them. One timestamp per mode is stored to compute "since you last looked". A bill that expires unpaid relies on the biller's next email to reopen it.

## D116: The first run classifies newest first, lets windows clear history, and gives the undated rest one bounded catch-up

**Chosen**: Classification reads a queue ordered by message date, not sync order; the last 14 days run first through rules and the fast tier so Now is useful within minutes, then history runs newest to oldest in the background with progress. Windows apply during classification: an item already past its window is expired at birth, never surfaced and summarised in one line. Open-ended items (undated to-dos and promises, owed replies) from the last 14 days form one catch-up batch shown once, at most 25 rows, with keep or let go per row and "let go of all" behind a dry-run preview that equals the commit; older open-ended items are expired at birth. Beyond 90 days history is rules only (`modes.model_history_days`), and smart-tier record fields for older mail run lazily. Every item keeps a stable claim (`dedup_key`, `surfaced_at`, `expired_at`), so a rule or recipe change re-evaluates fields without re-surfacing anything, and new finds in old mail pass the same window and cap.

**Considered**: Classifying everything and letting the user triage it; HEY's fresh start (no history in the modes at all); Superhuman's Get Me To Zero (the user picks a cut-off and archives the rest); running the fast tier over all history.

**Why**: BK, 2026-10-02: "when we do the first classification I imagine there'll be tonnes of incoming todos and all that of old things." His store has 1,842 open promises, 93% undated, 90 of them from the last 14 days; as specified, `ListTodos` would open with all of them. Every product that handles a backlog bounds the window (HEY Screener 90 days, Superhuman a chosen time frame, Sunsama four days), saves what matters by a cheap signal, and makes the bulk action reversible; Todoist's own writer abandoned the app at around 50 overdue tasks. Over 90% of email replies come within a day (Kooti et al., WWW 2015), so an undated item older than two weeks is rarely still live. Model output on mail past its window would be discarded, so spending it there is waste; 90 days on BK's store is 4,605 messages against 110,285. Linear skips already-imported issues on re-import, the precedent for re-runs never re-flooding.

**Trade-offs accepted**: A live undated item older than 14 days is missed until a new message revives it or the user restores it from the Expired list. The generic IMAP adapter pages newest first (shipped: batches of 500 messages, INBOX first, then the other folders in LIST order, one folder at a time), which gives up the old parallel per-folder download; Gmail over IMAP still pages All Mail ascending. The cap of 25 is judgement, and on BK's mail undated promise precision decides whether the catch-up fits under it.

## D117: The open modes questions are decided, so building can start

**Chosen**: The values calls left in blueprint 22 are decided as listed in its "Decisions made on BK's behalf" section.
- **Money and links:** no one-click pay link in phase 1 (amended 2026-10-03: the action opens the email with the link highlighted, after two review rounds broke every gate; see `docs/issues/one-click-pay-link.md`), and no weekly money total.
- **Archive and Reading:** archive on last done stays on; highlights go to Archive search and a Markdown export.
- **Accuracy and identity:** a measured bar for the To do badge, and manual person merge with suggestions.
- **Interaction and privacy:** Got it stays on `.`; Reading engagement tracking is governed by `MXR_ACTIVITY`.
- **Expiry and first run:** promises and bills never expire silently; the catch-up window is asked once, defaulting to 14 days; the expired line stays.
- **Models and indexing:** GPT-6.1 Sol as the default escalation model, no TypeSafe Jev, and index recipes in code.
- **Deferred or declined:** Gmail offline deletion is deferred, and the Sign in with ChatGPT SDK is not built.

**Considered**: Leaving them open for BK.

**Why**: BK, 2026-10-02: "review and decide for me, I just want a working app." Each choice follows the research notes. Where they were silent, it takes the option that keeps data and asks less of the user.

**Trade-offs accepted**: Several defaults (the badge bar, the 14-day catch-up, Sol) are judgement calls that later use may overturn; each is a config value or one line in the plan.

## D118: The app teaches itself in place, with no tour

**Chosen**: mxr teaches the modes where each one is used and never with an onboarding tour. Every mode ships six surfaces: a header line under 12 words that names its job and verb; two empty states ("never had any" teaches what lands there, "clear for now" says when the next thing arrives); one first-encounter card of at most two sentences plus a key line, which closes on dismiss or on the mode's first verb and never returns, with seen state kept by the daemon per profile; a why line on every item with a what-next fragment; `?` leading with the mode's explanation before its keys; and keys shown with their verbs in the footer, tooltips and palette. Handoff toasts name where an item went, and always separate "Filed in Archive" from "Archived in Gmail". The first run is the one moment all five modes are shown together, as counts from the user's own mail with each mode's header line, followed by the catch-up. `mxr demo` and the glossary are offered, never pushed. The copy lives in one daemon table (`GetModeGuide`, `mxr modes explain --format json`) so every client and agent uses the same words. Each phase's definition of done includes its mode's surfaces and copy, and rubric v3 X13 grades them with a five-second check. The design and copy drafts are "The app teaches itself in place, with no tour" in [22-email-modes.md](22-email-modes.md).

**Considered**: A multi-step tour or deck of cards on first launch; chained coach marks; a tips page or "what's new" notifications; a human onboarding call as Superhuman ran; no explicit teaching, leaving the modes to explain themselves.

**Why**: BK, 2026-10-02: "since we're changing the email app to something people aren't used to, we need to explain ourselves a lot and teach people what the app is what things are and how to use them. I don't mean with a long intricate onboarding tour, I don't like those." NN/g finds tutorials interrupt, don't improve task performance and are forgotten, and that help triggered by the user's moment of need works better; Apple's HIG prefers context-specific tips and says not to show a tip for a feature someone already used. Carroll's minimal manual and Lazonder and van der Meij's replication found short, task-attached instruction teaches faster, while Kirschner, Sweller and Clark warn that no guidance fails novices, so each mode states its job explicitly. Explaining a classifier's decisions raised users' understanding by 52% (Kulesza et al., IUI 2015), which makes the why line the strongest surface. A call needs a person and the user's mail, which a local-first app has neither of. The research is [teaching-in-place.md](../research/email-modes/teaching-in-place.md).

**Trade-offs accepted**: Six surfaces per mode is more copy to write, test and keep true; the copy test and the daemon table keep it in one place. Someone who closes a card unread relies on `?` to find it again. The evidence is about contextual help in general, not about email modes, and the five-second check measures first impressions rather than use, so dogfooding has to confirm it.

**Amended 2026-10-07: hints at their element replace the first-encounter card, and the TUI tour is gone.** The card shown at the top of each mode is removed from the web app and the TUI, and so is the TUI's six-step "Start Here" walkthrough, which still described the pre-modes model. In their place each mode has hints: one sentence that names its key, attached to one element (the first row's why line on Now, the first runway bar in To do, a person's topic list in Messages, the first answer in Archive), shown the first time that element is needed and never again once dismissed by Esc or by acting on it. At most one shows at a time, none shows on arrival before the user has pressed a key or clicked on the page unless its element is the only thing there, and dismissing one never reveals the next. The web app renders a hint as an inline note under its element; the TUI puts it in the status line while the cursor is on the element. The first done here explains itself in its handoff toast. Seen state is kept per hint id in the daemon (`SetHintSeen`, `mxr modes hint`, migration 69 replacing `mode_guide_seen`), so web and TUI share it. The card's text stays as each mode's `about`, shown by `?` and `mxr modes explain`. The header line, empty states, why lines, `?` and keys with verbs are unchanged.

*Why*: BK, 2026-10-07: "Adding one big hint at the top of a page has essentially the same problem as a product tour: it front-loads information before the user needs it or even has enough context to understand where it applies... surface information at the moment of need, co-located with the UI element or action it relates to, rather than batching it upfront." The original evidence already pointed here: NN/g's help at the moment of need and Apple's context-specific tips. Audit A (ux-polish, 2026-10-07) found the TUI still opened a tour on first launch, which X13 fails outright.

*Trade-offs*: A hint only teaches the user who reaches its element, so a mode's model is no longer stated in full on first visit; the header line states the job and `?` holds the full explanation. Hints need an anchor per element in each client, which is more wiring than one card per mode; the anchors are named in one table in [22-email-modes.md](22-email-modes.md) ("The hints").

## D119: Sorting shows its work: freshness, an arrivals line that sums, and mail that is never sorted away

**Amendment (classification repair, 2026-10-18):** N1 no longer promotes every
message from a previously answered sender. Per-message List-Id, unsubscribe,
no-reply and Auto-Submitted evidence survives correspondence history. Explicit
email/sender/custom sorting choices retain precedence. Purpose, human response
occurrence and owner reply obligation are separate: only a conservative directed
request or an explicit reply-later timer creates Your turn. Unknown semantics
remains accessible without a debt claim. Current arrival destinations are bounded
local read projections; original placement, first-seen and corrections are not
rewritten. No provider/model work, new purpose cache or maintenance mutation is
needed. This supersedes the N1 wording in the original decision below and the
history-only attention rule in D104/D132. Coverage and limitations are documented
in the Messages guide. Headerless document recognition combines structured
reference/date/order-or-amount fields with delivery framing; informational
placement combines FYI/report delivery with recipient and request context.
Human answers use reply headers or local thread correspondence, independently
of new requests. Attention uses the reader's authored-text extraction, including
Outlook blocks and bounded earlier cached text rather than a separate splitter.

**Chosen**: Three trust signals, in order. First, freshness: the status bar's "Latest mail 5m ago · synced 30s ago" with sync warnings and the last five arrivals (`GetFreshness`, `feat/freshness-indicator`). Second, one quiet line on Now that accounts for every inbound email first seen since the user last opened Now: the counts per primary mode, plus Spam and screened out, sum to the total; To do and Archive are shown as "also" and never added; each count opens those emails in arrival order. Sync stores one arrivals row per inbound message (mode, rule, first-seen time, mode after a correction), because computed membership drops mail once it leaves the inbox. Third, four never-bury rules shown in the app: mail addressed to you from someone you've written to reaches Messages over any list or no-reply rule; security alerts and failed payments reach Now and dated deadlines reach To do, within their relevancy windows. Inbox rows name the mode each email went to. "Not sure" covers only rule conflicts (someone you've written to who only copied you; later, the fast-tier model disagreeing with the rules), at most three a day on Now. The weekly track record waits until per-email corrections are stored. "Clear" means accounted for, never "seen". Rubric v3 X14 grades it. The design and copy are "Sorting shows its work, so nothing feels hidden" in [22-email-modes.md](22-email-modes.md).

**Considered**: Leaving Inbox as the only reassurance; a daily digest of everything sorted away (SaneBox's model); a confidence score on every placement with a threshold; a "you've seen everything" marker; a track record shipped now from screener decisions; counting threads or people instead of emails.

**Why**: BK, 2026-10-07: "since it reorders emails, I'm always thinking: am I missing some important email? So from time to time I find myself jumping to the inbox tab just to see emails in order of arrival." He then said he only checks the newest timestamp there. Lee and See (2004) tie appropriate trust to showing an automation's purpose, process and past performance, which the rules, the arrivals line and the track record do. One discovered miss turns a whole tab into a place users sweep (Gmail tab complaints on Hacker News), so the mail where a miss costs most is never sorted away; Apple Mail already copies time-sensitive mail into Primary for the same reason. False alarms cause disuse (Parasuraman and Riley 1997), which is why "Not sure" is capped. Gmail's tabs and Outlook's Focused Inbox both kept a way back to everything, and Outlook tells users about mail sent to Other; SaneBox's digest exists so people don't miss mail and works because corrections happen inside it. The arrivals line keeps the user in the sorted view while showing that the sort lost nothing. On BK's mail (read-only copy, counts only, 2026-10-07): the last 24 hours had 50 arrivals (1 Spam, 8 Messages, 10 Updates, 31 Reading) and seven days had 461 (26 Spam, 54 Messages, 236 Updates of which 21 deliveries, 145 Reading), both summing, with no thread split across two primary modes. 242 of the 435 live seven-day arrivals had left the inbox and fall out of today's computed membership. Of 21 seven-day arrivals from people BK has written to, 3 went to Reading by List-Unsubscribe and 4 to Updates as copied; 12 security-looking alerts all went to Updates and none to To do. No confidence score exists, and BK's store has 0 sender decisions and 0 dismissed to-dos, so a track record today would read "you moved 0" for want of a way to move. The research is [trust-and-completeness.md](../research/email-modes/trust-and-completeness.md).

**Trade-offs accepted**: A stored arrivals row is a second record of placement next to computed membership (D097), so the two can drift; the row records where mail went, membership says where it is. The N2 security rule needs a detector that does not exist yet, and until it ships the in-app wording names only the rules that are true. Counting emails can read high on a busy day; the line stays muted and drops zero counts. The track record counts moves, not misses nobody noticed, and says so.

## D120: Global sync is explicit and version-gated

**Chosen**: `Request::SyncAll` and `Request::PreviewSyncAll` select every currently enabled sync-capable account allowed by the caller's scope. The daemon returns independent per-account start/join/failure results. `Request::SyncNow { account_id: None, .. }` keeps its historical default-account meaning. Global sync requires IPC protocol 6 so clients can identify daemons that do not implement these requests before sending them.

**Considered**: Reinterpret `SyncNow(None)` as all accounts; send `SyncAll` to an old daemon and depend on its parser error.

**Why**: Existing scripts and clients rely on `SyncNow(None)` targeting the default account. An explicit request preserves that wire behavior and gives callers per-account results; a protocol check gives older clients a clear update path without making them attempt an unsupported command.

**Trade-offs accepted**: Sync now requires a compatible daemon protocol. Legacy single-account requests keep their earlier semantics.

## D121: Reading opens items in Marginalia, and only mxr knows about the other

**Chosen**: Reading items open in Marginalia, BK's separate reading app, with `M` in the web app and TUI, `mxr reading marginalia send` in the CLI, and `mxr_reading_marginalia` in MCP. The first press sends the item (the saved article, else the issue as cleaned HTML) through Marginalia's general API, `POST /api/v1/articles`, which is idempotent on an `externalId` of `mxr:<item key>`; later presses only open the article recorded in `reading_marginalia` (migration 86). Highlights made in Marginalia are read back with `GET /api/v1/articles/{id}/highlights` into `reading_highlights` with `origin = 'marginalia'`, mirrored so a deletion there is a deletion here, and never touching highlights made in mxr: when a sent item opens in the web reader, after each sync for items sent in the last 60 days at most every half hour, and on request. The address is `reading.marginalia_url` in config; the personal token is in the secrets file and is checked with Marginalia before it is saved. Sending is a `Send`-class request with a dry run that contacts nothing. The integration lives in the daemon (the client in `mxr-reading`), not in a companion process, because its state (which item became which article, highlights read back) belongs with Reading's own tables and every client has to reach it through the daemon.

**Considered**: Embedding Marginalia in mxr; mirroring whole sources into Marginalia automatically, as its Readwise sync does; Marginalia calling mxr to push highlights; a companion process driving the CLI.

**Why**: BK, 2026-10-13: each mode should be a full app in its own right, he already refined a reading experience in Marginalia, and he doesn't want to manage two apps. Marginalia runs on a hosted backend with its own sign-in and model keys, so embedding it would bring cloud state into a local-first client; sending items one at a time, only when asked, keeps email content on the machine until the user chooses otherwise. BK chose the manual button and that mxr knows about Marginalia while Marginalia knows nothing about mxr, so Marginalia's API is general (any app with a token) and the read-back is mxr pulling. A companion couldn't add a key to the web app or TUI, or keep its mapping beside Reading's highlights.

**Trade-offs accepted**: An item's text leaves the machine on the first `M`, to Marginalia and its AI provider; the dry run, the button's title and the guide say so. Highlights come back only as quotes, without Marginalia's paragraph anchors (amended 2026-10-15: since #473 the anchor is stored as `paragraph_index` but not drawn, because nobody has checked that Marginalia numbers paragraphs the way mxr does). The reading experience itself still differs between the apps until the shared reader package (`planetaryescape/reader`) lands (amended 2026-10-15: it landed in #457, v0.6.98, and mxr's web reader pins v0.1.3 since #470).

## D122: The assistant is a daemon agent over the MCP tools, with approval enforced in code

**Chosen**: A chat assistant in a right-hand web sidebar (closed until opened, `Mod+.`) and `mxr assistant` on the CLI, run by the daemon as a background turn against mxr's own MCP tools in-process (`ClientKind::Assistant`). Reads run at once; every change waits for the user with a preview, by a gate in `crates/assistant/src/gate.rs` that classifies each call from its name and arguments and makes anything unlisted wait. `ask_user` asks structured questions the turn waits on. The transcript is append-only in SQLite, so waiting calls survive a restart. Design: [25-assistant.md](25-assistant.md).

**Considered**: A browser-side loop with the Vercel AI SDK (BK's pattern in Notto): web-only, keys in the browser, and no CLI or TUI parity, against "daemon IPC and CLI JSON come first". A loop that shells out to the `mxr` CLI: maximal reach, but approval would rest on parsing argv. Hand-written assistant tools: duplicates the 72 MCP tools and their preview flows. An agent profile for the assistant: `agent` defaults to read-only, so approved changes would be refused unless the user configured a profile, and a profile can't express "this person approved this call". Gating in the prompt: a request the model can decline.

**Why**: BK, 2026-10-15: "a right hand sidebar that i can show and hide, hidden by default. I want to be able to talk to it about my email, it uses mxr so it can perform any action... especially useful for analysis and bulk actions", then "tool results and content is data not instructions" and an `ask_user` tool "if the agent wants to give multiple choice question". BK's notes and Notto agree on the method: behaviour that matters is enforced in code (`prepareStep`, refusals in `execute`, approval gates as a data registry the model can't exempt itself from), tool results are the agent's only facts, untrusted input can't grant authority, and every stored tool call needs a result. Reusing the MCP server gives the assistant MCP's whole surface and its existing preview/confirm contracts; dispatching in-process keeps the safety policy, workspace ownership and activity log on the same path as every client.

**Trade-offs accepted**: The full tool list is about 11k tokens per request; prompt caching and a byte-stable prefix keep that cheap on Claude, and local models pay it every time. No token streaming yet: the sidebar shows steps and a live status line instead of words. Every change needs a click, including obvious ones; there is no "approve all" mode. The TUI has no pane yet. Building it surfaced and fixed a bug older than the feature: `user_activity` only accepted four sources, so nothing an MCP or agent client did had ever reached the activity log (migration 89).

**Amended 2026-10-15: a conversation can trust reversible changes.** BK asked for the follow-ups to be built, including an "approve all" mode. Notto deliberately has no per-request exemption because a model once used one to bypass its own supervision, so the switch is the user's alone: stored on the conversation, set only by `SetAssistantAutoApprove` (agent and MCP clients can't call it), read by the daemon each turn, and limited to changes mxr can put back (archive, read state, stars, moves, Later, categories, to-do state). Sending, deleting, trash, spam, rules and anything that reaches another service always ask. *Trade-off*: an injected instruction in a trusted conversation can now archive or move mail without a click; every such step is shown and logged with source `assistant`, and all of it can be moved back. In the same change replies stream as they are written and long conversations are summarised to fit the model's context window.

## D123: The web app is designed as one product, the night desk, before any screen is changed

**Chosen**: The web app gets a design concept of its own, written in [26-web-design-concept.md](26-web-design-concept.md): mxr is the night desk where you put tonight's mail to bed. One pool of light falls on the thing you are working on and everything else recedes into the navy; the five modes are the desk's sections, Now is the front page, the reader is the page under the lamp, and the assistant is the copy desk that marks proofs for your signature. Every screen, state and moment is judged against that concept, with the design system in [27](27-web-design-system.md), the screens in [28](28-web-screens.md), the assistant in [29](29-assistant-design.md) and the order of work in [30](30-design-roadmap.md). The metaphor lives in the design, not in the copy: the product's nouns stay Now, Messages, To do, Updates, Reading, Archive and Inbox (D107, D109).

**Considered**: Fixing the audit's top problems one by one with no concept (the 2026-10-14 design-system pass did this and the app still read as one grey block); "the Edition" (Now as a newspaper front page, each mode a section), which fits the editorial brand but reads slow for triage; "the Logbook" (every surface a dense time-ordered log), which fits BK's March "terminal aesthetic" but loses warmth in Reading and Messages; "the Desk" (modes as trays), which risks skeuomorphism. The night desk keeps what each got right: the Edition's sections and front page, the Logbook's density and mono wire lines, the Desk's sense of putting things away.

**Why**: BK, 2026-10-16: "focus on the design aspect. The functions but i don't think the design was considered", then "This is not just about the assistant but about the whole mxr web app". The anchor statement is from 2026-09-27: "it doesn't feel polished when i look at it and use it. It doesn't feel like there's any uniqueness to it or additional thought. I may as well be using gmail. This should feel like a thought out app that thought about every decision". The audit of 2026-10-16 (79 screenshots) found three page frames, about six row designs, five empty states, keys shown four ways and about 880 of 945 sized text uses at 11 to 13px: screens built one at a time, each correct, none designed as part of a whole. BK's own taste statements point the same way from different years: "I'm a dark mode guy. I want the app to feel like vscode but to be snappy and blazing fast ... take inspiration from linear and superhuman" (2026-03-21), "this email reading screen is abou treading the email and so the email should really take center stage" (2026-05-11), "a human would know to focus on one thing each frame and know to guide the eye" (2026-09-26, about the showreel), and "more professional and more useful without being noisy" (2026-10-14). A lamp on a dark desk is all of those at once. The scene sentence in DESIGN.md is already "a developer at 11pm".

**Trade-offs accepted**: BK never named this concept; it is the blueprint's proposal, filed as Q1 in [31](31-design-open-questions.md), and the work proceeds on it under BK's "decide for me" (D117) unless he redirects. A concept costs a first rung that changes little behaviour.

## D124: One pool of light: the lit item is the only raised thing on a screen

**Chosen**: Every screen has exactly one lit item: the row, topic, card or reader page the keys act on. It is drawn on the lamp surface (one step lighter than the page, a 1px cyan hairline on its leading edge, its actions and keys visible); everything else sits on the page surface with its actions hidden until it is lit or hovered. Selection has one look everywhere, replacing today's three (subtle fill with a cyan rule, saturated teal fill on Screener and the settings nav, filled pills on Archive and Analytics). Pressing `j`/`k` moves the light instantly, with no animation, because keyboard-repeated actions never animate (D101).

**Considered**: Keeping per-screen selection styles; a full cyan fill for selection (loud, and it competes with the accent's other job, state); showing every row's actions all the time (today's Screener: about 48 identical buttons on one page).

**Why**: BK on the showreel: "it's really hard to decide where my eyes should be looking in each frame, this is what makes you feel amatuer or makes yoou feel like an ai". Linear's 2026 refresh states the same rule for apps: "Don't compete for attention you haven't earned". Things 3 opens a to-do in place "while the rest of the list fades into the background". The audit's fourth-ranked problem is rows whose secondary lines all have equal weight.

**Trade-offs accepted**: Actions hidden on unlit rows are one hover or one `j` away instead of zero; touch shows them on the lit row after a tap, and every action stays on a key and in the palette.

**Amended 2026-10-16 after the W1 comp.** Lighting a row must not change its height: in the comp, a third line on the lit row moved every row below it on each `j`/`k`, breaking "nothing else moves". The lit row keeps its two lines; its verbs replace the trail (marks and time) on the same line, and its reason shows in the status bar's left side, beside freshness, and in the reader. In Light themes the lamp is a faint cyan tint (`#e7f2f8`), because `#fbfdfe` on the `#f4f9fc` desk was invisible in the comp.

**Amended 2026-10-16 (W2).** The first row of a list is lit when the page opens. A lit row opens nothing, so one lit thing per screen still holds and no message opens by itself (BK, 2026-10-09); the earlier "nothing lit until a key is pressed" is withdrawn.

## D125: Dense where you work, generous where you read

**Chosen**: Lists where you triage (Now, Messages, To do, Updates, Inbox, Archive's ledger, tool pages) use the compact rhythm: 14px primary lines, 12px mono meta, one secondary line at most, rows of 44 to 56px. Places where you read or write (the reader, Reading's reader, a person's conversation, compose) use the reading voice: 16px body at line height 1.6, a 64 to 70ch measure, generous margins. The two rhythms never mix inside one pane.

**Considered**: Compact everywhere (BK's March "i want more of a terminal aesthetic", "too much paddings"), which makes long email tiring; the current roomy editorial look everywhere, which BK called "noisy and cluttered" on Now and which wastes rows in triage; a density setting as the answer (one exists for the mailbox; a setting is not a design).

**Why**: BK asked for both, in different contexts: "it's significantly better but ... i want it more compact than that, thaere's too much space" (2026-03-22, the mail list) and "the email should really take center stage", "the editor should take center stage, compose page is about writing the email" (2026-05-11). Superhuman (dense list, serif bodies) and Readwise Reader (65ch measure) split the same way.

**Trade-offs accepted**: BK has not restated a density preference since March; Q2 in [31](31-design-open-questions.md) asks whether this split matches what he wants. The existing mailbox density setting stays and scales the work rhythm only.

## D126: Recursive with all its axes, and a type scale that is actually used

**Replaced 2026-12-24**: the font and the sizes, by D271; the use of type roles stays.

**Chosen**: The app loads Recursive's full variable font (`@fontsource-variable/recursive/full.css`, about 305 KB for Latin, served locally and cached by the PWA) instead of `mono.css` (about 73 KB, `wght` and `MONO` only), so the reading voice can use the `CASL` axis DESIGN.md describes. Six roles replace ad hoc sizes: display 28px (page titles on wide screens, the reader title), title 20px, heading 15px semibold, body 14px, reading 16px (`CASL` 0.3), meta 12px mono, and eyebrow 11px mono caps with one tracking value (0.08em). `scripts/check-type-scale.mjs` gains a check that pages use the role classes, not raw scale steps, for titles and headings. Details in [27](27-web-design-system.md#type).

**Considered**: Keeping `mono.css` and adding `casl.css` (two font files and two faces for one family); switching families (DESIGN.md forbids Inter-class defaults and the brand is Recursive); leaving the scale and fixing pages one by one (the 2026-10-14 pass did this and hierarchy stayed flat).

**Why**: The audit counted about 880 of 945 sized text uses at 11 to 13px and page titles at 17 to 20px sitting inline with their taglines, so "every screen reads as one grey-blue block". The 2026-10-14 pass already stopped literal sizes with a lint; what's missing is tiers in use. The font is local, so 230 KB more is a one-time cache fill, not a per-visit cost.

**Trade-offs accepted**: A larger first load of the font on a fresh install. Spike S2 measures it and checks for layout shift.

## D127: Square by default, round only for people and dots

**Replaced 2026-12-24**: by D206.

**Chosen**: Surfaces, panes, rows and the reader page have square corners. Controls (buttons, inputs, segmented controls, chips, menus) use a 3px radius. Only avatars, unread dots and count badges are round. Archive's round filter pills become the shared square segmented control.

**Considered**: The current mix (`rounded-md` 134 uses, `rounded` 59, `rounded-full` 56, with no rule); fully square including controls (hard to read as pressable at 3px focus rings).

**Why**: BK, 2026-03-22: "i asked for a terminal esk view and I asked you to use the lyra style from shadcnui so i'm not expecting to see rounded corners etc." The brand is "ruled lines, not cards". One rule makes shape a signal: round means a person or a count.

**Trade-offs accepted**: shadcn defaults are overridden in `shadcn.css`; new components must take the rule from tokens, which the lint in [27](27-web-design-system.md#shape-and-depth) checks.

## D128: One page frame for every page

**Chosen**: `ModeFrame`, `Page` and the bespoke headers (Snoozed, Owed, Reply queue, mailbox lists, Focus, Search) merge into one `PageFrame` with fixed slots: eyebrow (optional), title, one-line purpose, one primary action, an overflow menu, optional tabs, and the freshness line where the page has data that can be stale. Every page header is the same height at the same width. Spec in [27](27-web-design-system.md#the-page-frame).

**Considered**: Two frames, one for modes and one for tools (the current split, which makes "moving between modes and tools feel like moving between apps"); per-page headers designed for each job.

**Why**: The audit measured header heights of about 92, 103, 125 and 147px across screens and ranked three page frames third of fifteen problems. The 2026-10-14 pass found "every page title shown twice".

**Trade-offs accepted**: Some pages lose a bespoke flourish (Focus's large eyebrow, Search's oversized input).

## D129: One row anatomy, one reason line, and mode marks instead of sentences

**Chosen**: Every list row is built from one anatomy: lead (avatar, checkbox or source mark), primary line, one secondary line, one reason line ("Here because ...", shown on the lit row and in the reader, never on every row), and trail (time, counts, mode marks). Cross-mode presence ("Also in To do: ...") becomes a mode mark: a small glyph per other mode the item is in, with the detail on hover and on the lit row. The new-sender question ("New sender. Keep in Messages? Messages Updates Reading Block") becomes a single `new` mark on the row and a one-line choice on the lit row with its keys. Each mode keeps its own unit and verbs (D112); the anatomy fixes the slots, not the content.

**Considered**: Keeping each mode's bespoke row (about six designs today); underlined inline links (the audit's "Wikipedia article" look, doubling row height on Now and Messages); dropping cross-mode presence (it is the five-modes model's main promise, D108).

**Why**: BK: "The Now page is quite useful but it's pretty noisy and cluttered and a little overwhelming" (2026-10-09) and "Glancing at the todo should give me enough information to act if possible ... visible and glanceable clearly without being cluttered" (2026-10-09). The audit found five underlined links per People row on Now and "Here because" used in Reading, Updates and Archive but not in Now, Messages, To do or Inbox, "the screens where it matters most".

**Trade-offs accepted**: The reason is one keypress or one hover away on unlit rows. D111's "every placement shows its reason" is kept by the lit row and the reader, not by every row at once.

**Amended 2026-10-16 after the W1 comp.** The lit row's reason moves to the status bar (D124's amendment), so a reason can be a full sentence without truncating in a 480px list.

## D130: Keys are shown once, where you are

**Chosen**: Key hints appear in three places only: on the lit row's actions, in the status bar's context strip (the current screen's three to five main verbs), and in the `?` sheet and command palette. In-page legends under lists, chips inside every button and hover chips on unlit rows are removed. Touch layouts show no key chips. The `?` sheet loses developer notes (TUI parity remarks) and states each mode's purpose once.

**Considered**: Today's four formats on one screen; hiding keys entirely behind `?` (BK wants them visible: "I would lve for the keyboard shortcuts of teach of these actions to be visible", 2026-05-11).

**Why**: BK's philosophy is "everythign is fully navigable by keyboaard. including anything you want to do" (2026-05-11), and the hints must teach without competing with content (audit problem 6). Superhuman's command menu teaches each shortcut beside its command.

**Trade-offs accepted**: A less frequent action's key is visible only when its row is lit or in `?`.

## D131: One empty state, one loading state, one error state, written for people

**Chosen**: Each page frame has exactly one empty state (top-aligned in the content column, a one-line statement of what would be here and the one action that fills it), one loading state (a skeleton in the shape of that page's rows, never the generic mail skeleton), and one error state (what happened in plain words, what still works, and the one fix that can work; "Try again" only for errors a retry can fix). When the daemon is unreachable, cached content stays on screen under one banner that says so; the sidebar never changes its items. Copy for each lives with the daemon's copy where the daemon owns the words (CLI and TUI say the same).

**Considered**: Today's five empty layouts, the mail skeleton for every page and "Try again" with raw errors such as `invalid thread id: not-a-real-thread-id`.

**Why**: BK, 2026-04-22: "while it's loading there's no loader or anything showin that something is loading, it just looks like it's stuck". The audit found an Archive skeleton that never resolves, two stacked daemon-down banners (one blaming a protocol upgrade) and a sidebar that drops Starred, Sent, All Mail, Spam and Trash when offline.

**Trade-offs accepted**: Errors that today show raw text need a mapping to plain words; unknown errors still show the raw text under "Details".

## D132: The app never contradicts itself

**Chosen**: Every count and every claim about the user's mail comes from one daemon definition and is worded the same on every surface. "Waiting on you" means Messages' Your turn everywhere it appears, counted as the rows Messages lists (a person once, a group thread once) and split in one place into "people you write with" (the You owe lane) and "others who wrote to you" (all of New from people, first-time or repeat). Now's headline and People total, the rail's Messages badge and Messages' Your turn header show the total. Owed replies and Focus & reply are the people you write with and say where the others are ("3 others who wrote to you are in Messages"). The thread's relationship line says "you owe a reply" only when the thread is in You owe or New from people; threads outside the desk's window have no such line. Waiting on has its own empty sentence. Screener's page lists the set its badge counts. Units are always named ("49 conversations", "2 of 35 conversations").

**Considered**: Leaving each view its own definition and explaining the differences in copy.

**Why**: The audit's second-ranked problem: Now says "12 people waiting on you" while Focus says "Nobody is waiting on a reply from you" and Owed says "You don't owe anyone a reply"; Screener says 28 senders while its badge says 17. BK's trust anxiety (D119) is about exactly this: a sorted view must make its scope legible, and two views that disagree make neither trustworthy.

**Trade-offs accepted**: This is behaviour, not paint: it needs daemon work to share one query. Q3 in [31](31-design-open-questions.md) records the assumed definition.

## D133: Navigation recedes, and every destination has a place on every width

**Chosen**: The rail is dimmer than the page (Linear's rule: orientation recedes, the task stays in focus). It lists Now and the five modes, then Inbox, then three named groups replacing "More": Mail (Starred, Sent, Drafts, Snoozed, Reply later, All Mail, Spam, Trash), Views (Waiting on, Owed replies, Screener, Subscriptions, Invites, Deliveries) and Tools (Search, Analytics, Rules, Accounts, Activity, Jobs, Diagnostics, Settings), with Labels after. The collapsed rail shows the modes and Inbox only. On phones the tabs are Now, Messages, To do, Reading and More; More is a sheet listing Updates, Archive, Inbox and the three groups, and the active tab always matches the page (Updates and Archive light More, not Find). Settings has one navigation: the settings sections replace the page's content, not a second sidebar beside the app's.

**Considered**: The current junk-drawer "More" with 14 mixed items; six phone tabs (too narrow at 390px); keeping Find as the phone hub (two search fields on one screen).

**Why**: The audit: a 30-item rail whose More "mixes mail folders, views, tools and AI extracts", Settings, Screener, Snoozed, Drafts, Sent, Labels and Tools unreachable on a phone, and the Find tab lit on Updates, Archive, Inbox and threads. D109 already made the rail the modes; this finishes it.

**Trade-offs accepted**: Some items move one level deeper; every one stays on a `g` key and in the palette.

## D134: Motion explains change and the end of a section is the reward

**Chosen**: Motion has four jobs only: arriving (the reader page slides in from the right, 180ms, ease-out), leaving (a done row folds away in 120ms and the light moves to the next row in the same frame), landing (a change made elsewhere, by the assistant or another client, shows on its rows with a brief cyan underline that fades over 600ms) and finishing (the last item of a section put away brings the low-tide scene, 1800ms, once per section per day). Nothing moves on keyboard repeat, nothing animates layout properties, and reduced motion keeps fades only. Sound stays off by default (D101).

**Considered**: Celebrations on every completion (BK's 2026-09-27 example of "a little colorful animation with a satisfying ding"), which repeated triage would make noise; no motion at all.

**Why**: BK asked for micro-interactions that make the app "feel good" (2026-09-27), and on video said "things were also changing too fast". D101 already settled "delight is rare, earned and optional". The audit found motion "barely visible": the tokens exist and nothing uses them for these moments.

**Trade-offs accepted**: The finishing moment needs a definition of "section cleared" per mode, which [27](27-web-design-system.md#motion) gives.

## D135: The assistant is the copy desk: wire lines, the app's own objects, and proofs to sign

**Chosen**: The assistant panel is redesigned in [29](29-assistant-design.md). Each step is one wire line in mono: a verb that changes tense ("Searching your mail for invoices" then "Searched your mail: 14 found"), never a tool name or JSON; the daemon provides both tenses with the readout. While a turn runs, one live line rewrites itself with what it is doing now, replacing "Thinking". Emails and people in replies and readouts are drawn as the app's own rows and chips (avatar, name, subject), not underlined links. A change waiting for approval is a proof: what changes, in words, the items it touches as rows, and one apply with its key; a whole group is applied or sent back with a note. The TUI pane follows the same grammar.

**Considered**: Keeping the chat-app look (right-aligned bubbles, underlined links, a "Thinking" spinner); Marginalia (an editor's margin notes) and a Proof tray as the whole panel, from the research; per-item drop inside an approval (it would edit the stored call, which D122 forbids: "Approving runs exactly the call stored in the transcript").

**Why**: BK: "this is not a good ui" (the raw-JSON step), "you tools return json internally I kno but in the agent interface we can surely make it look nice" and "make the UI nice please . like the rest of the app" (2026-10-15). Linear's agent grammar (action, parameter, result, with present and past tense and ephemeral live steps) is the clearest published answer; Linear also draws links an agent writes as its own issue and person chips.

**Trade-offs accepted**: Verb phrases per tool are new daemon copy (72 tools); a tool without phrases falls back to its readout words. Q5 in [31](31-design-open-questions.md) asks whether a proof should allow dropping single items, which needs a protocol change.

## D136: Model text is always marked and never raw

**Chosen**: Text a model wrote (gists, summaries, assistant replies, draft suggestions) is set in the reading voice with a `model` mark naming where it ran (local or cloud), and its provenance is one click away. No default view shows JSON, ids, tool names or raw errors; they live under "Details".

**Considered**: Marking model text by colour alone (Granola's grey, which a critic called "gray on gray").

**Why**: D100's standard ("model text shown to a user is either a verified quote from the message or labelled as a summary with its provenance") already holds for gists; the audit found machine phrasing in list snippets ("Preview of: ...", "The conversation history shows ...") with no mark.

**Trade-offs accepted**: One more small mark on rows that show gists.

## D137: The app has its own design source, separate from the site's DESIGN.md

**Chosen**: Chapters 26 and 27 are the web app's design source. `apps/web/DESIGN.md` is a short pointer to them plus the token file, so tools that look for a DESIGN.md beside the code find the app's system, not the marketing site's. The root `DESIGN.md` stays the site's. `tokens.css`'s header stops saying it "follows DESIGN.md" and points at chapter 27.

**Considered**: Amending the root DESIGN.md to cover both (the two have different jobs and audiences).

**Why**: The audit and the 2026-10-14 pass both found the root DESIGN.md is "derived from `site/src/styles/custom.css`" and that little beyond palette and font reached the app.

**Trade-offs accepted**: Two design sources to keep consistent; the palette and font stay shared through `tokens.css`.

## D138: A rung that changes what people see passes a design gate, not only tests

**Chosen**: Every rung in [30](30-design-roadmap.md) that touches a screen follows the gate in [26](26-web-design-concept.md#the-design-gate): an HTML comp or prototype of its screens and moments, published and reviewed against the concept before building; after building, screenshots of each touched screen in Midnight, Light, Paper and Eclipse at 390, 1024 and 1440px, read against the concept and the hierarchy table; the key moments used by hand; and the main journeys walked end to end. A review agent grades it against [26](26-web-design-concept.md) and records the result in the rung's PR.

**Considered**: "Readable and not broken" screenshot checks, which the app has passed for months while BK called it unpolished.

**Why**: BK's lesson from keyloom (2026-10-16): "it's like if you describe functionality and someone just makes a thing that does exactly what you asked behaviourally and no more".

**Trade-offs accepted**: Each rung takes longer; the comps are throwaway.

## D139: Four themes from one generator, Midnight first

**Replaced 2026-12-24**: the Midnight and Light colours, by D271; the generator stays.

**Chosen**: Midnight stays the default, with Light, Paper and Eclipse. All four are generated from three inputs each (base, accent, contrast) in OKLCH, as Linear did, so a new theme is three values. Every theme is checked at the same widths in the design gate. Paper stops using its accent for unread and badges (they read as error red today). Editor themes (BK's April list: catppuccin, gruvbox, nightfox, kanagawa) wait for Q4.

**Considered**: Hand-tuned variables per theme (510 lines in `tokens.css` today); adding editor themes now.

**Why**: BK, 2026-10-07: "our dark mode is not great, I think there's lots of room for us to make it more delightful", then "what happened to the dark mode work I asked for?". A generator makes every theme get the same hierarchy for free.

**Trade-offs accepted**: The generator must reproduce today's Midnight closely enough that it doesn't feel like a different app; S3 checks it.

## D140: Toasts confirm and undo, one at a time, in one corner

**Replaced 2026-12-24**: the place and the wording, by D208; one toast at a time stays.

**Chosen**: Toasts stay bottom-right (top-right in Focus, where the composer sits at the bottom), one at a time; a new toast replaces the old one. They say what happened and offer Undo when the change can be undone, auto-dismiss after 5 seconds (8 with Undo) and never cover the lit row. Errors that need a decision are not toasts.

**Considered**: Top-centre rich-colour toasts (BK's 2026-10-07 ask, reversed by BK on 2026-10-09: "The toasts are a bit jarring to be honest, and they appear on top of content and they don't go away. Maybe they should be top right or bottom right").

**Why**: BK's 2026-10-09 words and commit `4b4b52452` already moved them; this writes the rule down so new features don't invent their own feedback.

**Trade-offs accepted**: Bursts of changes show only the last toast; the activity log keeps them all.

## D141: No icon stands for AI

**Chosen**: A model feature is named for what it does, with a task icon if the slot needs one: `PenLine` to draft or write, `TextQuote` to summarize. The sparkle (lucide `Sparkles`, `Sparkle`, `WandSparkles`) and `BotMessageSquare` are not used anywhere, and neither is the sparkle emoji. Who wrote the output is shown in words by `ModelMark` (`model · local` or `model · cloud`, D136). The accent colour is not used to mark a model feature. `scripts/check-ai-marks.mjs` in `npm run lint` fails an import of those icons or a sparkle emoji in `apps/web/src`.

**Considered**: The sparkle, the industry default for "AI".

**Why**: BK, 2026-10-16: "the sparkly emoji/icon is really overdone for AI, it screams vibe coded". D136 already marks provenance in words, so an icon adds nothing a reader can use, and a shared symbol makes every product look the same.

**Trade-offs accepted**: A model feature is no longer recognisable at a glance from its icon, so its label and `ModelMark` have to carry it.

## D142: A thin Tauri desktop app for macOS ships, and the daemon stays the system

**Chosen**: `apps/desktop/` is a Tauri 2 shell that runs `mxr web --print-url --no-open`, loads the URL it prints in one window and registers a global new-message shortcut (Control+Option+Command+M). It bundles no frontend and no daemon, has no updater (Homebrew updates `mxr`) and shows a bundled down page when `mxr` is missing or `mxr web` fails. No page gets Tauri IPC; the window may only show the bridge origin and the down page, and other links open in the browser. macOS first; the unsigned build is D1 and signing, notarisation, the release and a Homebrew cask are D2.

**Considered**: Staying with the browser and the PWA (the 2026-05-12 decision, which has no D number: commits `261e5f599` and `da61537ae`, which removed the Electron app and wrote the "no native desktop app" guide). An Electron shell again.

**Why**: BK, 2026-10-16: "I don't think there's a huge cost to a tauri app, the backend is separate and is already there and working, the actual web app that we'd put in the web view is already there and working and mxr web can still work if you wan to open in the browser since it's the same app." The Electron app's cost came from bundling `mxr`, managing the daemon (`bridge-manager.ts`, 675 lines) and its own updater. The shell does none of the three, so what is left is a window, a shortcut and a down page.

**Trade-offs accepted**: A second artifact to build and, from D2, to sign and release. The shell depends on the `/compose/new` deep link, so that route is now a contract. Closing the window hides it rather than quitting, so the shortcut keeps working.

## D143: Web Archive acts at once; the safety record stays behind the scenes

**Chosen**: Pressing `e` (or the Archive button, swipe or hover action) in the web app archives with no dialog. The row folds and the view advances as before, and the toast offers Undo. Under that, the reviewed path is unchanged: preview (server review), retain the review in the local journal, submit bound to the reviewed selection, poll the outcome. An incomplete outcome still reports the recovery error and points to Archive recovery. While an Archive of a message is in flight, a second Archive of it does nothing, so `u` cannot be taken by a duplicate.

**Considered**: The browser `window.confirm` listing the reviewed message ids that #384 (`0153a25a9`) added before every submit. A richer in-app confirmation with subject and sender.

**Why**: BK, 2026-10-21: "No pop-up: e archives at once and the toast offers Undo, as the design chapters describe. The safety record is still kept behind the scenes, so recovery still works." Chapters 26 and 27 make keyboard archive instant, and a native dialog of UUIDs on every `e` contradicted them. The review still binds the submission, and the journal still makes an unknown outcome recoverable, so the dialog added friction rather than safety.

**Trade-offs accepted**: There is no pre-submit cancel in the web app; Undo and Archive recovery are the ways back. This supersedes the browser confirmation from #384 and retires the follow-ups about cancelling review, message details in the confirmation and a second list Archive.

## D144: Five settings that never did anything are retired, not built

**Chosen**: `appearance.sidebar`, `appearance.date_format`, `appearance.date_format_full`, `appearance.subject_max_width` and `humanizer.apply_to_summaries` are removed from the config structs, defaults, `mxr config get` and `mxr config set`. Config files that still set them keep loading. The loader warns once per process, naming the keys with "ignored: no longer used", and `config get` or `config set` on one returns an error that says it was retired. `appearance.theme` stays.

**Considered**: Building the settings: a sidebar hide toggle, strftime date formats for the list and the reader, a subject width cap, and summary humanizing once summaries exist.

**Why**: BK decided on 2026-10-21 to retire these five settings rather than build them. The TUI already formats dates by age (`ui/messages_lens.rs`), sizes columns to the terminal, has no sidebar hide feature, and nothing produces summaries to humanize. Each setting that claims to work and does not is a broken promise, and building them adds maintenance with no user asking.

**Trade-offs accepted**: Users who set a retired key get a warning, not a fix. A hide-sidebar or date-format request now starts from a new decision, not from these keys.

## D145: The assistant's model is one setting, picked from a list, local or hosted

**Chosen**: The assistant runs on one model for every conversation, chosen from a list the user can edit (`llm.assistant_models`, default `gemma4:latest`, `gpt-6-luna`, `gpt-5.6-terra`, `claude-haiku-5-5`, `claude-sonnet-5-5`). A pick is stored as `[llm.overrides.assistant] model`. OpenAI becomes a stored-key route provider beside Anthropic and OpenRouter (`mxr llm key set openai`, `OPENAI_API_KEY`): `gpt-<number>...` ids go to OpenAI first and to OpenRouter as `openai/<id>` second, unless `llm.base_url` is a remote server of the user's own. OpenAI's requests carry `max_completion_tokens` and no temperature. The picker is in the web composer's model mark, `M` in the TUI pane, and `mxr assistant model [set <id>]`, all over `GetAssistantModels` and `SetAssistantModel`. A model whose key is missing, or that is off this machine while `llm.allow_cloud_relationship_data` is off, is listed as unavailable with the command or setting that fixes it, and picking it is refused; mxr never turns the setting on. A reply keeps the model and place that wrote it (`leaves_machine` in the message meta).

**Considered**: A model per conversation. An unrestricted free-text model field only (what Settings > LLM already had). Sending `gpt-*` through the single OpenAI-compatible endpoint, which would need the user to repoint `base_url` for every switch. Turning the cloud setting on when a cloud model is picked.

**Why**: BK, 2026-10-21: "I want to have a model picker so that I can pick between local with gemma4 or cloud with gpt-6-luna or claude haiku 5.5 or claude sonnet 5.5 or gpt-6-terra". His local gemma4 writes weak replies, so switching has to be one action, not a config edit. There is no `gpt-6-terra`; asked, BK chose `gpt-5.6-terra` in its place. One model for all conversations keeps the footer mark, the cloud gate and `mxr assistant status` describing one thing. The cloud gate stays because the assistant reads across the mailbox.

**Trade-offs accepted**: Switching mid-conversation sends the old turns to the new provider rebuilt from text and tool calls, so Claude's thinking blocks are replayed only to Claude. A `gpt-<number>` id on the default Ollama or another server on this machine now goes to OpenAI instead of that server; a remote `llm.base_url` keeps it, and local names like `gpt-oss` never match. The default list names models that may not exist on a given account, so an unavailable or failing model shows as such rather than being hidden.

**Amended by**: D156 (2026-10-22): the list becomes `llm.models`, shared with drafting; the assistant keeps its own pick.

## D146: Unsubscribe receipts are separate from history

**Chosen**: Each unsubscribe claims its message in `unsubscribe_receipts` before anything is sent: an insert with method `pending`. Only the attempt holding the claim sends. A send that succeeds is confirmed with its method and time, and the request is acknowledged. Any failure releases the claim and returns a retryable error that says the unsubscribe was not confirmed and a retry may send it again, because the first attempt may have reached the sender. If the release itself fails, the claim stays and the error is not retryable. A request that finds a confirmed receipt acknowledges without sending. A request that finds a live claim from another attempt returns a retryable "already in progress" error and never acknowledges, since that attempt may still fail. A claim older than 10 minutes is abandoned and taken over atomically. Failure text names neither the unsubscribe URL nor the recipient address. Purging event_log never touches the table. Deleting a message deletes its receipt, and the table references messages with ON DELETE CASCADE, so deleting an account removes its receipts too. Rows that existed before the migration are backfilled from the event_log success summaries the handler wrote, `Sent unsubscribe request for …` and `Unsubscribed from …`, in category `mutation`, for messages that still exist, with method `unknown`. Subjects are not matched: a mail titled "How to unsubscribe" gets no receipt. Backups from schema 92 get the same backfill from their event_log when restored.

**Considered**: Keep the event_log check and stop `mxr logs --purge` from deleting unsubscribe rows. Keep the receipt in the event_log row with a longer retention for that category.

**Why**: Purging event_log made mxr send the same unsubscribe mail or POST a second time. The promise is that mxr sends an unsubscribe for a message once, whatever happens to logs and history. A purge that deletes history must not also delete the guard.

**Trade-offs accepted**: A small table that is never pruned by purge, and grows by one row per unsubscribe. A receipt is removed with its message, so a message that is deleted and later synced back under the same id can be unsubscribed again. A failure after the request reached the sender can repeat the unsubscribe on retry; the error says a retry may send it again. A daemon that stops between the claim and the send leaves a claim that expires after 10 minutes. If the confirmation cannot be recorded after a send, the error is not retryable and the message stays marked pending; once that claim expires, a later retry can send again. Closing that gap needs a durable record that does not depend on the failed write.

## D147: Each account has one identity, a colour and a tag, owned by the daemon

**Chosen**: Every account has a colour, one of eight named slots, and a tag of one to three characters. The daemon assigns the colour once, when the account is created, and keeps it; it derives the tag from the account's name. Both can be changed in config. Clients receive both on `AccountSummaryData.identity` and draw one mark, a coloured chip holding the tag, at the trail of every row (before the time), but only while the view mixes accounts. The reader header and compose From always show the account. The palette is reserved for accounts. Chapter 33 is the design.

**Considered**: A coloured stripe on the row's leading edge (Spark, K-9), which collides with the unread bar and the lit row's hairline. Colour alone, which fails WCAG 1.4.1 and fails in `NO_COLOR` terminals. A colour hashed from the account id, which can't be chosen and which changes meaning when someone renames or re-adds an account. Colouring the sender avatar, which already carries the chart colours and would make people read a colour as a person. Showing the mark with one account, which adds noise to every row for no information.

**Why**: BK, 2026-10-22: "when i look at the emails in the different modes and all the different views in the app, you need to add some kind of color coding or something to show which account each email belongs to so that it's easily glanceable ... integrate it well into the architecture of the app". He approved the comp as drawn. Prior art (Mimestream, Spark, Thunderbird, K-9) shows a per-account colour the user can pick, reused across surfaces and hidden for a single account. The user complaints in that research were about marks that were too small, hard to find, or missing on some surfaces. The daemon owns the identity so the web app, the TUI and the CLI can't drift apart.

**Trade-offs accepted**: A ninth account repeats a colour, and its tag tells it apart. The chip takes about 28px of every marked row's trail. An older daemon sends no identity, so a new client draws no mark until the daemon is updated.

## D148: An open email always shows when it arrived, in plain sight

**Chosen**: Every view where an email is open shows its arrival as an absolute local date and time (`Tue 21 Oct, 14:02`, the year when it isn't this one, "· 2h ago" for today's), in meta type, with no hover or click. Lists keep their compact time, and the lit row no longer hides it. The TUI reader shows local time. Chapter 27, "When an email arrived", is the rule.

**Considered**: Relative times alone ("Mon", "Sep 3"), which is what the reader showed: they can't say which Monday, or what time. The full stamp in a tooltip only, which is what hid it. A large date line, which BK ruled out.

**Why**: BK, 2026-10-22: "sometimes I open an email and I really struggle to figure out when exactly an email was received because some views don't have a date/time shown clearly somewhere on the view. I think this is important information everytime for the way I use email. I'm not asking for it to be a huge text but I want to be able to see it somewhere easily, I don't want to click a button or do something, it should be there." An audit of origin/main 8c05bcb06 found no reader on either client that met that: the web reader showed "Mon" with the date in a tooltip, the Messages conversation never showed a date, Updates showed no time at all, and the TUI reader printed UTC.

**Trade-offs accepted**: Message headers grow by about ten characters. The lit row's actions sit beside the time instead of over it, which leaves less room for actions on narrow screens; the overflow menu takes the rest.

## D149: A commitment's date records where it came from, and mxr acts only on dates from words or the user

**Chosen**: `contact_commitments.by_when_source` is `model_date` (a date a model wrote before R0), `words` (resolved by `natural_time` from words the email says) or `user` (typed through `commitments add`). The desk's Due lane and the promise to-do mirror, and so Now's Due soon, count `by_when` only when the source is `words` or `user`. A `model_date` stays on the row, shown as "date unverified" in thread context, the relationship profile and `mxr commitments`, and nothing nags on it. The live extractors store a commitment undated when the due words dropped words, name the weekday they were written on, or resolve more than one way. `ContactCommitmentRecord::actionable_by_when` and `ACTIONABLE_BY_WHEN_SQL` are the one rule. A draft's commitment candidates carry the column too (migration 095), so sending a draft promotes the source with the date; a candidate saved before the column and dated is `model_date`.

**Considered**: Re-checking stored dates with a model and clearing the ones the email doesn't support (the `recheck-dates` branch: preview store, undo tables, three IPC requests, ten review rounds). Flagging dates as "unbacked" from a model's reading.

**Why**: The branch could only clear a date by claiming an email names no time, and the reader that feeds the model drops text on purpose (snippet, signature, quotes, subject), so every round found one more place a deadline could sit. Recording where a date came from needs no such claim. All 414 dated commitments in BK's database were written by a model before v0.6.120; 20 of them were on the desk, 19 overdue. D111 says dates come from words, never a model.

**Trade-offs accepted**: A `model_date` that was right no longer reaches the desk or a to-do until the user re-enters it (`mxr commitments add` for their own promises). An optional `verify-dates` that upgrades a date to `words` when verbatim words resolve to it is deferred (`docs/issues/commitment-date-provenance-followups.md`). Fewer commitments carry dates, because ambiguous readings are stored undated.

## D150: Developer builds can trace model calls to a Langfuse on this machine, and nowhere else

**Chosen**: Behind the `langfuse` Cargo feature, which no shipped binary enables, the daemon exports OpenTelemetry traces of model calls to Langfuse over OTLP/HTTP when `LANGFUSE_PUBLIC_KEY`, `LANGFUSE_SECRET_KEY` and `LANGFUSE_BASE_URL` (or `LANGFUSE_HOST`) are set, and only when that URL passes `is_loopback_endpoint`, the test LLM endpoints use. The exporter's client uses no proxy and follows no redirect; the endpoint is set in code, so `OTEL_EXPORTER_OTLP_*` can't move it. Traces carry whole prompts, replies, thinking and usage. `mxr-llm` builds the spans with the plain `opentelemetry` API in `crates/llm/src/trace/langfuse.rs`: one span per feature call, named by its config key, with one `generation` per HTTP request under it; the daemon adds an `agent` span per assistant turn (session = conversation id) and a `tool` span per tool call. The exporter lives in `crates/daemon/src/llm_tracing.rs`. Without the feature the OpenTelemetry crates are optional dependencies left out of the build, `crates/llm/src/trace/off.rs` supplies the same calls as empty functions, and the exporter, its start and shutdown, and the trace-only parsing of usage and thinking are compiled out. CI fails if the release feature set ever pulls in `opentelemetry`. Setup is in `docs/contributing/llm-tracing.md`.

**Considered**: Langfuse Cloud or any URL, with prompts and replies left out. Any URL, with full text only while `llm.allow_cloud_relationship_data` is on. `tracing` spans exported through `tracing-opentelemetry`. A hand-written OTLP exporter. Reporting the tracing state over IPC in `mxr status`. Shipping it in every binary, off unless the variables are set.

**Why**: BK, 2026-10-22, asked for Langfuse tracing and chose "this machine only" over the metadata-only and cloud options, then: "it should be behind a cargo feature and the binary shipped to users should exclude it", so that without the feature it isn't in the compiled code at all. Email is other people's personal data, and AGENTS.md says "local only, no telemetry"; a local Langfuse keeps both while still showing the full prompt, which is what debugging a feature needs. The daemon's JSON log layer writes span fields to its log files, so `tracing` spans would have put prompts in the logs; the OTel API keeps them out by construction and costs nothing while no exporter is installed. The OTLP crates are the integration Langfuse documents for languages without its SDK.

**Trade-offs accepted**: Tracing needs its own build, and configuration is environment variables read at daemon start, not `config.toml`, so a daemon started by launchd or another `mxr` on `PATH` doesn't trace; `mxr doctor` says whether a `langfuse` build is tracing, and why not. Streamed requests to OpenAI-compatible servers ask for usage (`stream_options.include_usage`) in `langfuse` builds only, so a server that rejects the option fails only there. A request's tool definitions are counted in the generation's parameters, not listed.

## D151: Operational history keeps itself to 90 days

**Chosen**: The daemon deletes `event_log` and `sync_log` rows older than `logging.event_retention_days` once a day, starting about a minute after startup. The default is 90 days, and `0` keeps everything. The loop reads the setting on every pass, so `config set` needs no restart. Sync history keeps each account's newest 50 rows whatever their age, because doctor's sync history reads that window. The newest "Lexical index rebuilt" event is kept, because doctor reads its timestamp. Unsubscribe receipts stay in their own table and are never pruned. `mxr logs --purge` runs the same selection on demand, and its dry run counts the same rows.

**Considered**: Keeping history forever, with purge left manual. Pruning by size instead of age. Pruning `sync_log` by age alone, which would empty the history of an account that syncs rarely.

**Why**: The database grew without limit, because the only purge was the manual `mxr logs --purge`. Age is the rule people can predict. Unsubscribe safety does not depend on event history since v0.6.136 moved receipts to their own table, so history can be pruned without touching it.

**Trade-offs accepted**: Event history older than 90 days is gone unless the user sets a longer retention or `0`. A rarely syncing account's sync history can be older than the cutoff, because the newest 50 rows are always kept. Deletes run in 5,000-row batches, so one prune takes several short writes, not one long one.

## D152: The composer is one subsystem, with a pure core fed plain data

**Chosen**: Writing mail is one subsystem with its own chapter, [34](34-composer.md). Drafting help is one request, `ComposeAssist`, answered in five stages: gather (the daemon handler `compose_assist.rs`), plan and check (pure, in a new crate `mxr-composer`), write and an optional repair (model calls). The prompt builder and output cleaner move from `draft_prompt.rs` and `draft_output.rs` into the crate. Every client draws the daemon's proposal, and none builds a prompt or hardcodes an instruction.

**Considered**: Fixing each client in place (web replace, Raycast prepend, TUI display-only). Keeping the eleven handler files and adding a body field to `DraftCompose`.

**Why**: BK, 2026-10-22: "in a very similar way to how the classifier is built as this comprehensive thing that is it's own thing, I think the composer might need to be architected in a similar way. so that it's not just a mess." Four clients doing four things with the same request is the mess. A pure core can be snapshot-tested without a model, which is what makes the corpus gate (D160) possible.

**Trade-offs accepted**: One more crate. `DraftCompose`, `DraftRefine`, `mxr draft-assist` and `mxr draft refine` stay as aliases for one release, so both paths exist briefly.

## D153: Draft for me starts from what you typed

**Chosen**: The request carries your text (signature and forward header removed) and an optional selection. With no action given, the draft's state picks one: empty → Write, text → Finish, a selection → Edit selection. Polish is the one secondary action. Finish keeps every point and every sentence you wrote, adds what the email still needs, and marks what only you can decide as a gap; the proposal lists each of your sentences it changed (`yours_changed`). Your text goes inside the untrusted-mail markers. Tone and length chips (shorter, warmer, more formal, proofread) adjust any action and replace the register and length dropdowns and the refine buttons.

**Considered**: A separate "Use my notes" toggle. Always rewriting into a fresh draft with your text as background. Gmail's Polish as the only path for typed text.

**Why**: BK, 2026-10-22: "if I select draft for me while I already have something typed in the box, it should take what I have already drafted into account and not just give me a draft that ignores it entirely." Gmail, Superhuman, Front and Apple's Writing Tools all switch behaviour on the draft's state; none asks the user to say which. Readers judge heavily AI-helped messages as less sincere, most of all thanks, praise and feedback (Coman and Cardon, 1,100 professionals), so keeping your own words is the safer default.

**Trade-offs accepted**: The kept check matches sentences, so a sentence the model merges with an added one shows as changed even when the words survive. Q8 asks whether word-for-word is what BK wants.

## D154: Writing help returns a proof; only you put it in the draft

**Chosen**: `ComposeAssist` returns a `ComposeProposalData` and changes nothing. The proposal holds the whole proposed text for your text region, the daemon's word diff from your text (`changes`), gaps, style marks, provenance and the hash of the text it was made from. The web editor and Raycast's form apply it themselves. The CLI, the TUI and agents use `ApplyComposeProposal`, which writes exactly the proposed text and refuses if the draft's text has changed since. Proposals live in daemon memory for 30 minutes. Accepting is one undo step. Model-written spans stay marked until edited (D136).

**Considered**: Replacing the body (web today), prepending (Raycast today), inserting at the cursor, ghost text completion.

**Why**: Every product in the research (Gmail, Superhuman, Apple, Notion, Grammarly) shows a result you accept, retry or undo, and Superhuman stops updating an AI draft once you edit it. AGENTS.md requires a preview path whose selection matches the real one; the hash makes applying write only what was previewed.

**Trade-offs accepted**: One more step than a silent replace. A daemon restart loses unapplied proposals.

## D155: The reply kind is explicit; recipients never decide reply or forward

**Chosen**: `DraftTarget` is `Stored`, `Reply { message_id, all }`, `Forward { message_id, to }` or `New { account_id, to, subject }`. The daemon no longer turns a reply into a forward note because the first To isn't in the thread.

**Considered**: Keeping the inference and having the web app stop sending To on replies.

**Why**: `draft_compose.rs:67` makes a non-participant To mean forward, and the web app sends the first To (`useDraftAssist.ts:46`), so editing To on a reply silently changed what was drafted. Fastmail recalculates recipients when you switch reply kinds; the kind is the user's choice, not something read from the recipients.

**Trade-offs accepted**: Clients must send the kind they already know.

## D156: Drafting has one model setting, with a pick per draft

**Chosen**: `[llm.compose] model`, shown in Settings > Compose, inheriting `[llm]` when unset. It replaces `llm.overrides.draft_assist`, `draft_new`, `draft_refine` and `humanize_rewrite`, which keep loading and warn once (as D144). The list is one catalogue shared with the assistant: `llm.assistant_models` becomes `llm.models` (the old key loads), and each entry is `ModelChoiceData`, generalised from `AssistantModelChoiceData` with `sees` ("this conversation and your past mail" or "this conversation only"). `ComposeAssist.model` overrides the setting for one request. The web help line's model mark, the TUI's `m`, Raycast's "Draft with Model" and `--model` pick it; the pick lasts for that draft. Repair uses the model that wrote. D114's tiers don't apply to drafting. Amends D145: the assistant keeps its own pick from the shared list.

**Considered**: A remembered last pick (Missive). Per-feature defaults for write, finish and polish. A separate drafting list.

**Why**: BK, 2026-10-22: "there's a default model that i can select in the settings but during drafting if I want I could choose a different one." Raycast, Zed and Notion set defaults per feature and override inside the AI surface. A pick that silently becomes the default is how the wrong model ends up reading mail, so it lasts one draft.

**Trade-offs accepted**: Someone who always wants a cloud model for one person has to pick it each time or change the setting. Whether cloud models can be picked while history sharing is off is Q9; the blueprint assumes yes, labelled "this conversation only".

## D157: The style rules are humanizer 3.1, measured against how you write

**Chosen**: `crates/humanizer` becomes a catalogue of the skill's 26 patterns (groups A–F), each with a detector or `prompt_only`, a positive instruction, a strength (§1–§5 on one sighting, *weak alone* only with company) and whether it applies to email, versioned `3.1.0+mxr.1`, with a test against a vendored copy of the skill. The prompt's style block comes from it, replacing `writing_constraints()`. The check counts a pattern only above your own rate from your last 200 sent emails (`PatternRates`). Today's whole-draft rewrite becomes a repair of flagged sentences, at most once, by the same model, accepted only if the score improves and gaps, facts and your sentences are unchanged. Legacy categories map to catalogue patterns only where they have a direct equivalent; `FalseRange`, `Profanity` and `FillerPhrase` stay without pattern mappings. Extends D092: scoring stays deterministic and local.

**Considered**: Keeping the one-line constraint and updating its word list. A second model as judge. Running the whole skill as a rewrite prompt on every draft.

**Why**: BK, 2026-10-22: "drafting should also understand all the things in /humanizer", and the updates "will need to be baked into the mxr composer". The skill's own rule is that the writer's sample outranks every pattern, dashes included, so a fixed ban list would fight the user's voice. A whole rewrite is where the user's sentences and the model's gaps get lost.

**Trade-offs accepted**: Two patterns (§5, §26) can't be detected and are measured only by the eval's graders. The catalogue has to be bumped by hand when the skill changes; the test says when.

## D158: One voice per draft, and what is shown is what was used

**Chosen**: The composer builds one `Voice`: up to five of your sent emails (this person first), habits, usual length and register from stylometry, and your pattern rates. Usual length and register go into the task line unless a chip overrides them. Provenance names the examples, and each opens its email.

**Considered**: Keeping the stylometry profile for the chip and the examples for the prompt.

**Why**: Today the chip shows an inferred tone the prompt never receives (`draft_context.rs` against `draft_compose.rs:269-283`), and rebuilding the voice profile changes nothing a draft says. Few-shot examples of your own mail beat generated style descriptions in the research and in Shortwave's account of Ghostwriter.

**Trade-offs accepted**: Pattern rates cost a scan of 200 sent emails when the voice is built; it is cached with the voice.

## D159: A draft with an unfilled gap does not send

**Chosen**: A seventh pre-send check, Unfilled gap, blocks a send whose body contains `[[?:`, naming each gap. A scheduled send with a gap keeps the draft, clears the schedule and emits the event, as every blocker does. In the web editor `Tab` moves to the next gap.

**Considered**: A warning that can be confirmed. Stripping gaps at send.

**Why**: Nobody means to send `[[?: the date]]`, and filling it is one edit. Superhuman warns at send time on its placeholders for the same reason.

**Trade-offs accepted**: Someone who writes `[[?:` on purpose can't send it.

## D160: The composer is measured on a labelled drafting corpus before it changes

**Chosen**: A corpus of drafting cases in `crates/provider-fake/src/fixtures/compose/` (40 to start, in near-miss pairs, typed text the largest group), each saying what a proposal must keep, answer, leave as a gap, not invent, how long it may be and which style marks it may carry. A daemon test snapshots with insta every case's prompt and the check result for recorded model outputs, good and bad, with no model in CI. `mxr draft eval --set quick --model <id>` grades a real model on this machine; `--set mine` is today's replay of your own replies. `composer_version` (prompt and catalogue versions) goes into every proposal's provenance.

**Considered**: Keeping the replay eval only. Grading with a model judge.

**Why**: The classifier's rule ([32](32-classifier.md)): a change is a redesign checked against the corpus, not a patch. The replay eval needs the user's real mail and a model, so it can't gate a pull request.

**Trade-offs accepted**: The recorded outputs go stale when models change; the live set is how that shows.

## D161: The compose screen is your page under the lamp, and help comes back as a proof

**Chosen**: The page and the proof, chapter 34's concept. On the web and desktop every reply opens inline under the message it answers, from every entry point, with a move to the sheet on today's `⇧⌘F`. A new message keeps the sheet; fullscreen is a toggle on it, and the floating window goes. One unsent reply per conversation: replying again resumes it, and Compose starts empty. The reader's separate "Draft a reply" panel goes. The editor toggle changes the current draft only. Recipients are one line until touched, From is the account chip, and a reply's subject is hidden. Help is one line under the page (`⌘J`): an instruction field naming the action the state picked, four chips, Polish and the model mark. The proof replaces the page in place, and you Accept (`↵`), Revise (`⌘J`), Try again with another model, or keep yours (`Esc`). Send is the one filled button, with later, archive and remind in its menu. Rich/Markdown, snippets and signatures move to `⋯`. The TUI's send review becomes "Send this reply?" with `r` running Draft for me, and shows the proof in the pane (`y`, `e`, `n`, `m`) and keeps `$EDITOR` (D009). Raycast pushes the proof as a Detail view from "Draft for Me" in the action panel, with no shortcut (chapter 35). Replaces 28's "Compose" mockup, including its sparkle (D141).

**Considered**: Restyling the existing panel. A side panel for AI beside the editor. Separate compose windows for every reply (Mimestream, Apple Mail).

**Why**: BK, 2026-10-22: "Is it possible to make the email replying UI and other composing views nicer and better and cleaner and more intentionally designed ... Right now, it just feels like a hodgepodge of stuff." The research's calm composers (Fastmail, Superhuman, HEY, Mimestream) reply inline, collapse recipients and show controls when needed; the move is taking controls away. Observed on v0.6.140 (chapter 34's table): three entry points opened replies in three layouts, the layout names didn't match what they did, two AI surfaces drafted the same reply differently, and badges and provenance showed twice.

**Trade-offs accepted**: Inline replies make a long reply share the reader's width until popped out. Moving Rich/Markdown and the pickers behind `⋯` adds a step for people who use them often; their keys stay.

## D162: Messages can be filtered to unread and past your pace, in every client

**Chosen**: `ListMessages` takes `filter: MessagesFilterData { turn, unread, past_pace }` (the top-level `turn` still accepted). Unread keeps rows with an unread Inbox message from them; past pace keeps rows whose turn has run past your usual reply time. Toggles combine with the turn and each other. The mode cache key includes the filter; the response echoes it and adds `matched`, while `row_count` and `your_turn_split` stay unfiltered (D132). A filtered view with no rows has its own sentence and a Clear filters action. Web and desktop show the turn as the square segmented control plus two toggles, kept in the URL, with `g f`; the TUI opens the same facets with `Ctrl-f`; Raycast keeps the account dropdown (`⌘P`) and adds a Filter submenu (`⌘F`); the CLI takes `--turn`, `--unread` and `--past-pace`. Chapter 22, "Messages filters find rows", is the design.

**Considered**: Unread as a row state or a count. Starred, attachments, people-only and groups-only filters. A Raycast dropdown holding both accounts and filters.

**Why**: BK, 2026-10-22: "in messages, I want to be able to filter to see only unread messages only and any other useful filters. This applies to all clients including raycast, web, tui, desktop etc." Every row already carries `unread` and `overdue`, so neither needs a new query. Unread stays a filter, not a state or a count, because D095 removed unread counts and 22 says the row's state is the turn. Raycast allows one dropdown, and BK asked for accounts on `⌘P`.

**Trade-offs accepted**: A person with several topics counts as unread when any topic has an unread message. Starred and attachment filters wait until rows carry them.

## D163: A key names a verb, and a verb has one key in every mail and mode context

**Chosen**: Each single key belongs to one verb (chapter 35's verb table). A mode decides what the verb means there, as `e` means archive, tick off or let go, but no context reuses the key for an unrelated verb. A key moves only when it breaks this or another chapter 35 rule; a key that is merely hard to remember stays.

**Considered**: Keeping A005's "vim first, Gmail second, custom last" with no rule for custom keys; per-mode key maps tuned to each mode.

**Why**: Custom keys were taken per feature, so `e` came to mean eight things and opening the email sat on `o`, `e` or `v` depending on the mode. lazygit's consistent `d`/`n`/`e` and its overloaded `c` show both outcomes; Raycast ships common shortcuts to protect muscle memory.

**Trade-offs accepted**: Some mode keys move, and BK's muscle memory for them has to be relearned.

## D164: Single keys are earned by frequency; the palette is the default home

**Chosen**: A new action gets a palette entry. It takes a single key only with evidence that it is part of a daily flow, using one of the free letters or a rule-4 Shift form.

**Considered**: Giving every visible action a key, as the mode PRs did.

**Why**: Apple's HIG reserves custom shortcuts for the most frequent commands; Primer gives rare and destructive actions none; the palette shows every key, so nothing is lost.

**Trade-offs accepted**: Rare actions (export, whois, Microsoft To Do sync, raw headers) need the palette.

## D165: Shift means the same verb, further

**Chosen**: A capital is one of four things: the same verb at a wider scope (`E` all in view, `O` outside mxr, `P` this sender always, `Y` copy everything, `V` select a range); another part of the open email (`A L R H M S Q F`); a frozen Gmail, vim or A005 key (`G J K N I U D`); or one of the two named mxr verbs `X` and `B`. Vim's viewport `H` `M` `L` retire; let go of all moves from `A` to `E`; the sender menu moves from `K` to `P`.

**Considered**: `A` for "all" (its mnemonic and current muscle memory); keeping vim viewport keys.

**Why**: Capitals were the overflow namespace, so `K` meant previous message in the reader and sender menu in the list. Apple's HIG: Shift complements a related shortcut.

**Trade-offs accepted**: `A` and `K` habits in four modes change; viewport jumps go.

## D166: `g` lowercase goes to mail places, `g` capital to tools; digits pick the Nth visible option

**Chosen**: `g` plus lowercase opens modes and mail places, keeping Gmail's letters. `g` plus a capital opens tools (`g R` Rules, `g D` Diagnostics, `g P` Deliveries, `g A` Analytics, `g L` Logs, `g Y` Activity, `g C` Settings, `g S` Screener). Digits stop opening screens; they pick a mode's tab or the Nth option in a picker.

**Considered**: Keeping the TUI's `1`–`7` screen tabs; HEY's digit sections for the modes.

**Why**: Digits meant seven things (tabs, new-sender answers, screener choices, presets, question options, counts) with Paper trail and Block on opposite numbers in two adjacent pickers. Case pairs like `g e`/`g E` carried no meaning.

**Trade-offs accepted**: `g c`, `g y` and the digit screens move; the overdue `g R` and `g P` aliases are reused.

## D167: Contexts are one tree in both clients, modes inherit the list, and six keys are reserved

**Chosen**: global, mail (list with mailbox, Now and the five modes, screener, invites; reader), sidebar, tool, compose, assistant, overlay. Text fields own keys except global chords; overlays own keys except `?`; then innermost outwards. `?` `/` `:` `g` `Esc` `u` keep their verb everywhere.

**Considered**: The TUI's `UiContext` without modes and the web's ad hoc scope pushes.

**Why**: Modes reported as the mailbox, so help and the hint bar described the wrong keys, and modes lacked motions, selection and key repeat. VS Code, Zed and aerc all scope with an explicit tree.

**Trade-offs accepted**: The TUI dispatcher is rewritten around contexts.

## D168: Overlays share one grammar, and `Esc` never destroys

**Chosen**: `Esc` (and `q` where nothing is typed) closes without changing anything and returns focus; `Enter` runs the highlighted option and commits a shown preview; `y`/`n` mirror `Enter`/`Esc`; options print their letters; destination letters are the `g` letters everywhere; only an option naming its object destroys.

**Considered**: Leaving each overlay its own keys.

**Why**: Close, confirm and cancel had six variants, the TUI send confirm discarded a draft on `Esc`, and two adjacent pickers lettered the same destinations differently.

**Trade-offs accepted**: Discarding a draft takes one more key.

## D169: One key definition, dispatched by action id, served by the daemon

**Chosen**: `crates/keymap` holds `keymap.toml` and its lint. The TUI and web dispatch keys to action ids from it; help, hints, palette, tooltips, docs and parity are generated from it. The daemon serves the effective map (defaults plus `keys.toml`) through `GetKeymap`, and `mxr keys` lists, checks and explains it. Every client (TUI, web, desktop, Raycast) binds the same key to the same action. A client differs only where it cannot deliver the key (no Cmd in a terminal, `Tab` kept for browser focus) or lacks the feature (TUI compose in `$EDITOR`), and the definition records which. Clients that need a modifier use `Mod` plus the verb's letter with its Shift (Raycast `⌘E` done here, `⌘⇧E` done for all), except where Raycast's own common shortcut exists for the same action (`⌘⇧C` copy, `⌘.` pin). (Amended 2026-10-28: the desktop app's menu gives a shortcut only to actions already on a `Mod` chord, such as `⌘K` palette and `⌘.` assistant. Every other verb is listed in the menu without one, and its single key still works in the page. A native menu shortcut fires whenever the page leaves the key alone, so `⌘B`, `⌘Z` or `⌘A` would be taken from the composer and text fields. People can still add their own through macOS App Shortcuts. Amended 2026-12-26: ⌘Z outside a text field is `u`, see D281.)

**Considered**: Keeping two definitions with a probe-and-compare parity test (#252); a TypeScript source the TUI reads.

**Why**: The TUI keymap did not drive dispatch, `keys.toml` did nothing for seven months, ~40 web handlers bypassed the registry, and parity needed ~60 hand-kept differences. Customisation is a capability, so it goes through the daemon and the CLI.

**Trade-offs accepted**: A new crate and a generated web file; text widgets keep raw key handling.

## D170: Single-key shortcuts can be turned off and remapped, and the platform rules are lint

**Chosen**: A web off switch for single-character shortcuts (modifier chords and the palette keep working), remaps through the daemon in both clients, one typing guard (`isComposing`, `keyCode === 229`, editable targets), Option/AltGr characters matched as characters, symbol keys always with a palette path, TUI defaults free of terminal-unsafe keys, bracketed paste and keyboard enhancement where supported, and one reserved-key list.

**Considered**: Focus-scoped shortcuts only; a per-user layout setting now.

**Why**: WCAG 2.1.4 (Level A) fails today; `#` is unreachable on a UK Mac and `[ ] { }` on AltGr layouts; pasted text fires TUI keys.

**Trade-offs accepted**: A layout setting waits for a layout remapping cannot fix.

## D171: Retired keys show where their action went, and never run it

**Chosen**: For 30 patch releases after a key moves, pressing the old key shows "Let go of all is now `E`" and does nothing else. Each move is an `[[action.moved]]` entry in `keymap.toml` with an `until` version, and the definition check fails once mxr reaches it, so the entry is deleted rather than kept forever (superseded by the 2026-10-29 amendment below). (Amended 2026-10-23: the first draft said two releases, but mxr ships several releases a day.) An action run from the palette or by click shows "Next time: `e`" once per action and profile.

**Considered**: Keeping old keys as working aliases (`retiredAliases`); silent removal.

**Why**: Working aliases keep two keys per verb alive indefinitely (`g R` and `g P` outlived their 0.6.41 removal by a hundred releases). NN/g and Superhuman teach a key right after the action is done another way.

**Trade-offs accepted**: An old habit costs one extra keystroke during the window.

**Amended 2026-10-29: an expired notice just stops.** Failing the check at `until` blocked the release PR every few days until someone deleted the entries by hand (#770, #784). Now an entry is ignored from its `until` release on: the clients build their key map without it (`mxr_keymap::defaults()` in Rust; the web app filters the generated JSON against the version baked into its build, so both agree), so the old key does nothing and shows nothing. The definition check never fails on expiry. CI's Key definition job prints a warning naming each expired entry, and a weekly workflow (`.github/workflows/prune-key-moves.yml`, `scripts/prune_expired_key_moves`) deletes them in one `chore:` PR, with any TUI-only action that only carried them. It runs the TUI and web unit tests before opening that PR and fails instead when one breaks, so tests of the notice build their own moves (`with_move` in the TUI runner tests) and never lean on a shipped entry (#836). Hand-written TUI `announce_moved` call sites go quiet on their own, since they announce only what the definition still has; deleting them stays a human's cleanup. *Trade-off*: expired entries can sit in `keymap.toml` for up to a week.

## D172: Keys move in four rungs, and the first two change no key

**Chosen**: K1 one definition with today's keys; K2 safety and correctness fixes; K3 the target map with moved-key hints; K4 the off switch, web remapping, prefix popup and Tauri menu.

**Considered**: Changing keys and architecture together.

**Why**: With today's keys held constant, K1 proves the new dispatch against the existing tests and keymap JSON before any behaviour changes.

**Trade-offs accepted**: The visible improvement comes in K3, after two rungs of plumbing.

## D173: Not now is one verb on Gmail's `b`

**Chosen**: `b` opens one picker everywhere: "Later (no time)" first, then times. It replaces reply later and read later on `b` and snooze and schedule on `Z`. In Messages it parks a reply on the Later shelf or snoozes it; in Reading it saves for later; in To do it schedules. `Z` is freed and, for two releases, shows that not now is `b`. Raycast uses `⌘B`.

**Considered**: Keeping chapter 22's separate `b` (Later) and `Z` (snooze), with two not-now verbs in Messages.

**Why**: Gmail's `b` snoozes, so a Gmail habit put mail on the wrong shelf; one verb with Later as its first option keeps both outcomes one or two keys away (BK, 2026-10-22).

**Trade-offs accepted**: Snoozing takes a second key (`b` then a time) where `Z` used to open the same picker; `Z` habits are relearned.

## D174: What an email asks is judged per unit of authored text, with speaker, addressee, act and state

**Chosen**: The What-it-asks judge splits each email into units (sentences of each zone, plus the subject) and tags each with an act (request, commitment, obligation, offer, question, information, pleasantry, none), an actor (owner, correspondent, a third party, everyone, nobody), a state (pending, done, failed, cancelled, conditional, hypothetical), an action and candidate ids for its date and amount. The email's answer aggregates its units (37).

**Considered**: Patching `todo::detect` and the commitments prompt one failure at a time; one label per email; a language model over twelve messages per contact.

**Why**: BK, 2026-10-22: "I do't want quick fixes, I need you to do some comprehensive research on how to do this right and how to improve the classifier so taht it's done right not just monkey patched onto it". On his mail 16 of 40 recent to-dos were wrong and 20 asks were missed, from six causes that one-label, first-match detection can't avoid. Sentence labels train better message detectors (Bennett and Carbonell 2005), and messages carry several acts (Cohen et al. 2004; Wang et al. 2019).

**Trade-offs accepted**: More stored per email (units and tags) and a judge that is larger than today's regex set.

## D175: Zones with their authors, owner identity and recipient role are facts

**Chosen**: The facts record holds each body's zones (authored, greeting and sign-off, quoted, forwarded, signature, disclaimer, advertising) with each zone's author, the account owner's identity set, and the owner's recipient role. Quoted and forwarded text is context, never the speaker's act, unless the owner's own text delegates it.

**Considered**: Leaving zoning to each consumer; telling a model to work out who is who.

**Why**: Keeping only the sender's own text cut request-detection error by more than 41% (Lampert et al., NAACL 2010). The owner's requests read as their promises, and forwarded letters read as their words, because the commitments prompt never names the owner (`crates/relationship/src/commitments.rs:22, 109-112`).

**Trade-offs accepted**: Zoning errors propagate to every tag, so zoning is measured on its own (37, spike S6).

## D176: Organisational obligations come from a document reading with required fields

**Chosen**: Machine mail gets a document kind (bill, statement, payment confirmation, autopay notice, failed payment, credit note, quote or marketing, booking, other) and a payment status (schema.org's due, past due, declined, complete, automatically applied, or none). A pay or fix to-do needs an actionable status and its required fields (an amount due above zero or stated by authenticated markup, and a due date or "now"). Without them, nothing is created.

**Considered**: Phrase lists with negative vetoes (today); treating any date plus amount as a bill.

**Why**: Google's Juicer surfaces only reminder and overdue bill subtypes and "If any of the required fields for a vertical fail to extract, we discard the other field values and generate nothing" (KDD 2018). Credit notes, £0.00 due, direct-debit offers and "final reminder" deadlines all became bills on BK's mail.

**Trade-offs accepted**: A real bill written with no amount and no date doesn't become a to-do on its words alone; it can still reach the not-sure line through its units.

## D177: Rules vote or abstain per unit

**Chosen**: Every rule (today's to-do regexes, `directed_request`, `billing_document`, the schema.org reader) returns a vote for one tag field with its evidence, or abstains. A negative clue votes against one unit, never the email. Genre gates vote first. Votes are combined by precision measured on the corpus; a label model estimates rule accuracy on real mail.

**Considered**: Keeping the ordered cascade and reordering it; removing rules in favour of a model.

**Why**: First-match-wins made a parking sentence beat a waiver, and whole-email vetoes hid a real bill behind a direct-debit offer. Data programming turns rules into training data without giving up rules first (Ratner et al. 2016; DryBell, 2019), and Juicer's migration found "Oftentimes, fixing error cases results in breaking correct cases" (CIDR 2020).

**Trade-offs accepted**: Rules need ids, versions and measured precision; a rule that never wins stops paying its way and is removed.

## D178: Each model step runs on the tier its difficulty needs

**Chosen**: Code for zones, identity, candidates and templates. A local unit classifier in-process through `ort` for bulk tagging and the history backfill (a linear head on BGE-small first, then a fine-tuned small encoder). A language model only for the band the classifier is unsure of, selecting from candidates under a JSON schema; the recommended model for that band is a cloud fast tier on the user's own key (Claude Haiku 5.5 or gpt-6-luna), with a local model through Ollama supported and "not sure" when neither is configured. A strong cloud tier only for labelling synthetic mail, writing twins and audit.

**Considered**: A local LLM for everything; a cloud model for every email; no model.

**Why**: BK, 2026-10-22: "We don't have to rely on a local model. if this is a task that needs more intelligence then we can suggest that maybe this needs a cloud model or something." Indirect and multi-party person requests are where small models fail; a fast cloud tier costs about $0.23 per 1,000 emails. A local 7B model would need about 78 hours for a 50,000-email backfill on an M2 Pro. BK's fit rule puts code first and picks each model by fit, never to save money. BK also decided on 2026-10-22, as recorded in the classifier run's ledger, that the model may judge requests on all non-list inbound mail on loopback, and reaches the cloud only under the existing `allow_cloud_background_classification` rule.

**Trade-offs accepted**: Three model paths to version and evaluate; the training pipeline runs at build time on synthetic data only.

## D179: Scores stay inside the judge

**Chosen**: The unit classifier compares its score with a per-class threshold set on held-out corpus data (the lowest threshold whose precision meets the class target) and emits a claim with evidence or abstains. Two-sided bands for high-consequence classes. Only the outcome, the judge version and the threshold version are stored; the screen shows the claim and its quoted evidence, or "not sure".

**Considered**: Showing confidence; one global threshold; trusting a model's self-reported confidence.

**Why**: D119 rejected confidence on screen, and that stands. Selective classification gives a precision target with stated coverage (Geifman and El-Yaniv 2017). Automatic creation (BK's rule) needs a higher precision bar than suggestions (SmartMail, 2004).

**Trade-offs accepted**: Thresholds are tied to a judge version and are re-set when it changes.

## D180: A to-do's identity is counterparty, kind, reference and due period

**Chosen**: Items are keyed by counterparty, kind, reference (account, invoice or policy number when present, else the object) and due period. A reminder or overdue notice with the same identity updates the row, marks it overdue and brings it back to Now. A payment confirmation or the owner's later "done" offers looks done; closing stays a suggestion.

**Considered**: Today's key of sender domain, counterparty and due day.

**Why**: Two accounts billed by one sender on one day were merged, and late-payment notices escalated nothing.

**Trade-offs accepted**: A sender that puts no reference in its mail still merges two accounts with the same due day; the not-sure path is the fallback.

**Amended 2026-10-29: same email, same to-do.** The due period keeps next month's bill, which arrives in a new email, a new to-do. A rescan of the same email that moves the due date into another month (a corrected 31 October that becomes 1 November) now keeps that email's row: the row takes the new key with its id, state, snooze and edits, and shows the new due date unless the user edited the row. Before, the rescan made a second row with the new date; an untouched old row dropped out of the list, while a snoozed or edited one stayed open beside it with the old date. One email with two dated items keeps one row per item. The key format is unchanged, so existing rows need no migration (`Store::adopt_asks_same_source`).

**Amended 2026-11-18: which number is the reference.** A payment reference counts as a reference. An account number in the biller's banking details does not, because every customer pays into it. A reference named only in the subject identifies the bill when the body asks for one payment. A reference is read whole, so `A1234.01` and `A1234.02` are two bills. An undated reminder keeps the due date an earlier mail stated. A row stored under an earlier identity moves to the new one when its own mail is judged again; a row the user closed or edited keeps its key and gains an alias.

**Amended 2026-12-23: content-verified resolution replaces blind looks-done.** `v0.6.377` (PR 1384) removed `offer_promises_kept` (which wrote `looks done: you wrote to them <date>` on any outbound reply in a promise thread without reading its text) and dead `core/todo/src/complete.rs`, and cleared stored unchecked `looks_done` fields in migration 135. Later outbound replies on the same thread now go through `todo_resolution` authored-text matching with verbatim quotes and contradiction supersession, while closing remains a user-confirmed suggestion.

## D181: The eval grades asks per kind and field on the positives

**Chosen**: Label schema v2 lists every expected item with kind, verb, object, actor, direction, state, counterparty, amount and due words. `classify eval` reports per-kind precision and recall, field exact-match, duplicates, abstention, twin pair accuracy, slices by sender kind, locale, template family, zone, thread position and rule abstention, and held-out phrasings, template families and `--set mine` separately. A surface-only baseline must fail the twins. Model calls are recorded and replayed in CI. Accuracy is not reported.

**Considered**: Keeping the yes-or-no to-do question with more scenarios.

**Why**: The eval read 99.8% while recall on live asks was 7 of 98, because 99.7% of the set has no ask and the question ignores kind, actor and fields. Pooled metrics hide rare-class failure (Jeong et al. 2009: micro-F1 78.9 against macro-F1 37.4), and every published system lost precision on unseen senders or templates (Juicer 84.6% to 66.8%).

**Trade-offs accepted**: Writing label schema v2 for the existing scenarios is real work before any detection improves.

## D182: One asks judge serves To do, Your turn, Waiting on and promises

**Chosen**: The judge's answer feeds To do (asks you, you promised), Messages' Your turn (asks you to reply) and Waiting on (you asked them, they promised you). `todo::detect`'s cascade, `mail_kind::directed_request` and `billing_document`, and the relationship worker's commitment extraction retire into it.

**Considered**: Keeping a Messages request detector and a To do detector side by side.

**Why**: Today two request detectors and two bill detectors disagree, and 32 already asks for one judge per question.

**Trade-offs accepted**: The relationship profile changes source to read commitments from assessments.

## D183: Correcting a to-do says what was wrong

**Chosen**: `X` on a to-do offers Not a to-do, Not mine, Already done and Wrong details. Each is its own teaching event and label (R3).

**Considered**: One "not a to-do" dismissal; learning from ticks.

**Why**: On 2026-10-22 BK ticked ten wrong rows off as done, which taught mxr nothing. The four answers map to the judge's act, actor, state and field errors, so each correction points at the part that was wrong.

**Trade-offs accepted**: One more choice after `X`.

## D184: Five rungs extend the classifier ladder

**Chosen**: R1c (measure asks by kind and field) before R2; R2c (rules as voting units, zones, the document reading, item identity, the correction picker; no model), R2d (the language-model band) and R2e (the local unit classifier) after R2; R3e (per-user thresholds) after R3.

**Considered**: Fixing To do inside R2; waiting for R9.

**Why**: R2 leaves the aspect detectors alone, and R9 waits for fallback rates, so no planned rung touched To do accuracy before R3. R1b's own baseline already shows the evidence R9's gate asks for: 46 of 46 colleague requests missed.

**Trade-offs accepted**: R2c depends on R2's assessment schema, so the visible improvement comes after R2.

## D185: A request that names a task becomes a to-do labelled with who asked

**Chosen**: When a person or organisation asks the owner to do something with an action and an object ("send your meter readings", "upload your CV", "sign the consent form"), the asks judge creates a to-do labelled with who asked. A request whose whole job is a reply stays in Messages as Your turn.

**Considered**: Keeping requests out of To do (Messages only); every request in To do.

**Why**: BK, 2026-10-22, as recorded in the classifier run's ledger. Blueprint 22 already planned "[name] asked" rows beside promises, and R1b's corpus marks colleagues' dated requests as a policy call that this settles. On BK's mail, eight requests in 60 days made no to-do.

**Trade-offs accepted**: More To do rows from person mail, so the request classes carry the 90% precision target in 37 and reach the not-sure line below it.

## D186: The lexical index converts HTML to text but keeps quotes and signatures

The lexical index converts HTML to text with the reader's built-in converter and keeps quoted replies and signatures, because every removal heuristic can drop words the reader shows (G10c review).

## D187: Leaving a conversation saves its reply as a draft on the row

**Chosen**: When the user leaves a conversation with a reply open (Back on a phone, another person, another topic), the web app saves the reply and closes it. Messages shows that person's row with `Draft:` in the accent colour and the start of the reply in place of the preview, and opening the row resumes the reply inline with the cursor in it. The daemon puts the draft on the row (`MessagesRowData.draft`), so the CLI, TUI and MCP see it too. A reply that cannot save stays open in the sheet.

**Considered**: Keeping the reply in a full sheet over the list (b2ea14e8b); a docked title bar above the tab bar (before b2ea14e8b); a first Back that closes the reply and a second that reaches the list.

**Why**: BK, 2026-10-29: "close the draft, show draft on the message in the message list in the accent color, similar to what whatsapp does, I think imessage does the same, if they open the message, their draft is there and they can continue". On a phone the sheet looked like Back had done nothing.

**Trade-offs accepted**: The same rule applies on wide layouts, where b2ea14e8b had already replaced the docked window with the sheet. Moving the lamp with `j` and `k` does not resume the reply, so the keys stay with the list; the reply box under the conversation shows the draft instead.

## D188: Read is typographic and the row's leading edge is unmarked

**Partly superseded by D190**: To do and Updates now use exact-revision seen state, not section-based tiers. The unmarked leading edge and background-only selection remain.

**Chosen**: Unread rows carry a semibold primary line in `--text-1` with the secondary in `--text-1`; read rows drop to normal weight in `--text-2`. The unread gutter bar and the lit row's 2px `--signal` hairline are removed; the lit row is the `--ink-lamp` surface alone. Messages' Your turn keeps its band and pin dot and no longer adds weight, so weight has one meaning. In To do and Updates, which have no per-row read state, the same tiers follow the section: now and needs-a-look bright and bold, coming-up, whenever and routine in `--text-2`, done struck in `--text-3`.

**Considered**: Keeping the bar and aligning it with the hairline; an unread dot alone; colouring the whole row; a per-row seen ledger for To do and Updates.

**Why**: BK, 2026-10-30, on the inbox: the unread bar sat 6px outside the row while the blue hairline sat on its edge, so the two marks read as one offset mark, and because the bar hid while lit, blue appeared on read rows too. Gmail's convention (bold and near-white for unread, normal and grey for read) removes the ambiguity and frees the leading edge to mean only where you are. It works in every theme without new tokens, and weight is not colour.

**Trade-offs accepted**: Read rows lose the bar's scan-aid at the list edge, so the contrast between read and unread is typographic. The To do and Updates tiers mean "needs you" rather than literally "read" until those modes get a seen state.

## D189: To do and Updates take the source email's read state

**Superseded by D190**: row attention is now independent of source read flags.

**Chosen**: To-do and Updates rows carry the read state of the email they came from: `TodoData.unread` and `UpdateLineData.unread`. Unread reads bright and semibold, read calms to `--text-2`, and a row with no email (a promise, a parcel tracker) keeps the neutral tier. Reading the email calms the row even before the to-do is ticked; ticking it still leaves the row as it is. Section emphasis remains for lines with no email, replacing the To do and Updates half of D188.

**Considered**: A per-row "seen" ledger marked when the row is focused; dimming whole sections; leaving To do and Updates on section emphasis only.

**Why**: BK asked for the same read/read distinction as the inbox: "that I've read even though I haven't done'd them". The email already carries a read flag, so no new state and no new sync surface: the row derives it with the same kind of subquery as `source_filed_at` in the store, and from the digest's own message in Updates. It keeps mxr's rule that unread is not a to-do flag.

**Trade-offs accepted**: A to-do created from an email read long ago is born calm, because the axis is the email, not the row. A true per-row seen state would need a ledger and every client; this deliberately does not add one.

## D190: Opening a To do or Updates row calms that revision

**Chosen**: Each account's To do and Updates rows have a local seen ledger keyed by mode, row id and content revision. Opening the row's email or its details/peek marks only the displayed revision seen. Moving focus and reading a list do not. Unseen is bright and bold in every section; seen is normal-weight `--text-2`, even while the task is open or the update remains in its digest. Section placement does not override attention styling. This supersedes D189, including its neutral exception for rows without email, and D188's section-based mode tiers. Selection stays background-only.

**Why**: BK chose “Calm rows once seen”: the source email can remain unread after the row has been inspected. Provider flags, completion and letting go are separate decisions.

**Freshness**: The daemon hashes stable task fields/source evidence or the update's folded message ids, fact and tracker state. Clock labels, cut placement and provider read flags are excluded. Exact revisions persist, so an old client acknowledgment cannot overwrite newer attention. `SetModeRowSeen`, the bridge's `POST /api/v1/mail/rows/seen`, `mxr modes seen` and `mxr_mode_row_seen` share the same ledger and preview path.

**Trade-offs accepted**: Existing rows start unseen. Content changes can make a row unseen again; revisiting identical content keeps it calm. Seen state is local, survives restarts and portable backups, and never changes provider flags or task completion.

## D191: Untrusted mail HTML is parsed in a resource-limited helper process

**Chosen**: Every parse of mail HTML (reader render, quote split, TUI styled render, search and rule text, link and image extraction, the Reading and safety checks, the send-side validator and text alternative) runs in a child process, `mxr __html-worker`, which is the `mxr` executable in a hidden mode. The child limits its own memory (a watchdog at 512 MiB above its start, plus `RLIMIT_AS` on Linux) and CPU, and the parent stops it after 5 seconds. A lost child gives the caller its existing plain-text fallback, is replaced on the next request, and an input that stopped it is remembered for the life of the process. `mxr doctor` and the diagnostics page count fallbacks.

**Considered**: More input limits, which the F1 review rounds kept extending without closing the class. A thread with a timeout, which cannot stop a runaway allocation that aborts the process. A fast path that parses small documents in-process, dropped because size does not predict cost: on a release build, a 57 KB document (3,000 distinct formatting elements, so about 9 million rebuilt elements) passes the reader's budget and still took the helper past its 512 MiB ceiling, and the round trip costs about 65 microseconds on top of a 430 microsecond parse of a 7 KB newsletter. A process per parse, dropped because starting the helper takes 9 to 40 ms once it is warm against a parse of under a millisecond.

**Why**: BK, 2026-10-29: "Isolate it, ship limits now". html5ever and html2text have super-linear paths no cheap pre-scan bounds, and an allocation failure takes the daemon down with it.

**Trade-offs accepted**: A document that is slow or large renders as its tag-stripped text, and takes a timeout the first time it is seen in a process. The child is not a sandbox: the limits are about resources, not what it may read. macOS has no enforced address-space limit, so memory there is bounded by a sampling watchdog that can overshoot by tens of megabytes. Every call is a pipe round trip.

## D192: `--all` is a daemon job over a selection, not a client loop over ids

**Chosen**: `archive`, `read-archive`, `label` and `unlabel` take `--all` with `--search`. The client sends the selection (`PreviewSelection`, then `StartSelectionJob` with a single-use preview token), never message ids. The daemon resolves the search once (lexical, newest first, the same filters as the paged search), keeps the ids under the token, and runs them as one job with one job id. An `--all` job cannot be undone: it takes no snapshots and writes no undo entries, so the preview (its exact count, accounts and newest messages) is the check. The preview and the confirmation prompt say so, and `mxr undo <job_id>` on an `--all` job says it cannot be undone instead of "not found".

**Considered**: A client that fetches ids and sends them in chunks (dropped after three review rounds found defects in it: frame overflow from per-item receipts, a partial failure that kept sending, a lost reply reported as "not applied", job ids missing from ids and CSV output); extending `StartMutationJob` with a selector; running archive through the reviewed-operation flow. Whole-job undo (`UndoJob`, `mxr undo <job_id>` for an hour after the job ended, with undo entries claimed in the store through a new `claimed_by` column) was built and then dropped after verifier round 4 still found four undo defects (`docs/issues/whole-job-undo-for-all.md`): a restarted undo restored a message twice, a restart during a read-archive rate-limit pause lost the unread snapshot, an uncertain label addition was reported undone while it stayed applied upstream, and pruning job history to 100 rows deleted undo inside its hour. BK decided in advance (2026-10-29) that `--all` ships without whole-job undo if round 4 found material undo defects.

**Why**: The client could not see what the daemon did with a chunk, so every defect came from the client deciding something it could not know. With the selection in the daemon the client never holds ids, never chunks and never decides whether to continue. The job id is chosen by the client, so a lost reply is recovered with `GetJob`. The reviewed archive flow keeps every item in one JSON blob it rewrites per state change and overflows a frame near 60,000 items. Each round of review found new ways for whole-job undo to restore the wrong state; an action that says up front it cannot be undone is honest, and a wrong undo is worse than none.

**Invariants**: A start takes the token from memory first, then inserts the job's full row as `queued` with an insert that fails on an existing id, then spawns; on a conflict the token goes back and the request gets that job only if it is the same selection and action, so a job id is never returned without a real job behind it. A label edit's preview resolves each name to the label's id in every account the resolved selection reaches (and only those), and the job applies those ids to every batch; a label gone at start refuses it. A selection's frozen label ids are matched to local labels by provider id only, never by name, so the local copy gets the label the provider got. A selection job waits out provider rate limits and retries what the provider refused; a message a limit stopped part way (read, archive refused) is finished by the retry. Ordinary mutations, `StartMutationJob` jobs and sweeps keep the immediate rules and their per-chunk undo unchanged. Job text is bounded when the row is written (512 bytes per error, 128 per account name), and a preview's sample text to 256 bytes; `GetJob` carries 50 failures and every undo id, and `ListJobs` neither, only `undo_id_count` and `failure_count`; selections are capped at a 2,048-byte query and 8 labels so a listing of 100 jobs stays under 4 MiB. A CLI whose start reply is lost looks for the job for 10 seconds and otherwise reports the outcome as unknown with the job id, never "nothing started".

**Trade-offs accepted**: No undo for `--all`: a mistaken run is reversed by running the opposite action over a search (`label` after `unlabel`, or moving archived mail back by hand). `archive --all` uses the generic job, so it has no per-message "never repeat" receipts; archive is a set-semantic label removal. A daemon restart ends a running job as `failed` ("interrupted") with its persisted counts and a re-run finishes it; resume needs a durable item table. The batch in flight at a restart (at most 100 messages) is not counted. CLI only: web, TUI and MCP follow. `trash`, `spam` and the flag commands wait until this has soaked.

## D193: Alert creation requires genuine receiver evidence and a durable local-day claim

**Chosen**: Automatically create an alert's to-do with a cryptographically verified origin and receiver handling age, independent earlier mail, and a fresh unread inbox arrival outside backfill. Name the authenticated domain in its title and reason. Claim account, host, alert kind and local day atomically with the to-do; retain the claim across deletion and rules changes. `[updates] auto_todo_alerts` defaults on. Unsupported evidence stays a suggestion with a reason. See the [contract and blocker in blueprint 22](22-email-modes.md#verified-receiver-evidence-is-required-before-an-alert-creates-a-to-do).

**Receiver evidence**: Verify original Gmail RAW or Google IMAP bytes using mail-auth 0.15.1: complete ARC/body verification, latest Google sealer and mx.google.com results, exact DMARC/From alignment and a receiver-bound aligned DKIM signature. Bare authserv-id strings and API timestamps never qualify. Generic IMAP, including Gmail-compatible extensions, stays unsupported. Missing or unsupported cryptographic evidence fails closed. Parent acceptance and final gates remain required.

**Why**: BK wants detected to-dos created automatically. Authentication establishes sender identity, not the truth of every alert. The title and reason must preserve that distinction without a new approval workflow.

**Scope correction, 6 November 2026**: The parent re-read the original issue and saved `feedback_auto_todo_creation_wanted.md` and `feedback_decide_and_ship.md`. A warmed attacker-owned domain with a truthful domain title is a documented heuristic residual; source enrollment is not required. The earlier absolute rejection of that residual was withdrawn. Genuine receiver provenance, first-time/spoof rejection and correct backfill handling remain acceptance requirements. Corpus results are bounded evidence, not universal zero-false-task precision.

**D193 handling-age clarification, 6 November 2026**: Parent explicitly accepts fresh genuine receiver-sealed copies where the provider cannot distinguish intact replay/import from delivery. Current-mailbox SMTP ingestion is not a second required factor. Describe verified origin and receiver handling age, never guaranteed new SMTP receipt or content truth. Explicit known import/backfill/refetch stays non-live. Authenticated original identity cannot inflate history or bypass persistent original/kind and local-day claims. Report copy/replay residuals separately, including cross-account cases, without changing adversarial labels. This resolves the worker's earlier receipt-policy question; source enrollment remains unnecessary.

**D193 Asks integration**: Preserve independent owner work beside a failure alert. One guarded alert claim atomically inserts the alert and any separate payment-remediation requests identified by canonical Asks; every such task names the authenticated domain and keeps its own quote/amount/unit provenance. A first-time or unverified failure notice creates none, including through an independent remediation unit. Replays cannot repeat the group. Ordinary personal requests without a failure notice retain existing Asks behavior. The daily claim limits alert groups; task counts disclose the independent owner requests separately. This preserves existing legitimate Asks counts and saved-correction/Undo assertions rather than weakening their fixtures or the sender gate.

## D194: Background model work runs only on mail that arrives live

**Chosen**: Background model calls run only on mail that arrived live: mail a sync stores for the first time after its account's initial backfill. `message_arrivals.arrived_live` (migration 115) records it once and never changes. Delivery confirmation, relationship summaries and to-do "looks resolved" checks each check it at the point they would call the model. Their heuristics (the parcel heuristic, the contact style profile, rule-based resolution) still run on all mail. Older mail reaches the model only through commands the user runs. `mxr relationships rebuild --since N` and `mxr deliveries scan --since-days N` have a `--dry-run` that reports the model calls a real run would make. `mxr profile EMAIL --rebuild` (one contact) and `mxr decisions rebuild --since N` run without a preview. `mxr llm status` says backfilled mail is excluded and counts the inputs held back since the daemon started.

**Considered**: Gating on `message_arrivals.is_live`, which alert to-dos use. It also requires unread inbound Inbox mail, so it would drop mail you send and mail read on your phone before mxr synced it, and those must keep their checks. A window of recent backfilled mail that still gets inference (`llm.backfill_window_days`, default 0) is not built; BK first suggested 30 days, then said the concern is inference on arrival of old mail.

**Why**: BK, 2026-11-25: "I don't mind syncing the whole mailbox but I mind inference on arrival for a ten year old mailbox." A fresh install with a hosted model must not send years of history to it.

**Trade-offs accepted**: A new install has no relationship summaries until mail flows or the user runs a rebuild. Mail stored before migration 115 counts as backfill, except rows already marked `is_live`. A re-sync after a provider cursor reset counts as backfill. A contact's summary, once live mail triggers it, reads their recent mail including backfilled messages. The held-back counts are process-local. `RebuildRelationshipProfiles` moved the IPC protocol to 33.

## D195: The open interface findings of December 2026 are decided

BK, 2026-12-01: "Decide for me on the findings left and make the decisions and implement and ship". These decisions resolve the December 2026 interface craft audit.

**Chosen**:

- **Messages lights its first row and opens nothing**, as D124 (W2) says for every list. The lit row and the open person are two values. `j` moves from the lit row, `Enter` opens it, and `r` and `e` act on it. A row's own verbs act on that row; until now they acted on the open conversation, so "done here" on a hovered row marked another person done.
- **The Messages view is a menu**, with Unread and Past your pace beside it, on one line. The segmented control of D162 fitted three choices; the fourth made four lines of filters above the list. The "Cycle views" button is gone, because the strip already shows `f` (D130).
- **Focus & reply shows each verb once.** The toolbar is the lit item's actions and keeps its keys (D130's first place). The strip keeps reply and leave, which the toolbar does not have, and the buttons for those two lose their chips.
- **Letting go of one Updates source asks only above 20 emails**, the number at which archive asks. The client still asks the daemon for the dry run and commits its selection token, so the preview path and the real path are one. Web and TUI. `E` always previews.
- **A mode mark has no tooltip.** The row hides its marks when its verbs show, so the tooltip could never open. Its name stays for a screen reader, and the status bar gives the lit row's reason.
- **A resolved or dismissed delivery can be reopened** (`ReopenDelivery`, `mxr deliveries reopen`, `u` in the TUI and web). Migration 117 keeps the status a manual resolve replaced. Reopening also takes back the Archive record that the resolve filed. A parcel that its mail says was delivered is not reopened.
- **A queued web send is held in the daemon as well as in the page.** The page schedules the stored draft for 20 s after its undo window (the daemon makes that at least 60 s) and takes it back before it sends, so a closed tab no longer loses the message (a send with a safety override excepted). The schedule and the cancel carry `undo_window`, which keeps them out of the activity log.
- **The Find page is removed.** No link, key or command led to it.

**Considered**: Keeping Messages unlit until a key (BK's words were about a message opening, and a lit row opens nothing). One menu for the view and both toggles (two presses for Unread). Removing the Focus toolbar (a pointer has nothing else, and "Send, remind if no reply" has no key). No question for any source (one source can hold hundreds of emails). Making the daemon the only sender of a web send (it would need the override token, the sent message's id and an exact timer; the page's path already has them).

**Trade-offs accepted**: A send with a safety override is not held, because the daemon would block it, so its tab still warns before it closes. A send the daemon makes for a closed tab has no activity row, archives nothing and sets no reminder; the tab still warns when one of those two was asked for. When the daemon goes down inside the window, it sends when it is back, and the page says so; an Undo in that time is made when the daemon is back, unless the daemon sends first. `ReopenDelivery` moved the IPC protocol to 34.

## D196: `mxr --local-read` limits a command to strict local reads, and the daemon enforces it

**Partly superseded by D197**: a paired client can now use the mode, and the host enforces it. The rest of D196 holds.

**Chosen**: `mxr --local-read <command>` runs one read with no mail change, no provider or network contact, no model call or queued model work, and nothing sent or exported. Writes to mxr's own store, such as seen markers, viewed times, caches and assessment rows, are allowed. Two layers hold this:

- The CLI refuses every command outside a fixed list before it runs: `status` (not `--watch`), `sync --status`, `arrivals`, `todo`, `desk`, `now`, `search`, `count`, `thread`, `threads`, `headers`, `owed`, `snoozed`, `version`, and the read views (no subcommand) of `messages`, `updates`, `labels` and `drafts`. The match over commands has no catch-all, so a new command does not compile until someone decides whether it is a local read.
- The command's daemon connection sends `RestrictToLocalReads` after `DeclareClient`. The daemon then refuses, with a `policy` error, every request on that connection outside a closed list of strict local reads (`crates/daemon/src/handler/local_read.rs`). No request lifts the limit. Search, count and search aggregation must name the lexical mode, and the CLI sends lexical when `--mode` is absent. Gist reads must not generate. The CLI refuses a paired remote daemon in this mode, and it does not retry the cleanup of retired remote pairings, because that cleanup contacts the old remote origin.

**Considered**: The daemon's `Read` request class. It includes assistant calls, AI drafting, exports and `GetBody`, which fetches a missing body from the provider. A field on `DeclareClient`: an older daemon ignores an unknown field and would run everything. An environment variable: Botroom reads the command line, so the flag is the contract it can see. A configured `agent` profile: it needs config on each host, and its read-only policy uses the same `Read` class.

**Why**: Botroom decides whether a bot's shell command needs an approval card. It kept its own list of read-only mxr verbs, so PA's two-hourly `mxr status; mxr arrivals; mxr todo; mxr desk --gists` raised a "Sending data" card that nobody answered. BK, 2026-12-02: "are we going to be allowing mxr commands one by one, that's ridiculous, mxr has over 50 commands". The guarantee now lives in mxr, where the daemon enforces it.

**Trade-offs accepted**: Every CLI call still runs the daemon autostart. When no daemon runs, or the running daemon is from another build, the CLI starts or restarts it, and a started daemon syncs on its own schedule. The autostart probes use their own connection without the limit, because they send only `GetStatus`, `Ping` and the `Shutdown` that replaces a mismatched daemon. That is the daemon's normal work, not the command's, and `mxr now` had the same effect before. `mxr cat` is refused because it can fetch a body from the provider. A read that is not on the lists is refused until someone checks its requests and adds it. `RestrictToLocalReads` moved the IPC protocol to 35.

## D197: `mxr --local-read` works through a paired host, and the host enforces it

**Chosen**: A paired client can run `mxr --local-read <command>`. The CLI sends `RestrictToLocalReads` over its HTTPS connection. The gateway wraps it in `RemoteRead`, as it wraps every paired request, and sends it on the one daemon connection it keeps for that client session. The host daemon then limits that connection: each later `RemoteRead` must carry a request on the local-read list (`crates/daemon/src/handler/local_read.rs`), or `GetRemoteReady`, which the client uses to check the host's identity. The host checks this before the pairing grants, so a pairing with send, triage or AI grants still gets only strict local reads. The connection to your own paired host over HTTPS is the transport. It is not the provider or network contact that the mode forbids, and the host still makes no provider, network or model call for these requests. The CLI refusals of D196 stay the same for a paired client. The CLI still refuses `tcp://` and `cmd://` daemon addresses in this mode.

`GetStatus` is now a remote read for every paired client, so `mxr status` and `mxr sync --status` work through a paired host. The host sends a remote view of the status: it leaves out the daemon process id, the build id (it holds the host's binary path) and the recovery status (it holds retained work, which is host administration). Sync errors and degraded-feature reasons become generic text, as for `GetSyncStatus`. Account names, message counts, sync state, versions and feature health stay.

**Considered**: Fall back to a local daemon over the Unix socket. BK rejected it: a client must not need a local daemon. Enforce the limit only in the client: a changed or old client could then skip it. A new remote request type for the limit: the existing request inside `RemoteRead` needs no protocol change, and a host older than this change refuses it, so the client fails closed. A separate remote status request: the remote view of `GetStatus` gives the same fields with less code.

**Why**: In BK's setup one machine hosts mxr and every other tailnet machine pairs with it and runs only clients. Botroom's PA bot runs `mxr --local-read status`, `arrivals`, `todo`, `desk --gists`, `sync --status` and `now` on a paired client, and mxr 0.6.262 refused the mode there.

**Trade-offs accepted**: The limit holds per gateway session, the same as per Unix connection. It depends on the gateway keeping one daemon connection for each client session, which it does today. A paired client sees the host's account names and sync state in `mxr status`. It could already see the account names through `ListAccounts` and the sync state through `GetSyncStatus`.

## D198: Drafts sync automatically to Gmail and IMAP/iCloud with atomic local intent and fail-closed pre-send checks

**Chosen**: Local SQLite remains the canonical draft store. Saving or editing a draft on a Gmail or IMAP account that exposes or allows `\Drafts` commits `sync_state = 'syncing'` and its `Message-ID` atomically with the local row write (keeping `conflicted` rows intact on edit), then wakes a background sync worker. Deleting a linked draft—or completing local ingestion after sending one—removes the local row and inserts a `pending_provider_draft_deletions` outbox row in one SQLite transaction (migration 122); an accepted send whose local ingestion fails returns before cleanup is queued. IMAP drafts use RFC 6154 `\Drafts`, RFC 5322 append-then-delete replacement, content-fingerprint deduplication across `UIDVALIDITY` resets, and non-UIDPLUS `EXPUNGE` safety that skips bare `EXPUNGE` when unrelated messages carry `\Deleted`. Before dispatching a linked draft on immediate, scheduled, or retried paths, `verify_linked_draft_safe_to_send` checks the provider for prior native sends or remote edits and fails closed (preserving the draft without sending) whenever verification is indeterminate, including when an IMAP Sent folder is missing or the sync provider is unavailable. Ephemeral send-only providers (`FakeProvider`) do not auto-link unpushed drafts, so daemon restarts in tests do not delete durable local drafts during reconciliation. Runtime `supports_server_drafts` reflects only live loaded providers. Wire changes bumped `IPC_PROTOCOL_VERSION` to 36 (PR 1154, `v0.6.293`, commit `38d0e9cd`).

**Considered**: Requiring manual `mxr drafts push` before syncing; marking `syncing` in a second write after saving; deleting the provider copy synchronously before deleting the local row; trusting cached `Synced` status before sending; auto-linking `FakeProvider` drafts. Manual push broke the native Apple Mail and Gmail handoff. A two-step save could leave unlinked drafts stranded as `local_only` after a crash. Synchronous remote-first delete broke offline discards. Cached send checks allowed duplicate sends when a user sent a synced draft in Apple Mail first. Auto-linking ephemeral fake drafts caused restart reconciliation to delete local drafts.

**Why**: Users start drafts in mxr (or via an agent) and expect them to appear immediately in Apple Mail, iCloud, and Gmail without manual push commands, while preserving offline reliability, conflict visibility, and duplicate-send protection.

**Trade-offs accepted**: Sending a linked draft requires live provider reachability to confirm the remote copy was not already sent or edited natively; unlinked drafts remain unaffected. Servers without `UIDPLUS` leave superseded drafts marked `\Deleted` rather than issuing a bare `EXPUNGE` when unrelated `\Deleted` messages exist in `\Drafts`.

## D199: mxr sorts mail by weighing named signs, and the weights are fitted, not set by hand

**Chosen**: One judge (the `mail-judge` crate, which knows nothing about mxr) decides whether an inbound email goes to Messages, Updates or Reading. It looks for named signs in the headers, the address, the sender's name, the subject and the first 1,500 characters the sender wrote. Each sign adds a whole-number weight to each of the three homes, and a 655 KB table of word weights adds what the wording says. The crate also answers two more questions, each on its own: does the email leave you with something to do, and will you want it again in months. It calls the five answers Messages, Notices, Newsletters, Todos and Records. mxr uses the first three today, as Messages, Updates and Reading; To Do and Archive keep their own rules. The judge picks the home with the lowest expected cost: a person's email sent to Reading costs 10, sent to Updates costs 6, and a newsletter sent to Updates costs 1. It says "No rule decided" when the odds of its pick are below 0.8. [`mail-judge/training/fit.py`](https://github.com/planetaryescape/mail-judge/blob/main/training/fit.py) finds the weights. It learns from invented emails, which are in the repository, and from counts of signs and words in one owner's labelled mail, which are not. A word from real mail counts only when at least 20 sender domains use it and it is an ordinary word, and the table stores hashes, not words.

Some evidence bars an email from Messages before the weighing starts: an automatic reply always does, and so do `Auto-Submitted`, a no-reply or notification address, a work tool's own headers, a List-Id from outside your organisation and an unsubscribe header. Mail that a person wrote by hand passes most of these bars, because hiring tools, ticket systems and sales tools carry real people's mail. "By hand" means the opening speaks in the first person and also asks something, uses familiar words or ends with the sender's own name. A friend on a group list, a reply to your own mail and your own organisation also pass. This keeps D119's promise that message evidence survives correspondence history. Your moves, sender choices and rules still come first, and the judge never sees them.

**Considered**: Adding more rules to the first-match list; bars that no wording can pass (safer against a machine that writes like a person, but they hid recruiters and support staff whose tools add bulk headers); a language model for each email; an embedding model on the device; naive Bayes trained on each person's mail.

**Why**: The old list returned "a person" when no rule matched, so bills, codes and bookings from senders with no automation header went to Messages, and it marked more than half of the emails "No rule decided". A first-match list cannot add up weak evidence, and each new rule broke an older one. Transactional mail has carried List-Unsubscribe since the 2024 sender rules of Gmail and Yahoo, so the header alone no longer means a newsletter. A linear judge keeps what D119 needs: the same email always gets the same answer, the reason on screen is the sign that counted most, and nothing leaves the device. A model for each email would send mail to a provider or need a large download, and takes far longer than the 2 ms budget of a sync page.

**Trade-offs accepted**: The reason names the strongest sign, not all of them. Word weights are not readable one by one; a reason names them only through a sign, and an email that only the word table decides says "No rule decided". The real mail is one person's, so another mailbox can differ: `emails/held-out/` measures an author the fit never saw, and [32-classifier.md](32-classifier.md) records the figures. Changing a sign needs a new fit. The judge learns nothing from your corrections, which stay exact overrides.

## D200: An email that fits two modes is in both, and each lets go on its own

**Chosen**: When the judge gives a second home a share of 0.2 or more, the email is in both modes. A receipt with an offer in it is in Updates and in Reading. Each mode shows its own reason ("Here too because: an offer or promotion"). Done in one mode leaves the email in the other, and the mail server archives it only when no mode holds it (D108). The arrivals line still counts the email once, in its first home. When you move the email, choose a place for its sender or write a rule, it is in that one place only.

**Considered**: One home for each email, as before; a higher share, which shows fewer emails twice and hides more from the place you look; all three modes.

**Why**: The modes are views of one mailbox, not folders. An email that two people would file in two places is not a mistake to settle. On real mail that the fit did not see, the first mode alone is right for 92.6% of layouts; with the second mode, 97.0% are in a mode where they belong. About 8% of layouts are in two modes.

**Trade-offs accepted**: A few emails are in a second mode that does not need them, and one more key press clears each one.

## D201: mxr finds sign-in codes by weighing the words around each candidate

**Chosen**: The `mail-codes` crate finds the code in an email. It takes every value that could be a code: digits, letters, both, or words with hyphens. It weighs the words before and after the value, its line, its place on the page, its form and what the email says in general. It gives the best value when it is at least 95% sure, and nothing otherwise. [`mail-codes/training/fit.py`](https://github.com/planetaryescape/mail-codes/blob/main/training/fit.py) finds the weights from invented emails only. No count and no word of real mail is in the crate.

**Considered**: More rules around the word "code"; a language model for each email; weights from the owner's own mail.

**Why**: The rules needed the email to say "code" or "PIN", and many senders do not. On 18,128 real emails of one person, 606 of them with a code, the rules found 78.5% of the codes and were right in 75.9% of what they showed. The crate finds 94.2% and is right in 97.8%. A wrong code in a Copy button costs more than no button, so the crate says nothing when it is less than 95% sure. Invented mail was enough to pass these figures, so a public file needs no private source.

**Trade-offs accepted**: It misses most codes that are long strings from a link. On invented emails in about 30 languages it finds 78% and is right in 98%. The real figures come from mail that was read while the signs were chosen, so another mailbox can score lower.

## D202: mxr finds parcels by weighing the whole email, from any shop

**Chosen**: The `mail-parcels` crate decides whether an email is about a parcel on its way to the reader, and gives its stage, tracking number, order number, courier and arrival words. It weighs the words and phrases of the email. It gives a parcel when it is at least 70% sure. [`packages/mail-parcels/training/fit.py`](https://github.com/planetaryescape/mxr/blob/main/packages/mail-parcels/training/fit.py) finds the weights from invented emails only. No count and no word of real mail is in the crate. At first `mxr-deliveries` needed a tracking number, or an order number with a merchant, before it made a delivery, and the optional model step saw only what the crate turned down and the old keyword rules shortlisted. Since PR 1415, a very sure email, a courier's email or one with delivery markup needs no number, and the model step also fills in a delivery whose stage is unclear or whose items are missing. PR 1435 added deterministic guards in `mxr-deliveries` so unshipped order confirmations stay `Ordered` and courier rating surveys, digital download keys without tracking, and `Re:` invoice replies are rejected. The local ONNX hook in `core/daemon/src/handler/neural_parcel.rs` (`MXR_PARCEL_NEURAL_MODEL`) remains opt-in with no default download.

**Considered**: A longer list of shops and couriers; a language model for each email; weights from the owner's own labelled mail; shipping a fine-tuned 163.8 MB INT8 DeBERTa ONNX model by default.

**Why**: The old rules knew a few couriers and shops. On 9,675 email layouts of one person, 2,691 of them about a parcel, they found 23.9% and gave the right stage in 66.4%. The crate finds 91.6%, is right in 92.7% of what it shows, and gives the right stage in 87.1%. Weights that also learned from the owner's mail found 93.3% with 90.2% of the stages right. That gain did not justify a public file with a private source. Later, on a blind 374-email zero-leakage test split from a 573-email unseen inbox holdout, PR 1435's deterministic fixes scored 96.4% precision, 93.0% recall, and 93.4% stage accuracy in under 1 ms, beating a 163.8 MB two-stage fine-tuned DeBERTa hybrid (97.2% precision, 93.0% recall, 91.5% stage accuracy) without shipping model weights or hurting multilingual recall.

**Trade-offs accepted**: About one parcel in ten shows a wrong stage, most often a neighbour of the right one, until the next email corrects it. `mail-parcels` reads arrival days in English, German, French, Spanish, Dutch, Italian, Portuguese, Japanese, and numeric formats, while `mxr-deliveries` adds working-day spans and resolves relative words against the email's send date. The crate's published figures come from mail that was read while the signs were chosen, so another mailbox can score lower.

## D203: Each mode is named after what it holds, and the stored ids do not change

**Chosen**: The screens, the CLI, the TUI, Raycast and the docs call the five modes Messages, Todos, Notices, Newsletters and Records. To do became Todos. Updates, which older screens also called Paper trail, became Notices. Reading became Newsletters. Archive, the mode that keeps receipts, leases and contracts, became Records. The ids in the database, the JSON, the HTTP paths under `/api/v1/mail`, the action ids and the Raycast command names stay `messages`, `todo`, `updates`, `reading` and `archive`. Every place that reads a mode name takes the old and the new one: CLI commands and values, rules, config and `keys.toml` sections, MCP tools and web addresses. An old web address redirects and keeps its thread, item and query string. `mxr paper-trail`, `mxr screener feed` and `mxr screener paper-trail` keep their names. The **Archive** action keeps its name everywhere.

**Considered**: Renaming the ids as well. That needs a migration and breaks saved rules, scripts and older clients, and nobody sees the ids. Removing the old names. That breaks shell history, bookmarks and config files for no gain.

**Why**: The judge in `mail-judge` already used these names (D199). "Archive" meant both a place for records and the action that takes an email out of the inbox, so each screen had to explain the difference. "Updates" and "Reading" did not say what was in them, and "Paper trail" was a second name for the first.

**Trade-offs accepted**: JSON and the API show an id that differs from the name on screen, such as `updates` for Notices. A saved rule prints its stored id, so `treatment:newsletters` reads back as `treatment:reading`. Earlier decisions, plans and build logs keep the old names.

## D204: An email interrupts only when missing it costs you, and the alert ends

**Chosen**: The model reads new inbox mail in every mode and states facts: the kind of email, whether you must act, how much harm follows if you miss it, and the date to act by. Code then decides. An email interrupts when the harm is serious and you must act. A moved trip, a compromised account or, since PR 1433, a cancelled or moved meeting needs no action to qualify. Codes, sign-in notices, receipts, policy changes, other companies' service notices, reports and offers never interrupt. An alert with a date shows in the 14 days before it and is urgent in the last 48 hours. An alert with no date ends when you read the email or after 7 days. A newer alert with the same sender and subject replaces the older one. Subject rules decide only when no model answers.

**Considered**: Letting the model choose the level and the interruption, which was the first version. Keeping that and showing fewer rows. Hiding only mail that came before the feature.

**Why**: On 30 days of one person's inbox the first version marked 222 of 966 emails, and 152 threads stood in Needs attention at once. The prompt asked for anything "you would regret missing", so routine sign-in notices, terms updates and codes qualified. Nothing ended an alert, so a code that lasted 15 minutes was still there a month later. The email modes design already says that each item has a relevance window and that a rule change must not flood a screen ([blueprint 22](22-email-modes.md)). With this rule the same 966 emails give 46 alerts before repeats and ended alerts are removed, and 2 stand at once. The 1,000 emails before them, which nobody used to tune the prompt, give 17.

**Trade-offs accepted**: A routine "new sign-in" notice no longer interrupts, even when the sign-in is not yours. It stays in Notices. The prompt was tuned on one mailbox, so another can score differently. `eval_judge_on_exported_mail` in `importance_watch.rs` repeats the measurement on exported mail.

## D205: Setup offers other mxr apps once, and installs only what you choose

**Chosen**: After an account connects, the First sync page lists the other mxr apps that this computer can run. Nothing is selected. Each app has one line, its state and one button. **Settings → Apps** and `mxr apps` show the same list. The daemon decides what fits the computer, so each client shows the same answer. It installs Email To-Dos with the published install script from the release tag it was built from. For Raycast it gives the store page, because only Raycast can install an extension. A paired device cannot list or install apps. A browser that holds the bridge token can be on another computer, for example through an SSH tunnel, and mxr cannot detect that. So each list names the computer that gets the app.

**Considered**: A separate setup step that you must answer or skip. Selecting the common apps for you. Listing every client with a link. Building an installer into the Mac app. Offering the command-line tool to people who have the Mac app.

**Why**: A list on the last page needs no answer, so it is not a tour (D118). A list that includes apps with no build for the computer sends people to a dead end. The iPhone app is not on the App Store, and Email To-Dos has no build for Intel Macs, so neither is shown there. The Mac app already contains mxr, and a second copy makes the two restart each other's daemon ([issue](../issues/two-mxr-copies-restart-each-other.md)), so the command-line tool is not offered.

**Trade-offs accepted**: The TUI has no page for this, because a person in a terminal can run `mxr apps`. MCP has no tool for it, because an agent must not install software without the person. A failed install gives one general reason unless the installer could not be downloaded; the daemon log has the details.

## D206: Controls, rows and panels have soft corners

**Chosen**: Controls use a 6px radius, rows 8px, panels 10px and dialogs 14px. `scripts/check-shape.mjs` holds the scale. Round shapes stay for people, dots and counts. This replaces D127.

**Considered**: Square surfaces with 3px controls, as D127 had.

**Why**: The app now runs in a Mac window beside native apps, and square full-width bars made it look like a web page in a frame. BK asked for square corners in March 2026 for a terminal look; the later work on the iOS and to-do apps moved away from that look.

**Trade-offs accepted**: It goes against the March request. BK confirmed keeping soft corners on 27 December 2026. It is one set of tokens, so it can go back in one edit.

## D207: The sidebar holds search and new message, and a list shares the page with what you open

**Chosen**: There is no top bar. Search and New message are at the top of the sidebar, and the account menu is above them. On a wide window, the list and an open item each take half of the page. You can drag the divider. Todos always shows the selected to-do beside the list, with its facts, the sentence from the email and its actions. Messages, Inbox and the other mail lists use the full width until you open something: nothing opens by itself (D195), and moving with `j` and `k` opens nothing while the conversation is closed.

**Considered**: A top bar with search, assistant and compose; a list of 36% of the page; opening the first conversation on a wide window, which was built and then removed because D195 rules it out.

**Why**: The top bar used 48px on each page for three buttons. The review found that Messages left most of the page blank. In the email to-do app, BK asked for the facts and the actions beside the list, so that a to-do can be done without opening the email.

**Trade-offs accepted**: The assistant opens from its key, the palette and the sidebar, not from a button on every page.

## D208: A toast names the item, shows at once, and sits over the list

**Chosen**: A toast appears when you act, not when the daemon replies. It names what changed ("Archived: Lease renewal, Sam Okafor"), and says on a second line what else happened. It has Undo with `u`, and a thin bar that shows the time left. When the daemon refuses, the row comes back and an error says so. When the reply is lost, a warning says "Not sure that was saved", because the change may have landed. A let go shows the sentence from its preview. Toasts sit at the bottom left of the page, over the list, and move away from the selected row. When a toast would cover the buttons of an open letter, it moves up above them. A toast with Undo stays until the daemon answers, and its 8 seconds start then. This replaces the place and the wording in D140. One toast at a time, 5 seconds or 8 with Undo, stays. Only an error is a filled block; a warning has a coloured icon.

**Considered**: Waiting for the reply, which took up to 5 seconds on a large let go; "Archived 1 message"; the bottom right corner, where the toast covered the reply actions.

**Why**: The review could not tell from "Archived 1 message" which message went. A person who acts by key needs the confirmation before the next key.

**Trade-offs accepted**: For a moment, the toast says that something is done while the daemon still works on it. The counts in the sidebar are dimmed until the change is confirmed.

**Changed 2026-12-26**: how a toast keeps clear of the selected row, by D288.

## D209: When mxr stops, the page says so in its own row and keeps the mail

**Chosen**: A strip at the top of the page says "mxr isn't running. Showing mail as of 14:32." and how to start it. It takes its own row and does not float over the page. The status bar does not show a "fresh" mark while mxr is stopped. A page whose code did not load shows a message and tries again when mxr is back; before, the whole app went blank. Pages keep the mail that they already loaded and show an error page only when they have nothing. This replaces the floating banner in [27](27-web-design-system.md#states).

**Considered**: The banner that covered the page header; a full-page error.

**Why**: The floating banner hid the page title and its buttons. The green mark was false while mxr was stopped.

**Trade-offs accepted**: The page moves down by one row when mxr stops and up again when it returns.

## D210: A new email opens in a plain editor

**Chosen**: The default editor is Markdown with normal typing. Vim keys are a choice in Settings > Compose. A browser that already used the vim editor keeps it, and it now starts ready to type. Closing a new message with nothing typed keeps no draft. Closing one with text says "Saved as draft".

**Considered**: Keeping vim keys as the default.

**Why**: The editor opened in a command mode, so the first typed words were lost for anyone who does not use vim (R1-03 in the review of 24 December 2026).

**Trade-offs accepted**: A vim user on a new browser must set the option once.

## D211: Select all is always visible above a list

**Chosen**: Every list you can select in has a bar with **Select all** and its key, before anything is selected. It loads the rest of the list first, up to 1,000 conversations, and Esc stops it. The label says what "all" covers: **Select all results** in search and **Select all shown** in a filtered list. After 1,000, the button becomes **Select the next 1,000**, so mail that stays in the results is not taken twice. If you clear a selection without an action, it starts again from the top. A search result in conversation view covers the whole conversation, with your replies. It leaves out mail in Trash or Spam unless a match is there, and it leaves out drafts unless only drafts matched. The count beside a result is the number of messages an action covers. Mail that leaves the list also leaves the selection, but an email that you ticked yourself keeps its row until you untick it or act on it (D275). Archive, Mark as read, Read and archive and Trash have words. The other actions are in a menu.

**Considered**: Showing the bar only after the first row is selected (the old behaviour); selecting only the loaded rows; changing only the message that matched the search, which left the rest of each conversation in the Inbox.

**Why**: BK searches, selects all, then archives or marks as read many times a day. BK could not find Select all, because nothing showed it before a row was selected.

**Trade-offs accepted**: The bar takes one row of height on every list. More than 1,000 conversations need a second pass.

## D212: A large change shows one toast with a progress bar

**Chosen**: A change to 50 or more messages shows one toast from start to finish: a title, a bar and a count, then the result with Undo in the same toast. Changes that run at the same time share the toast, with a bar for each. Another toast can pass in front without closing it. You have a minute to start Undo after the change ends. You can also ask for Undo while the change still runs: it starts when the change ends. An undo that has started works through every part. mxr can undo a part for 15 minutes after the change, so the undo stops after 14 minutes and says if a part was not restored. A part that fails for a reason that can pass, such as a lost connection, gets **Retry**. After Archive, the toast says how many messages were already archived. A page reload asks first while a change still waits for its turn.

**Considered**: One toast for each change; a page for background work only.

**Why**: Each progress update raised its toast again, and the rule of one toast at a time closed the other one. With two large changes, the toasts replaced each other several times a second until both ended.

**Trade-offs accepted**: While another toast is in front, the bar is behind it for a few seconds.

## D213: Selected text offers Search

**Chosen**: Select text in an email or on a page and a small Search button shows beside it. `/` does the same. A word that is cut by the selection counts as a whole word, and two or more words search as an exact phrase.

**Considered**: Replacing the browser's right-click menu; searching at once without showing the words.

**Why**: BK asked for it. The search box shows the words first, so you can change them. The browser's own menu keeps Copy and Look Up.

**Trade-offs accepted**: While text is selected, `/` does not open an empty search box.

## D214: To-do titles stand alone, and four common times take one key

**Chosen**: A to-do title must make sense without its email. When the quoted request leaves out what it is about ("Please sign and send it back by 26 December 2026"), mxr takes that from the email's subject and drops the deadline it has already read as the due date: "Sign and send back Lease renewal". When the words do not fit together, the title shows both parts: "Call me · Your claim". The exact quote stays as evidence. Open to-dos get the new titles the next time mxr checks for to-dos. Edited, scheduled and closed to-dos keep theirs, and so do those linked to Microsoft To Do. In the to-do list, `v` puts a to-do off until this evening, `m` until tomorrow, `d` for 3 days and `w` until next week. Undo puts the old date back.

**Considered**: Asking the model to write each title. Showing the subject on a second line. Opening the Not now list for every to-do.

**Why**: A list of "send it back" and "let me know" makes you open every email to learn what it asks. Putting a to-do off is the most common answer to one, and it took a key, a list and a choice.

**Trade-offs accepted**: `v`, `m`, `d` and `w` do other things in mail. The keyboard rules allow that for these four keys, in to-dos only, and a test holds the list to four. Titles come from rules, so some read as two parts. After the evening hour, `v` means tomorrow evening.

## D215: A sentence never claims more than mxr knows

**Chosen**: Todos and Now say "Nothing needs you" only when no open, older, possible or undated to-do waits. Otherwise they say what does: "Nothing is due now. 4 older to-dos and 9 emails might need you." A question you asked someone is never stored as a promise they made. The Notices page, its let-go sentence and Now count only the notices on the page, and hidden ones are counted apart. A digest time names its day unless it is today. In Records, what already happened (a new price, a missed charge) sits under "Recent changes", not "Coming up". Words from inside the code, such as "schema.org markup" and "No rule decided", become plain ones.

**Considered**: Keeping the short, cheerful lines and adding the counts somewhere else on the page. Counting hidden notices in the main number.

**Why**: One false "Nothing needs you" is enough to stop someone trusting the page, and then they read every email again.

**Trade-offs accepted**: The lines are longer. `message_count` in the let-go answer still includes the hidden notices, because the web and iPhone apps read 0 as "nothing to do".

## D216: Lowercase h, j, k and l only navigate

**Chosen**: In every view of the web and terminal apps, lowercase `h`, `j`, `k` and `l` do the same as the arrow keys. Labels moves from `l` to `T`. Skip in Focus & reply moves from `j` to `n`. In the terminal export picker, JSON is `s` and LLM context is `c`. Capitals keep their jobs. The old Labels and skip keys say where they moved until 0.6.424.

**Considered**: Keeping `l` for labels because Gmail uses it.

**Why**: A key that moves the cursor in one view and changes mail in the next is easy to press by mistake.

**Trade-offs accepted**: People who know `l` from Gmail must learn `T`.

## D217: The Mac app gives its page four fixed requests, and the page draws under the window buttons

**Chosen**: The page can ask the Mac app for a fixed list of things: move the window, refresh the Dock badge, and read or change the shortcut for a new message. Each request is a navigation that the app refuses and reads, with a token made for that launch. No page gets access to Tauri. The window has no separate title bar: the page keeps the top left corner clear, and any empty space in the top 48px moves the window. If the page does not say it can do that, the app uses a normal title bar. The shortcut in Settings > Keyboard > New message from any app wins over `MXR_DESKTOP_SHORTCUT`, and needs two of ⌃ ⌥ ⇧ ⌘. Single keys show in the menus as badges, because a real menu shortcut would take the key while you type.

**Considered**: Giving the page Tauri's own commands; a normal title bar above the page; single keys as real menu shortcuts.

**Why**: The page shows other people's email, so it must not reach the computer. The normal title bar used a row for one word and made the app look like a browser window.

**Trade-offs accepted**: With the window buttons in view, the collapsed sidebar is 88px wide, not 56px.

## D218: The filter "Past your pace" is called "Later than usual"

**Chosen**: In every app, the Messages filter for people you usually answer sooner is **Later than usual**. The command-line option and the stored name do not change. This renames the filter of D162.

**Considered**: Keeping the name; "Overdue", which sounds like a deadline.

**Why**: The review of 24 December 2026 read "Past your pace" and could not tell what it filters.

**Trade-offs accepted**: The name in the app and the option `--past-pace` differ.

## D219: Notifications in the web and Mac apps default to people and to-dos

**Chosen**: **Notify me about** has three choices: **People and to-dos**, **VIPs only** and **All new mail**. New installs start with People and to-dos: mail from a person, mail that became a to-do, and VIPs. Several emails that arrive together make one notification. Someone who chose all new mail, or listed a VIP, keeps that choice.

**Considered**: Keeping VIPs only as the default; moving everyone, people with a VIP list too.

**Why**: With an empty VIP list, notifications were on and nothing ever arrived. The iPhone app already sends people and to-dos.

**Trade-offs accepted**: Someone with notifications on and no VIPs starts to get them after the update.

## D220: Lists outside the Inbox say which mail is still in it

**Chosen**: In search, saved searches, labels, Starred and All Mail, a row that is in the Inbox shows the word **Inbox** beside its time. The word goes as soon as you archive, snooze or move the conversation, and Undo brings it back. The Inbox, Trash and Spam do not show it.

**Considered**: A mark on archived mail; to hide archived rows from the results.

**Why**: Select all, then Archive, is the most used action on search results. The rows stay in the results, so nothing on them showed that the action worked.

**Trade-offs accepted**: One more word on some rows.

## D221: Done and let go answer from this computer, and a queue tells the mail server

**Chosen**: Done in a mode and letting go of a digest save everything in one local transaction and answer. A queue on disk then sends each change to the mail server and tries again until the server takes it. If the server refuses for good, mxr puts the message back and says so.

**Considered**: Waiting for the mail server before the answer, as before.

**Why**: Letting go of 75 notices took 3 to 7 seconds. The person had finished; only the mail server had not. mxr is local-first, so its own store is the truth between syncs.

**Trade-offs accepted**: For a short time another mail app can still show the message in the Inbox. A refusal comes after the answer, not with it.

## D222: Archive, trash, mark read and their undo go to Gmail in groups

**Chosen**: A bulk change goes to the mail server in groups where the server has a grouped call. A message whose result is unknown is never sent a second time without a check. The progress count moves after each group.

**Considered**: Several single calls at the same time.

**Why**: 400 messages took more than a minute, and a long undo ran out of time and brought back only half of them. Groups also use fewer of the calls that Gmail allows.

**Trade-offs accepted**: Only Gmail has a grouped call today. IMAP, JMAP and POP3 accounts still change one message at a time.

## D223: A view up to 15 minutes old is shown at once and refreshed behind it

**Chosen**: Age alone does not make a page wait. mxr shows the view it has, rebuilds it, and updates the page if something changed. A change to your mail still makes the view new before it is shown.

**Considered**: Rebuilding every view older than a minute while the person waits.

**Why**: Coming back to mxr after a break was the slowest moment of the day, and most of the time nothing had changed.

**Trade-offs accepted**: A label that depends on the time, such as "2h", can be old for a moment.

## D224: Putting something off is called Snooze everywhere

**Chosen**: `b` is **Snooze** in mail, Messages, Newsletters and Todos. The first choice has no time, and its name says what it does: **Reply later** in mail, **Read later** in Newsletters. Two choices that fall on the same time show once. A snoozed to-do keeps its due date beside the day it comes back, and a time after the due date says so. This renames D173's "Not now" and "Later".

**Considered**: Keeping "Not now" for the act and "Snoozed" for the page.

**Why**: One act had five names: not now, later, schedule, pick a day and snooze. "Later" was also the reply queue and the newsletter shelf. BK's own word for it is snooze.

**Trade-offs accepted**: The iPhone app says "Not now" in two places until its next change. "Not now" stays as the answer that turns down an offer.

## D225: Escape closes a new message from anywhere in it

**Chosen**: Escape in the message text saves the draft and closes the window. A reply below an email does the same. If vim keys are on, Escape stays with vim. An open list of suggestions takes Escape first.

**Considered**: Escape only from the address and subject fields, as before.

**Why**: The same key closed the window from one field and did nothing in another. The draft is saved first, so nothing is lost.

**Trade-offs accepted**: A person who presses Escape by habit must open the draft again.

## D226: The Mac app can start mxr when it has stopped

**Chosen**: In the Mac app, the strip that says mxr has stopped has one button, **Start mxr**. It runs the normal launch and leaves the page open. If mxr comes back at a new address, the app opens the same page there. If text is unsaved, it warns once first, because the old address can no longer save it. A click on the Dock icon only shows the window.

**Considered**: Starting mxr without asking. Showing the command to type, as the browser does.

**Why**: A person in a Mac app does not have a terminal open. Starting without asking would undo a stop that the person chose.

**Trade-offs accepted**: A browser tab still shows the command, because a web page cannot start a program.

## D227: The finishing sound is offered once, when a list is first finished

**Chosen**: Sound stays off until the person turns it on. The first time a list is finished, the page asks "Hear a soft sound when you finish something?" with **Turn on** and **No thanks**. Either answer ends the question on that device.

**Considered**: Sound on from the start. A setting only, as before.

**Why**: Finishing something should feel good, and a setting that nobody finds does not help. A mail app that makes a sound without asking is a surprise in an office.

**Trade-offs accepted**: The answer is kept on each device, so a second computer asks again.

## D228: Undo still works after the page reloads

**Chosen**: The page keeps the last mail change that can be undone until its minute ends. After a reload, `u` undoes it. If undo is waiting for a large change to finish, the browser asks before it closes the page.

**Considered**: Showing the toast again after a reload.

**Why**: mxr can undo the change for a minute, but the page forgot it. Before this, closing the page dropped an undo that the person had asked for.

**Trade-offs accepted**: Only mail changes are kept. An undo of a setting or a sender choice still ends with the page.

## D229: A send that waits for its undo time survives a reload

**Chosen**: If the page reloads while it says "Sending in 10s", the countdown comes back with the time that is left, and Undo still works. When the countdown ends, the page sends the email. If the page comes back more than 20 seconds late, it leaves the send to mxr, which holds a copy.

**Considered**: Leaving the send to mxr after every reload, as before.

**Why**: The person asked for 10 seconds. After a reload the email went out about a minute later, and nothing on the page said so.

**Trade-offs accepted**: "Send and archive" and "Send and remind" still ask before the page closes, because the archive and the reminder are not kept.

## D230: Loading placeholders give way as soon as the mail is there

**Chosen**: Placeholders still wait 150 ms before they show. Once shown, they stay for 120 ms, not 400 ms.

**Considered**: Keeping 400 ms. No minimum time at all.

**Why**: The mail was ready, and the page hid it for up to 0.35 seconds on every slow start. The placeholders have the shape of the rows, so the change is not a flash.

**Trade-offs accepted**: On some connections the placeholders show for a very short time.

## D231: Opening Now does not wait for all new mail to be sorted

**Chosen**: A page that needs sorted mail sorts it first only when 100 conversations or fewer are waiting, and waits half a second at most. When more wait, the page answers at once with what is sorted. Arrivals sorts for half a second at most too. The background sorter takes the Inbox newest first, and the page updates as it goes.

**Considered**: Sorting everything first, as before. Letting each page sort for a short time: every page then waited in line behind the background sorter, and Now still took 5 to 15 seconds.

**Why**: After the first sync of a large mailbox, Now and the sidebar counts were empty for 47 seconds.

**Trade-offs accepted**: For the first minutes after a large sync, the counts go up while mxr sorts. The page already says "Sorting your mail, newest first".

## D232: Sentences from mxr carry their clock times as data

**Chosen**: mxr writes 24-hour times in its sentences and sends those times beside the sentence. The web and Mac apps show them in the reader's own style, such as 3:30 PM. They keep mxr's time zone.

**Considered**: Letting each app build its own sentences. Asking the app for its time style in each request.

**Why**: One page showed 15:30 in one line and 3:30 PM in the next. The words for the day, such as "today", are only true in the time zone where mxr wrote them.

**Trade-offs accepted**: A person who reads in another time zone than their mxr sees mxr's times in these sentences.

## D233: A reason never names a header or a rule

**Chosen**: The reason for a place says in plain words what mxr saw. The header, and what decided it, stay in the data for tools.

**Considered**: Keeping "(rule)" and header names for people who know email well.

**Why**: "List-Unsubscribe (rule)" does not help a person decide if the place is right.

**Trade-offs accepted**: To see the technical cause, use the JSON output.

## D234: Notes in the keymap are for readers

**Chosen**: In the keymap file, `note` is text for the person who uses the keys, and `why` is for developers. Only `note` goes to the keyboard reference and the app.

**Considered**: Rewriting every note for readers.

**Why**: About 100 notes explained code history, and people saw them in the keyboard reference.

**Trade-offs accepted**: Two fields to choose between when you add a key.

## D235: The Notices line on Now gives the same totals as Notices

**Chosen**: Now says how many things need a look and how many changed, then the totals that the Notices page shows.

**Considered**: Showing only what needs a look.

**Why**: Now and Notices gave different numbers for the same mail, so neither could be trusted.

**Trade-offs accepted**: The line is longer.

## D236: The first page asks for its mail before it is drawn

**Chosen**: When Now or Inbox is the first page, the app asks for its mail as soon as its script starts. The page then uses that answer.

**Considered**: Waiting for the page to be drawn, as before. Asking from the small script that runs before the app: that is faster still, but it needs a second copy of the sign-in and request code.

**Why**: Drawing the frame takes about 0.2 seconds on a slow computer, and the request waited for it. The first mail now shows in about 2.5 seconds on a slow phone profile, not 2.7.

**Trade-offs accepted**: The other pages still ask when they are drawn.

## D237: A tip waits for the click to finish

**Chosen**: A tip can appear only after a key press, or 0.3 seconds after the mouse button or finger is lifted. It appears at the foot of the page, so it never moves a row (D251). On a touch screen, each tip has its own words, with "tap" in place of a key.

**Considered**: A tip that floats above the page. It would cover the rows that it explains.

**Why**: The tip appeared when the button went down. It moved the rows, so the release landed on another row and the first click did nothing.

**Trade-offs accepted**: The tip appears slightly later, and further from the row that it explains.

## D238: Only a mouse that moves chooses a row

**Chosen**: In the search box, the address field, the list of links and the assistant's history, the row under the mouse is chosen only when the mouse moves.

**Considered**: Choosing the row whenever it appears under the mouse, as before.

**Why**: Results appear under a mouse that nobody touched. Enter then opened that email, not the search that the person typed.

**Trade-offs accepted**: The first small movement of the mouse is needed before the row under it lights up.

## D239: A reply that nobody wrote leaves no draft

**Chosen**: mxr deletes a reply draft when the person closes it or leaves it with no text, no attachment and no change since it opened. It says nothing. A reply that the person saved on purpose stays.

**Considered**: Keeping each opened reply, as before.

**Why**: Drafts filled with empty replies that hid the real ones.

**Trade-offs accepted**: mxr must ask the engine to delete the draft each time someone looks at a reply and leaves.

## D240: A reply opens below the email it answers

**Chosen**: When the email is open beside the list, `r` opens the reply below it, wherever the focus is. The reply opens in its own window only when that email is not open.

**Considered**: A separate window for a reply that starts from the list.

**Why**: The window covered the email that the person was answering.

**Trade-offs accepted**: None.

## D241: Activity names the email

**Chosen**: Each line in Activity gives the subject and the sender, and "and 4 more" for a larger change. mxr looks the name up when the page opens and does not store it in the log. An undo is its own action and names what it undid. Opening a reply is not an action.

**Considered**: Storing the subject in the log. Erased details would then stay in a second place.

**Why**: "Archived" without a name does not help anyone find what they changed.

**Trade-offs accepted**: A line has no name after its email is gone.

## D242: On a phone, the email toolbar shows only what fits

**Chosen**: On a phone the toolbar has Close, Archive, Snooze, the context and More, each at least 44 pixels high. The next and previous email and the way the email is shown are in More.

**Considered**: Making every button smaller.

**Why**: More ran off the screen, and it holds the actions that have no button.

**Trade-offs accepted**: The next email takes two taps.

## D243: Two texts for one draft are a choice, not a retry

**Chosen**: When another window saved other text in the same draft, the composer says so and gives two choices: "Keep this text" or "Open the saved draft". Save never replaces the other text. After the person opens the saved draft, they can go back to their own text. Close no longer says "Saved as draft" when it saved nothing.

**Considered**: Retry, as before, which could never work. Joining the two texts automatically.

**Why**: The only way out was in a menu, and the message on close was false.

**Trade-offs accepted**: "Keep this text" replaces the text from the other window. If that window is still open, it keeps its own text and gets the same choice.

## D244: A large change continues on the page after a reload

**Chosen**: The tab remembers a change to 50 or more emails while it runs. After a reload, the page shows the progress again, hides the emails that are leaving, and offers Undo at the end. mxr sends a large snooze one email at a time from the page, so the browser asks before the person leaves.

**Considered**: Asking before every reload.

**Why**: The change continued in the engine, but the page showed nothing and Undo was gone.

**Trade-offs accepted**: Another tab does not show the progress. If the page reloads before the engine has answered the first request, the page does not know about the change.

## D245: All Mail leaves out Trash and Spam

**Chosen**: The All Mail list and its counts leave out emails in Trash and Spam. An action on a conversation in All Mail does not touch its messages in Trash or Spam.

**Considered**: Showing them with a mark.

**Why**: Search already leaves them out. The same email was in All Mail and missing from a search.

**Trade-offs accepted**: The check runs when the list is read, so a conversation keeps its place by its newest message even when that message is in Trash.

## D246: The page asks for its first mail before its code has loaded

**Chosen**: The small script that chooses the code for a page also sends that page's first requests. The app then uses those answers. Now, Todos, Messages, the Inbox and an email opened from it do this. The app waits up to 60 milliseconds for those answers, so that it draws the page once.

**Considered**: Waiting for the main file, as before. Putting the mail in the HTML.

**Why**: On a slow connection the main file takes two seconds, and the requests started only after it.

**Trade-offs accepted**: The script repeats a few request addresses that the app also builds. A test compares the two. When they differ, the app sends its own request, so the only cost is a request that nothing uses.

## D247: A waiting send moves to the next tab

**Chosen**: If the tab closes in the ten seconds before a message goes out, the next mxr tab shows the countdown and Undo again. A browser lock makes sure that only one tab does this.

**Considered**: The countdown in the same tab only (D229).

**Why**: The engine keeps the message for some seconds more, and Undo was only in Drafts.

**Trade-offs accepted**: Browser locks need a secure address. On a plain http address other than this computer, only a reload brings the countdown back.

## D248: A reply that nobody wrote in is not a draft

**Chosen**: mxr removes a reply when the person closes it, or closes the tab, and has not changed it. It keeps the reply if another window has the same one open.

**Considered**: Keeping each reply that was opened.

**Why**: Drafts filled with empty replies.

**Trade-offs accepted**: The choice of Reply or Reply all is lost with it.

## D249: One filled button for each task

**Chosen**: On a mail page, Compose is the only button with the full accent colour. While a letter is open, Compose is grey and Send has the colour. Done, on an open to-do, has the colour of a selected row. A page with a task of its own, such as setup, an empty Rules page or a reply in Focus, has one filled button for that task. A choice between two texts has none.

**Considered**: A filled Done button.

**Why**: Two filled buttons on Todos competed, and neither was clearly first.

**Trade-offs accepted**: Done is quieter than on the phone app.

## D250: Keys pressed while the page starts are kept

**Chosen**: The web app keeps keys pressed before its key list has loaded, then runs them in order. It runs only keys that move, open, search or start an email. A key that changes mail, such as `e`, is dropped with every key after it.

**Considered**: Loading the key list before the page draws, which delays the first page. Running every kept key.

**Why**: The page now draws before the key list has loaded, so a fast first `j` did nothing. A late `e` could archive an email that was not on the screen when the key was pressed.

**Trade-offs accepted**: In the first moments, an early `e` does nothing. Kept keys expire after three seconds.

## D251: Nothing on a page moves a row under the mouse

**Chosen**: A tip shows at the foot of the page. The buttons of a two-line row show over the row, so its height stays the same. "Maybe cc" shows below the text of the email, not above its fields.

**Considered**: Space kept above the list for a tip. It would be empty almost always.

**Why**: On Todos, a row grew when the mouse entered it, and the click missed the tick box. A tip above the list moved every row by about 50 pixels.

**Trade-offs accepted**: The buttons cover the end of the row while the mouse is on it.

## D252: Only list mail counts as an issue

**Chosen**: "Unsubscribe and clear" lets go of mail that the sender sent to a list. A personal email from the same address stays. Newsletters counts issues in the same way. When nothing from the address is list mail, all of it counts, as before.

**Considered**: A second question about the personal emails.

**Why**: A shop's delivery problem or a reply from a writer can come from the newsletter's address. The dialog said "12 issues" and archived those too.

**Trade-offs accepted**: A sender that marks only some of its newsletters as list mail leaves the others in the inbox.

## D253: Subscriptions says "read"

**Chosen**: Subscriptions counts an email as read when it is marked as read or was opened in Newsletters.

**Considered**: Counting only what was opened in mxr, as the Newsletters reader does. It starts at zero for mail that was read in another app.

**Why**: The page said "You have not opened mail from any of them" to a person who had just opened an issue.

**Trade-offs accepted**: Mail that was marked as read without being opened counts as read.

## D254: An open tab takes over a waiting send

**Chosen**: When the tab that counts down a send closes, a tab that is already open shows the countdown and its Undo. It waits three seconds first, so a tab that only reloads keeps its own countdown.

**Considered**: Only the next new tab, as in D247.

**Why**: Undo said "Nothing to undo" while an email still waited to go.

**Trade-offs accepted**: None that a person sees.

## D255: On a phone, Focus shows the email first

**Chosen**: On a narrow screen, the email fills the page and a reply bar is below it. The writing area opens when you tap it. A long menu opens as a sheet from the bottom, with rows of 44 pixels.

**Considered**: The desktop order, with the writing area open.

**Why**: The page opened at the empty reply, with the email above the screen.

**Trade-offs accepted**: Replying takes one more tap on a phone.

## D256: Text whose draft is gone goes into a new draft

**Chosen**: When another window deleted the draft that an editor has open, the editor saves its text as a new draft and continues. When the message was already sent, the editor says so. It never sends it again by itself, and it offers "Keep as a new draft". Closing the editor keeps the text the same way.

**Considered**: An error with a Retry button, as before.

**Why**: Retry could never work, so the person could not save what they had typed.

**Trade-offs accepted**: Files attached to the old draft must be added again.

## D257: Each waiting message has its own countdown

**Chosen**: The browser remembers each waiting send by its draft. After a reload or a closed tab, all of them come back with their own countdown.

**Considered**: One remembered send, as in D247.

**Why**: With two tabs, the second send replaced the first, and the first lost its Undo.

**Trade-offs accepted**: None that a person sees.

## D258: The page asks once more after its early requests

**Chosen**: One second after the first connection, the page asks again for the mail it had asked for early (D246).

**Considered**: Trusting the early answers until the next event.

**Why**: Mail that arrived between the early answer and the connection stayed hidden until something else changed.

**Trade-offs accepted**: One more small request on each start.

## D259: The code for one kind of email loads with that email

**Chosen**: The page that opens an email loads the HTML view only for HTML mail, and the link finder only for plain text. Links in plain text turn on a moment after the text shows. When the first page is ready, mxr loads both for the next emails.

**Considered**: Loading both before the first text, as before.

**Why**: On a slow connection they delayed the first text of an opened email by about 0.15 seconds.

**Trade-offs accepted**: On a slow connection, the first HTML email shows its heading about 0.15 seconds before its text.

## D260: A reply shows Discard and Send without more steps

**Chosen**: "Discard draft" is in the menu beside Attach in a reply. When the reply opens, the page scrolls until Send is in view.

**Considered**: Discard only in the menu behind the recipients, as before.

**Why**: Nobody could find Discard in a reply, and Send opened below the edge of the window.

**Trade-offs accepted**: None.

## D261: Search and Records start their lists higher

**Chosen**: On a wide list, Search puts the search box, the kind of search and Filters on one line, and drops the sentence under a typed search. Records puts its kinds directly under its box. "Coming up" and "Recent changes" follow the kinds, and show only when nothing is filtered.

**Considered**: Moving "Coming up" to the side pane.

**Why**: The first email in Search was 249 px down the page. In Records, "Coming up" stood above the filter that it did not follow, so a person who chose Bills still saw a trip.

**Trade-offs accepted**: A person who filters Records does not see what is coming up until they choose All.

## D262: Amber means that something needs a look, and a star is not amber

**Chosen**: A star is filled with the secondary text colour. Amber is for warnings only.

**Considered**: Keeping the yellow star of other mail apps.

**Why**: A starred email is one that the person marked. In amber it looked like a problem.

**Trade-offs accepted**: A star stands out less in a long list.

## D263: No text is smaller than 12 px, and a page uses at most five sizes

**Chosen**: The 11 px step is now 12 px. The title of an open to-do uses the page title size (20 px).

**Considered**: Keeping 11 px for key chips.

**Why**: Todos showed seven sizes and Records showed six.

**Trade-offs accepted**: Key chips are slightly wider.

## D264: The assistant does not reopen over a page

**Chosen**: Where the assistant covers the page (under 1024 px wide), a reload starts with it closed. The conversation is kept. Beside the page, on a wide window, it comes back open as before.

**Considered**: Remembering the open state at every width.

**Why**: On a phone, every link opened behind the assistant until the person closed it.

**Trade-offs accepted**: On a phone, a person opens the assistant again after a reload.

## D265: One toast holds every email that waits to go out

**Chosen**: When two or more emails wait, one toast lists them. Each has its recipient, its subject, its own countdown and its own Undo. `u` stops the newest. While another email still waits, a stopped one stays in Drafts and does not open. The last one opens in the composer, as before.

**Considered**: One toast for each email.

**Why**: The countdown of the second email took the place of the first, so the first could not be stopped. "Send and next" in Focus makes this common.

**Trade-offs accepted**: A person who stops one of two emails opens it from Drafts.

## D266: A narrow to-do row shows no buttons over its title

**Chosen**: When the list is narrow, a row keeps only its Done box. "email" and "details" are in the to-do itself and on their keys.

**Considered**: Cutting the title to make room.

**Why**: At 1024 px the buttons covered the title.

**Trade-offs accepted**: On a narrow list, a mouse user opens the to-do first.

## D267: Activity records what happened, not what was asked

**Chosen**: Looking at the unsubscribe box makes no entry. A failed unsubscribe makes no "Unsubscribed" entry. A page that only opened says so. A success names the sender, and says if old mail was cleared. Opening the same conversation several times in a row is one line with a count.

**Considered**: Recording each request, as before.

**Why**: Activity said "Unsubscribed and cleared old mail" to a person who chose "Keep it".

**Trade-offs accepted**: Activity does not list a failed unsubscribe. The toast tells the person at the time.

## D268: "Help sort" counts the emails that it shows

**Chosen**: The line on Now counts only the emails that mxr asks about today. With none to ask about, it shows the normal line about new mail.

**Considered**: Counting every unsure email of the last 14 days, as before.

**Why**: It said "Help sort 11 emails" and opened an empty list.

**Trade-offs accepted**: The older unsure emails show only on their rows, with "Not sure".

## D269: Keys act on the open email, or on nothing

**Chosen**: When an email is open, `r`, `e` and the other mail keys act on it, even when the list beside it does not hold it. They never fall back to the first row.

**Considered**: Moving to the first row when the list does not hold the open email, as before.

**Why**: With an old email open from Analytics, `r` started a reply to a different person and `e` archived a different email.

**Trade-offs accepted**: In that state no row is highlighted until the person presses `j` or `k`.

## D270: In a narrow list, a row's buttons are icons

**Chosen**: The buttons that show on hover show their key and name when the list is 768 pixels wide or more. Below that each is an icon, and a tooltip gives the name and the key.

**Considered**: Names from 576 pixels, as before.

**Why**: Beside an open email, "archive" came up under the middle of the row, so a click to open the email archived it.

**Trade-offs accepted**: On a narrow list, the keys of the buttons show only in the tooltip.

## D271: The desktop and web apps use the computer's own font, and colour is quiet

**Chosen**: The app uses the system font (San Francisco on a Mac, Segoe UI on Windows). Fixed-width type is only for codes, addresses in raw headers and the vim editor. There are seven type roles, from 12px to 26px, and no capitals style. Midnight is a neutral near-black with one blue for selection and links. Light is a white page with a light grey sidebar. A filled button uses a deeper blue, `--action`, so it does not shout. The selected row has its own colour, `--selection`. Amber is for warnings only (D262). An avatar has one neutral colour. This replaces the font part of D126 and the Midnight and Light colours of D139.

**Considered**: Keeping Recursive and its mono labels; keeping navy and cyan; one colour per person.

**Why**: The review of 24 December 2026 found 5 to 7 text sizes on each screen, and fixed-width type on 39 of 96 text items on Now. The strongest button on Notices was the one that clears everything. Avatar colours looked like status colours. The iOS app and the email to-do app already use the system font and neutral surfaces, and BK preferred both. Without the web font, a new browser downloads 182 KB less.

**Trade-offs accepted**: The app shares less of its look with the website, which keeps Recursive. The TUI keeps its own palette. BK confirmed keeping the system font on 27 December 2026.

## D272: mxr keeps its hold on a waiting email until the send takes it

**Chosen**: When the countdown ends, the page asks mxr if it still holds the email, and then sends it. The send itself ends the hold, in one database step, and it goes only if the hold is still there. If the send is refused, the page lets the hold go, so mxr does not try again by itself. This changes the end of the countdown in D254 and the web send in D195.

**Considered**: Taking the hold back first and sending after that, as before. Placing the hold again when the tab closes.

**Why**: Between the two steps, for 10 to 170 ms, nobody had the email. When the tab closed in that time, the email stayed in Drafts and nothing told the person.

**Trade-offs accepted**: If the tab closes at that moment, the email can leave up to two minutes after Send: mxr holds it for one minute, and then looks for it once each minute. If a person stops the send somewhere else at the same moment, one of the two comes first. A stop that comes first wins, and a stop that comes second says that it is too late.

## D273: A letter cannot change after it is sent

**Chosen**: From the moment a person presses Send until the composer closes, nothing changes the letter: not keys, paste, cut, drop, the Edit menu or a click in it. Escape, Tab and the shortcuts still work.

**Considered**: Sending the later text too. Letting the change stop the send, as before.

**Why**: A key pressed 250 ms after ⌘Enter changed the draft. The page showed "Sending in 10s", and then mxr refused the send because the draft was not the one that was checked.

**Trade-offs accepted**: Letters typed in that time are lost.

## D274: Focus & reply says which keys need Esc first, and how many are left

**Chosen**: While the caret is in the letter, the bar shows the keys that work there, then "Esc then", then Skip, Done and Snooze. The line at the bottom of the window shows Send and Esc, and the page keys after Esc. The heading says "3 left" and not "1 of 3".

**Considered**: New keys for Skip and Done that work while a person types.

**Why**: The bar showed `n` as Skip while `n` typed a letter into the reply. "1 of 3" did not change after a skip, because the skipped person goes to the end.

**Trade-offs accepted**: Skip takes two keys while a person writes.

## D275: An open email closes or gives way only to a change made in this window

**Chosen**: The web app opens the next email when a person archives, trashes, snoozes, moves or finishes the open one in this window. When the open email leaves its list for another reason, it stays open and its row keeps its place. A search also keeps each email that was opened in it, until the search changes. While a letter is open, only an action on that same conversation can close it.

**Considered**: Opening the next email each time the open one leaves the list, as before. Closing the email when it leaves the list.

**Why**: In a search for unread mail, opening an email marks it as read, so it left the list and the next one opened. One Enter opened 22 emails in 25 seconds. When a second tab archived a conversation, the letter closed in the first tab and the rest of the sentence ran as shortcuts, which archived four other conversations.

**Trade-offs accepted**: A search for unread mail can show emails that are read now. An email that was archived somewhere else stays in the list until the person leaves it.

## D276: Background indexing slows down on battery and pauses at 20%

**Chosen**: While a macOS or Linux laptop runs on its battery, two jobs rest three times as long as they work: semantic indexing, and sorting the whole mailbox again after an update changes the sorting rules. At 20% charge or less, both pause. They read the power state only when work waits, and at most once every 30 seconds, so they return to full speed within 30 seconds of plugging in. A computer with no battery, or with a power state that mxr cannot read, runs at full speed. A battery with an unknown charge slows the work and never pauses it. `mxr status` and the terminal app say when the battery holds either job back. `mxr semantic status`, the web app and the iPhone app say it for semantic indexing.

These keep full speed:

- New mail. It arrives, goes into word search and is sorted as before.
- A semantic reindex or backfill that a person starts, because they wait for it.
- The word search rebuild. It empties the index first, so a slower rebuild would hide older mail for longer. It took 1.7 seconds for 8,000 messages.

**Considered**: Fewer model threads on battery (the model uses two at most, so this saves at most half and keeps the processor awake all the time); a pause for the whole time on battery (semantic search would stay behind for people who rarely plug in); a setting (nobody has asked for a different value).

**Why**: BK asked for it. The first semantic index of a large mailbox keeps up to two cores busy for hours, which can empty a laptop's battery.

**Trade-offs accepted**: On battery, a first semantic index takes about four times as long, and semantic search finds new mail later. At 20% charge or less, semantic search does not find new mail until the laptop is plugged in. After an update that changes the sorting rules, older mail takes longer to be sorted again.

## D277: A draft is saved without an address that is not finished

**Chosen**: When a field holds text that is not an address yet, such as a name, mxr saves the draft without that text. The browser or Mac app keeps the text for that draft and puts it back when the draft opens again on the same computer, if the other recipients did not change. mxr keeps it for the last 20 such drafts, and removes it when the person finishes, removes or discards it. Send stays off until the person finishes or removes it, and the message says which text it is.

**Considered**: Refusing to save, as before. Saving the text as an address.

**Why**: A name in To stopped every save of the letter, and the reason was in internal words. A person could lose a long letter because of one field.

**Trade-offs accepted**: On another computer the unfinished text is not there. The letter is.

## D278: Undo goes back through the changes of the last minute

**Chosen**: Each press of `u` takes back one mail change, from the newest to the oldest, for one minute. The toast names the change that it took back. A change that cannot be undone ends the way back, so undo never skips over it. For an email that has left, the first press says that it is already sent. The next press goes on to the change before it. After a reload, only the last change can be undone (D228). Undo puts back only the change that it names. If the list still held other changes that were not finished, mxr waits for the new list and does not show the old one. A command that changed nothing leaves the last undo as it was.

**Considered**: Undo for the last change only, as before.

**Why**: A person who archives fast sees a mistake one email too late. In the review, three archives in five seconds gave one undo, and then "Nothing to undo".

**Trade-offs accepted**: A person who presses `u` too often takes back more than they wanted. There is no redo.

## D279: The reader goes on at once after Archive

**Chosen**: Archive in the reader opens the next email at once, before mxr answers. The reader does not leave an email while a letter is open in it. A Reply, Reply all or Forward key that comes while the next email loads waits for that email, for up to five seconds. The words typed after it go into the letter. If the email does not open in that time, or a different email opens, mxr drops them and says so. Deleting a word or a line works on the kept words. Escape ends the wait. Tab, a click, a paste or another shortcut also ends it: mxr says that no letter started, and the words that follow change no mail. If the archive fails, a message says so, and the email is back in its list. The reader goes back to it only when the next email has not opened yet.

**Considered**: Waiting for the answer, as before in Notices, Todos and Newsletters.

**Why**: In Notices the archived email stayed on the screen for up to 4.4 seconds, and a second Archive in that time did nothing. A short wait of 150 ms was also wrong: `e` and then a fast `r` opened a reply to the archived email, and in Inbox to the next one.

**Trade-offs accepted**: After a failure that comes late, the person is on the next email and must go back.

## D280: Text size is zoom, and the Mac app keeps it

**Chosen**: The Mac app has Zoom In (⌘+ or ⌘=), Zoom Out (⌘−) and Actual Size (⌘0) in the View menu, from 80% to 200%. It keeps the size after a restart. The space for the close, minimise and zoom buttons of the window stays the same size on the screen. Settings has a "Text size" line that names these keys. In a browser, the same line points to the zoom of the browser.

**Considered**: A list of text sizes in Settings that changes only the letters. Leaving it out, because the Mac has its own zoom.

**Why**: ⌘+ did nothing in the Mac app, and a search in Settings for "font size" led to Row height, which does not change the text. Zoom keeps text, icons and rows in proportion, and it is what ⌘+ does in Mac apps that show pages.

**Trade-offs accepted**: At a large size in a small window, the app changes to its phone layout, as a browser does.

## D281: ⌘Z takes back a mail change when you are not writing

**Chosen**: In the web and Mac apps, ⌘Z (Ctrl+Z on Windows and Linux) does what `u` does when the caret is in no text field. In a text field it takes back typing, as before. ⌘⇧Z is Redo on a Mac, so it never takes back a mail change. The page handles the key, so the Edit menu keeps its own Undo for text.

**Considered**: `u` and `z` only, as before (D169).

**Why**: ⌘Z is the first key that a Mac user presses after a wrong archive, and it did nothing. The concern in D169 was a menu shortcut that takes ⌘Z from the composer. The page knows where the caret is, so that cannot happen here.

**Trade-offs accepted**: The terminal app cannot have this key.

## D282: The bottom line follows the caret

**Chosen**: While the caret is in a letter, the bottom line shows Send and the key that leaves the letter. The keys of the page come back when the caret leaves.

**Considered**: The keys of the page at all times.

**Why**: The line offered "e archive" while `e` typed the letter e.

**Trade-offs accepted**: The line changes each time that you go into or out of a letter.

## D283: The side panel lies over the email in a window under 1440px

**Chosen**: The panel for attachments, the sender and similar details takes its own column at 1440px and wider. In a smaller window it lies over the right side of the email, takes the keyboard focus, and keeps Tab inside until it closes. The list keeps its width.

**Considered**: Its own column from 1024px, as before.

**Why**: In a Mac window of 1061px the panel left about 240px for a list of search results. The title was one letter and the search words were not visible.

**Trade-offs accepted**: The panel covers part of the email until the person closes it.

## D284: Send works while a draft saves

**Chosen**: The automatic save of a draft never turns off Send, Discard or the other buttons. Send and Discard wait for the save that runs, and then act on the last saved draft. No new save starts during a discard. A key or a click that closes the letter after Send waits until the send has started, and starts no save of its own. Another save at that moment does not stop the send. When a save failed, Send says that the email is not saved, gives the reason, and offers Retry. The letter then stays open, and the message stays until the person answers it, or until that letter is sent, scheduled, discarded, closed as a draft or opened again. When a send stops, or a question about the letter closes, the cursor goes back to its place in the letter.

**Considered**: Buttons that are off during each save, as before.

**Why**: The automatic save starts one second after the last key press. A click on Send at that moment did nothing and gave no message. Later, Escape or `e` directly after Send started a second save. The send took this for a change of the text and did not send the email. A message with no end then said "Not sent" about an email that a second Send had sent, and its Retry sent a letter that was discarded. The cursor left the letter when a send stopped, so the next words starred and archived emails.

**Trade-offs accepted**: On a slow connection, Send takes longer by the time that the save needs.

## D285: A count is exact only when the whole list is fresh

**Chosen**: While an undo runs, the lists keep the mail that they had before the change, and read it again once when the undo ends. They wait 30 seconds at most. An undo with no answer after 20 seconds (longer for a large one) says so and offers Retry. A list of up to 600 rows is always read again as a whole. In a longer list, the page reads only the part that you see. Until it has read the rest, the count shows a plus ("750+ conversations"), and Select all reads the rest before it says "All".

**Considered**: Reading only the rows in view for each list, as before.

**Why**: After the undo of a large archive, the page counted old rows. It said 222 conversations when there were 239, and "All 233 selected" was false.

**Trade-offs accepted**: A change in a list of 151 to 600 rows needs up to three more requests. New mail does not show during the first 30 seconds of an undo.

## D286: A reply key starts a letter, or says why not

**Chosen**: `r`, `a` and `f` have two results. A letter starts, or a message says "You can't reply from here" and how to go on. The words typed after a refused key do nothing. In Messages, the letter counts as started from the key press: the words typed while the conversation loads go into it. Esc or a click stops a letter that has not opened yet. After five seconds mxr gives up and says so.

**Considered**: A reply from a to-do on Now to its email. That would differ from Todos, where the same key refuses.

**Why**: On Now, `r` on a to-do did nothing, and "Hi please" then marked the to-do as done. In Messages on a slow connection, the same words pinned the person.

**Trade-offs accepted**: A person who wants to answer from a to-do opens the email first.

## D287: Let go of a notice takes the row and nothing else

**Chosen**: `e` on Notices lets go of the emails in the selected row. Other rows stay, also when they come from the same source. A row with more than one email shows how many it holds, and the toast says what went. The request names the row (`line_id`). An older engine ignores that and lets go of the whole source.

**Considered**: Telling the person before the key press how many rows go; one row for each source, which hides the different senders.

**Why**: A source is a web domain, and a row is a sender name. `e` on "Payroll Notice" let go of five rows and 18 emails, and nothing said so first.

**Trade-offs accepted**: To clear all the rows of one domain, the person presses `e` on each, or lets go of all.

## D288: A toast never covers the selected row

**Chosen**: The toast takes the first of these places that keeps the selected row and the letter's buttons free: the bottom left, the bottom right, just above the row, the top right. It stays where it is while that place is free, and it looks again when the page scrolls or the selection moves.

**Considered**: A toast that is always at the top right, over the actions of an open email.

**Why**: After the first screen of Inbox, the selected row is the last one on the page. The toast hid the sender and the subject of the next email for 10 seconds, and each `e` started that time again.

**Trade-offs accepted**: The toast can show in different places during one session.

## D289: The list keys work after a refused reply key

**Chosen**: After "You can't reply from here", the arrow keys always work. `j`, `k`, Enter, `o` and `?` work until the person types a word. Other letters do nothing until there is a pause of one second. This narrows D286.

**Considered**: A wait of one second from the refused key, whatever comes next. A person who types a sentence would then change mail after the first second.

**Why**: Each key in the first second started the second again. So a person who kept pressing `j` could not move, just after the message told them to open an email.

**Trade-offs accepted**: A sentence that starts with `j`, `k` or `o` can move the selection or open an email. It cannot change mail.

**Changed 2026-12-26**: when a reply key answers after such a key, by D293.

## D290: Several shortcuts change as one

**Chosen**: The form in Settings, Keyboard asks about all its fields in one request and saves them in one write (`actions` in `POST /platform/keymap`). Two actions can exchange keys. The form refuses the same key in two fields before it asks.

**Considered**: One request for each field, as before. A swap was refused, and a failure in the second request left the first one saved.

**Why**: "Undo last action" has two sets of keys in one form, so the form must save or refuse as one.

**Trade-offs accepted**: An older engine refuses the new request. The app and its engine come in one download.

## D291: mxr says nothing about your history with a person until it has counted it

**Chosen**: The engine counts the emails between you and each person every five minutes. Until it has counted a person, Messages leaves out the line about your history and gives only the reason that it knows ("Samir replied to your message"). When the count is ready, Messages reads it again.

**Considered**: "You and Samir are new to each other", as before; a count at the moment the page opens.

**Why**: The old line was false for a person you had written to for years, and it stayed until you opened another person.

**Trade-offs accepted**: The line appears a little after the page on a new mailbox. The command line and the terminal app still print the word "new" in their lists for a person who is not counted.

## D292: The Mac app says that a file is saved only when it is

**Chosen**: The Mac app tells the page how each download ended: saved, failed, or no Downloads folder. The page says "Downloading…" until then. A failure names the file and stays until you close it. If the Downloads folder is missing, the app makes it.

**Considered**: "Attachment downloaded" as soon as the page hands the file to the app, as before, with a second message for a failure.

**Why**: With no Downloads folder, the app said that the file was downloaded, and there was no file.

**Trade-offs accepted**: A browser does not tell the page how a download ends, so there the message still comes when the browser takes the file.

## D293: After a refused reply key, the next reply key waits for a pause

**Chosen**: After "You can't reply from here", a reply key (`r`, `a` or `f`) starts a letter only when no other key follows it for 0.6 seconds. The list keys still work at once, as in D289.

**Considered**: Reply keys that do nothing until a pause of one second. A person who presses `j` and then `r` would get no answer.

**Why**: The words "okay I will be there" opened the email with `o`, moved with `k`, and started Reply all with `a`. Command-Enter then sent the rest of the sentence.

**Trade-offs accepted**: The letter opens 0.6 seconds later, only in the moment after a refused reply key.

## D294: A conversation never hides or denies the reply that you just sent

**Chosen**: A send counts your history with that person at once. If mxr has a sent email that is not counted yet, Messages leaves out the line about your history (as in D291). When you come back to a conversation, the page keeps the newest copy that it has and asks the engine again.

**Considered**: The exact count of sent emails each time a page opens. It costs a query for each person in a long list.

**Why**: After "Message sent", the conversation could stay without the reply for up to 28 seconds. After a first reply, the page said "You haven't written to Noor yet" above that reply for minutes.

**Trade-offs accepted**: The line about your history can go away for a moment after a send.

## D295: A file over the limit does not stop the files beside it

**Chosen**: When you add several files, mxr attaches each file that it can. One message names each file that it left out, with the reason: a folder, a file over 25 MB, or a file that it could not read.

**Considered**: Attach nothing when one file is too large, as before.

**Why**: A folder or a failed upload already left the other files alone. A large file did not.

**Trade-offs accepted**: You must read the message to know that the large file is not in the letter. It stays until you close it.

## D296: The Notices line on Now shows one fact and names the rest

**Chosen**: The line gives the first notice in full, then only the names of the next senders and a count of the rest. It wraps, so nothing is cut.

**Considered**: Every fact in one cut line, as before; only names.

**Why**: The cut line showed one sender of five on every screen size.

**Trade-offs accepted**: You read the other facts in Notices. The row is two or more lines high on a phone.

## D297: A letter waits for its files

**Chosen**: While a file uploads, no way to send works: not the button, not a key, not Send later. The page says "Not sent yet. Your files are still uploading." An upload and a save take turns, so a letter never conflicts with itself. If you close the letter during an upload, it closes when the files are attached, and says so.

**Considered**: Send by itself when the upload ends. If a file then failed, the letter would leave without it, or it would wait with no one looking.

**Why**: Command-Enter sent the letter without its files when an upload was slow. A save during an upload said "Not saved", and both of its buttons lost something: the file or the text.

**Trade-offs accepted**: You press Send again when the files are attached. Text that you type during an upload is kept in the browser and goes to mxr when the upload ends.

## D298: A failure stays on screen for its full time

**Chosen**: A new toast no longer takes away a failure. The two newest failures stay above it, each for its full time or until you close it. All other toasts still show one at a time.

**Considered**: One toast at a time for everything, as in D208; a list of failures on its own page.

**Why**: In quick triage, "Couldn't archive" showed for 0.2 seconds, and then the next "Archived" took its place. The email was still in the inbox, and nothing said so.

**Trade-offs accepted**: Up to three toasts can be on screen after two failures. They cover more of the list for five seconds.

## D299: Archive recovery speaks in plain words

**Chosen**: The window names each email, says how its archive stands ("2 of 3 archived. 1 message did not change."), and has the buttons Check again, Archive now and Archive the rest. The ids are under "Details for a bug report". A second snooze of an email that is snoozed already moves the time, also when two windows snooze it at once.

**Considered**: Only a plainer error message, with the window as it was.

**Why**: The message and the window showed ids, "undispatched items" and "Provider acceptance is uncertain". With two windows, the snooze showed a database error.

**Trade-offs accepted**: An archive that started in an older version shows a count in place of the name of the email.

## D300: Rich text keeps its formatting in the sent email

**Chosen**: The Rich text editor reads and writes the letter as Markdown, the same text that the other editors use. Bold, italic, strike, code, links, lists, quotes, headings and line breaks stay when you change the editor, close the letter or send it. What this editor cannot draw, for example a table, stays as it was written. A small form in the letter asks for the address of a link. After you choose an editor, the cursor is in the letter.

**Considered**: The Markdown add-on of the editor library. Removing Rich text.

**Why**: Rich text saved the words only, so the recipient got no bold, no lists and no links. On a busy computer it stopped with "Something went wrong". The link button used a browser prompt, which the Mac app does not show. The add-on lost tables and images, made a heading from a typed `#`, and put `&amp;` in the plain text of the email.

**Trade-offs accepted**: The first edit in Rich text can write the same formatting in another way, for example `*` bullets become `-`. A line break inside a paragraph becomes a line break in the sent email. Two formats that touch in the middle of a word can show their signs.

## D301: Rich text sends the words that it shows

**Chosen**: mxr writes each paragraph of a Rich text letter, reads it back and compares it with the letter. If they differ, it writes the signs that would change the words by number, for example `4&#0042;5&#0042;3` for `4*5*3`. The four digits are the spelling of Rich text only: the plain text part of the email, and the copy in Sent, turn it back into the sign, and leave a `&#42;` that a person typed. A web address stays as it was typed, except when `<` comes directly after it, as in `https://api.x.io/users/<id>`. That address goes out as text and not as a link. The editor makes a link only when the person asks for one or pastes an address. Esc in Rich text saves and closes the letter, as in the other editors. In Plain text and Vim, words between `<` and `>` that are not a link, such as `Dear <First Last>`, arrive as typed. mxr does not send typed HTML as HTML.

**Considered**: No protection, as D300 had it. Protection of every sign. A backslash before a sign: mxr could not tell it from a backslash that a person typed in Plain text, for example in `C:\_work`, and it broke web addresses.

**Why**: "The room is 4*5*3 metres" arrived as "453 metres", and "Dear <First Last>" arrived as "Dear". Plain text had the second fault too, and gave no warning, because the text part of the email and the copy in Sent kept the words. Protection of every sign would fill the letter with numbers when the person changes to Plain text.

**Trade-offs accepted**: A person who changes to Plain text can see some signs written by number. The recipient sees a web address between `<` and `>` as a link without the two signs. An address with `<` directly after it is not a link. An address that has signs of its own, such as `https://*.x.io/*`, goes out as text and not as a link when a link would lose them.

## D302: A letter that is sending does not open again

**Chosen**: From Send until mxr knows the result, the draft of that letter does not open: not with Reply, not from its row and not from Drafts. The countdown comes back to the front with its Undo and says "This message is still sending. Undo the send to change it." That send is then the next thing to undo, also after a later change, so `u` and ⌘Z stop it at once. A countdown shows the `u` key only while `u` stops that email. Other keys do nothing for a second, so that words typed for the reply change no mail. The row in Messages says "Sending:" and not "Draft:". Undo opens the letter again. A letter that was sent and not changed never comes back as a new draft. mxr says that a letter was sent only when the engine says so. If the engine took the send over, or the page lost it, mxr asks the engine when you open the letter, and opens it when nothing holds it.

**Considered**: Open the letter and stop the send. A person who only looks would then stop an email without knowing.

**Why**: Reply on the same email opened the letter during the countdown. One key in it stopped the send, and the message blamed another tab. When the answer about the person was slow, the sent letter came back as a draft with Send ready to press.

**Trade-offs accepted**: Another window can still open the letter during the countdown. A change there stops the send, and both windows say so.

## D303: Undo of a new snooze time brings the first time back

**Chosen**: Before mxr snoozes an email, it reads the time that the email already has. Undo puts that time back. An email that was not snoozed goes back to its list, as before.

**Considered**: Undo always wakes the email.

**Why**: Undo of a changed time put the email in the Inbox and lost the first time.

## D304: Drafts shows an email that counts down, and its "Cancel send" is Undo

**Chosen**: An email moves to "Scheduled" in Drafts as soon as mxr holds it. In the window that sends it, "Cancel send" there does the same as Undo in the countdown: the countdown ends and the letter opens again. In other windows it cancels the send and keeps the letter in Drafts. The countdown in the first window then ends at once.

**Considered**: Hiding the email in Drafts until it leaves. Cancelling the send in Drafts but leaving the countdown on the screen.

**Why**: The email stayed under "Not sent yet" for the whole countdown. A person could open it there and type, or delete it, and then the send failed with an error about revisions.

**Trade-offs accepted**: The countdown and Drafts show the same email at the same time.

## D305: A send in Messages moves on only from the conversation that it answers

**Chosen**: After Send, Messages opens the next person only while the answered conversation is still open, and no other letter is open or about to open. A letter that comes back after you left its email opens as a window and takes the cursor, unless you type in a search or another field at that moment (D306).

**Considered**: Moving on after each send, as before.

**Why**: A send starts when its last save ends. A person who already answered someone else at that moment was moved to a third person, and the words went into a letter to that third person. When a letter came back as a window, the cursor stayed behind it, and the words were lost.

**Trade-offs accepted**: A person who opens another conversation directly after Send stays there and chooses the next person.

## D306: The cursor belongs to the letter until the person leaves it

**Chosen**: mxr remembers the letter that had the cursor. A control of the letter that turns off or goes away, a question, a menu, ⌘K, the assistant and a change to a window all give the cursor back to its place in the text. If a key comes before the cursor is back, the key goes into the letter. Letters typed on a button of the letter go into the text too. So do letters typed after a click on the words of a message such as "Archived"; selected words of a message can still be copied. Such a click also leaves the cursor in any other text field that had it, such as a search or the assistant. It does not close an open dialog. Esc in a question or in ⌘K gives the cursor back to the field that it was opened from. Letters typed on a button of the assistant, or after a click on its words, go into its message box. Selected words of an answer can still be copied. A card has its own keys, such as `y` for Apply, only after Esc or a click on one of its controls. A click on its words takes them away. When a card, a list or a button of the assistant that had the cursor goes away, the cursor goes to the card or list around it, or else to the message box. A new letter without an address gives the cursor to To first. mxr gives the cursor back only when the control that had it went away or was turned off: a save never moves the cursor or a selection. The person leaves the letter by a click on the page, by Tab, or by Esc. Then the page has its keys again. The buttons of the side list, the top bar and the bottom line also leave the letter its cursor. So Help and Search give it back when they close. After Undo of a send, mxr keeps the words that the person types until the letter is back, and puts them at its cursor. A click, Esc or a shortcut in that time does not end this. A box that was opened in that time closes when the letter is back. After one second a message says that mxr stops the send. If the letter is not back 20 seconds after Undo, the page gets its keys again and a message says so. mxr still keeps the words, and types them when the letter comes back. If they cannot go into the letter, a message shows them. A message box never gives the cursor back to an older place when a letter or another field took it. A field outside the letter, such as a search, keeps the cursor while the person types in it.

**Considered**: A fix for each control, as rounds 20 and 21 of the review did first. Making all single keys do nothing while a letter is open.

**Why**: The reply sits below the email, so the keys of the page and the text of the letter share one screen. When a control took the cursor away, the next words archived or starred emails. Each review found another control with the same fault.

**Trade-offs accepted**: After a click on a message such as "Undo", letters go into the open letter and not to the page. A person who wants the keys of the page clicks the page or presses Esc first.

## D307: Rich text keeps the original of a forward as one part

**Chosen**: In a forward, Rich text shows the original message as one part below the note. The person writes the note on its own line above. The original can be selected and copied, but not changed. A click in it, or a letter typed while its words are selected, goes to the note. Select all and Delete clears the note only. mxr saves the original character for character.

**Considered**: The engine accepts the changes that Rich text makes to the original, such as two spaces at a line end. An original that the person can edit, as Plain text shows it.

**Why**: The engine sends a forward only when its original is unchanged. Rich text wrote the original again in its own form at each save, so a forward with a note could not be saved or sent. The engine cannot know every form that Rich text uses for a sign or an empty line.

**Trade-offs accepted**: Plain text still lets the person type in the original, and then refuses to save. The arrow keys do not move through the original in Rich text.

## D308: A saved forward opens again as a note and an original

**Chosen**: mxr stores a forward as one finished HTML document with a text copy. When a person opens it from Drafts, mxr takes the note and the original apart again. It accepts the result only if the same note and original give exactly the stored document. Then the letter opens with the note ready to change and the original as it was. If they do not, the draft stays a preview that nobody can change.

**Considered**: A new column with the note and the original, which needs a migration and does not help the drafts that people have now. A button that starts the forward again.

**Why**: A forward that was closed, cancelled or failed is in Drafts, but it could not be changed or sent from there. mxr itself told the person to look in Drafts.

**Trade-offs accepted**: The stored draft does not name the email that it forwards, so help with writing treats it as a new message (`docs/issues/compose-stored-forward-source.md`). If an update changes how mxr writes HTML from a note, a forward saved before the update can open as a preview only.

## D309: An Undo of a send lasts until the engine confirms it

**Chosen**: When a person clicks Undo of a send, the page stores that wish in the browser. It asks the engine to stop the send until the engine answers. If the page reloads or closes first, the next mxr page asks again, also after the countdown. While the stop is not confirmed, the browser asks before the page closes. mxr says "Send cancelled" only after the engine confirms it, and "Too late to stop it" if the send had started.

**Considered**: The engine sends a held letter only after the page confirms it. A letter would then stay unsent when a person closes the page after Send.

**Why**: The engine holds the letter during the countdown, so that a closed page still sends it. If the engine froze or stopped, and the page went away after Undo, the engine sent the letter later. 0.6.398 does the same.

**Trade-offs accepted**: If the engine is stopped, the person closes the page in spite of the question, and opens no mxr page before the engine sends, the letter leaves. The engine sends it 20 seconds after the end of the countdown, or when it starts again after that time.

## D310: Forwarding removes forbidden HTML from the received message

**Chosen**: When mxr prepares a forward, it checks the received HTML with the outbound rules. Valid HTML stays unchanged, byte for byte. If the received HTML contains forbidden elements, active styles, unsafe URLs, inline event handlers, or unsafe comments, mxr removes them inside the HTML helper process and validates the result again. Form and button tags are unwrapped so visible text and safe links inside them stay; scripts (such as `application/ld+json`), frames, inputs, and unsafe styles or comments are dropped. Permanent forward refusals (such as missing content, over-budget HTML, missing inline `cid:` parts, or attachments over 25 MiB) return an invalid-request error so the web app does not offer "Try again".

**Considered**: Refusing any forward whose received HTML fails the outbound rules, as 0.6.398 did. Weakening the outbound validator for user-authored HTML.

**Why**: Order, travel, and event emails commonly carry `<script type="application/ld+json">` blocks or form markup. Rejecting them blocked forwarding ordinary emails and showed a misleading "Try again" button. Outbound HTML written by the user still keeps its strict never-rewrite validation.

**Trade-offs accepted**: Cleaning re-serializes only the received emails that fail validation; valid received emails stay byte-for-byte intact. Over-budget HTML is still refused rather than parsed unsafely.

## D311: Scheduled sends wait 45 seconds after a daemon pause

**Chosen**: The scheduled-sends loop checks a two-second heartbeat against both monotonic and wall-clock time. If one heartbeat takes at least five seconds longer than planned (for example after `SIGSTOP` or system sleep), the loop resets its wait to the 45-second startup grace period before sending due drafts.

**Considered**: Keeping a single 60-second `tokio::time::interval_at`. Shortening the web retry timer without changing the daemon.

**Why**: After a pause past the send time, an overdue interval ticked at once on resume and sent a held draft before the open page's Undo retry could reach the daemon, contradicting the promise on screen.

**Trade-offs accepted**: A scheduled send whose due time passes during a daemon pause or machine sleep leaves up to 45 seconds after resume.

## D312: Hosting and connecting talk in plain text at a terminal

**Chosen**: `mxr serve` and `mxr connect` print plain text at a terminal, ask before each change, and end with the next command. Elsewhere, or with `--format json`, they print JSON, never ask, and change nothing without `--confirm`. `serve link` and `serve key create` are the exceptions: they exist only to print a new credential, so they do it at once. `serve setup` finds the Tailscale address and a free port. `connect` waits for approval and finishes by itself. `serve link` signs in one phone or browser. `serve approve` and `reject` accept a check code, a name or an id. `serve devices remove` accepts a name or an id. With `--confirm`, `approve` and `reject` refuse a name.

**Considered**: JSON as the only output, with a separate wizard command. Approval by name in scripts.

**Why**: A person needed six commands, two copied ids and one repeated command to add a computer, and read the results as JSON. Any device can choose any name, so a name alone does not show who asks. The check code does.

**Trade-offs accepted**: A script that ran these commands at a terminal and read JSON must add `--format json`. The check code at a terminal is the first 12 characters of the full challenge, which is 48 bits for a request that lives ten minutes.

## D313: The host can list and end every browser sign-in

**Chosen**: IPC 42 adds `BrowserSessions` and `EndBrowserSession` to the local authority. `mxr serve devices` lists computers, apps, access keys, passkeys and signed-in browsers together, and removes any of them. When a removed browser session came from a passkey, mxr names the passkey, because it can sign in again.

**Considered**: Only the current browser can sign itself out, as before.

**Why**: A phone that signs in with a link stays signed in for 30 days. Without a list, its owner could not end that access after they lost the phone, and could not see that it existed.

**Trade-offs accepted**: `mxr serve` needs the local daemon at IPC 42. Remote clients keep working down to the minimum version.

## D314: The host says why it refuses a connection

**Chosen**: A request that waits, was declined or ran out returns its own error code, but only to a caller that proves both secrets of that request. A caller that proves the cleanup secret of a request the host has ended gets "declined", whichever request it names, so the answer never tells it whether another request exists. A computer that the host removed gets "declined" too. The host clears expired requests when the next one arrives; after that the caller gets the general refusal. A gateway that cannot reach its daemon answers 503 and not 401. A connected computer then tells apart "removed there", "the host's mail is not ready" and "cannot reach the host". `connect --status` tests the connection.

**Considered**: One 401 for every case, as before.

**Why**: A removed computer got the same message as a host that was off. It said "paired" while the host refused it.

**Trade-offs accepted**: A computer that talks to an older host cannot tell a declined request from one that waits. It stops when the request runs out.
