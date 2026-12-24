# mxr — Configuration

## Runtime identity and file locations

mxr resolves a runtime identity first, then derives local paths from it.
Release builds default to `mxr`, debug builds default to `mxr-dev`, and
`mxr demo` uses `mxr-demo`. Override with `MXR_INSTANCE` when you need an
explicit profile.

Inspect the active paths before editing or deleting anything:

```bash
mxr config path
mxr status --format json
```

Following XDG, for the active `<instance>`:

- config: `$XDG_CONFIG_HOME/<instance>/config.toml`
- data: `$XDG_DATA_HOME/<instance>/`
- runtime: `$XDG_RUNTIME_DIR/<instance>/mxr.sock`

macOS config, data, and socket paths live under
`~/Library/Application Support/<instance>/`.

Data dir highlights:

- `mxr.db` — SQLite
- `search_index/` — Tantivy
- `models/` — local semantic model cache
- `attachments/` — downloaded attachments
- `tokens/` — OAuth disk fallback / Outlook token files for this instance

Bridge token and port files live in the active config dir by default:

- `<config_dir>/bridge-token`
- `<config_dir>/bridge-port`

Production keeps legacy keychain service names for compatibility.
Non-production instances scope credential refs and Gmail OAuth keychain
services by instance so `cargo run` cannot read or overwrite the
installed daemon's credentials.

## Example config

```toml
[general]
editor = "nvim"
default_account = "personal"
sync_interval = 60
attachment_dir = "~/mxr/attachments"
download_dir = "~/Downloads"
auto_download_attachments = false

[render]
reader_mode = true
show_reader_stats = true

[appearance]
theme = "default" # ANSI terminal palette; midnight is also available

[search]
default_sort = "date_desc"
max_results = 50
default_mode = "lexical"   # lexical | hybrid | semantic

[search.semantic]
enabled = true
auto_download_models = true
active_profile = "bge-small-en-v1.5"
# Reserved/internal: parsed and persisted, not active tuning knobs.
max_pending_jobs = 256
query_timeout_ms = 1500

[notifications.chimes]
enabled = false
volume = 0.35
new_mail = "bell"
sent = "sent"
archived = "archive"
trashed = "thud"
spam = "alert"
snoozed = "pop"
unsnoozed = "glass"
reminder = "bell"
error = "alert"
```

`appearance.theme` accepts `default` (the terminal's ANSI colors; `dark` is an
alias), `midnight`, `minimal`, `light`, `catppuccin`, or a custom theme file
path. The ANSI default does not depend on truecolor support.

Choose Midnight for the TUI with `mxr config set appearance.theme midnight`.

`appearance.sidebar`, `appearance.date_format`, `appearance.date_format_full`
and `appearance.subject_max_width` were retired. The TUI formats dates by age,
sizes columns to the terminal and has no sidebar to hide, so the keys are
ignored. Existing files still load; the loader warns once and names them.
`humanizer.apply_to_summaries` was retired the same way; nothing produces
summaries to humanize.

## Account identity

Each account has a colour and a tag that mark its mail wherever a view mixes accounts (chapter 33, D147). Both are optional: the daemon assigns the colour when the account is created and derives the tag from its name.

```toml
[accounts.work]
color = "amber"   # sky, amber, green, yellow, blue, vermilion, purple or slate
tag = "W"         # 1 to 3 letters or digits, unique across accounts
```

Config keeps a colour or tag as written, even when it is not valid. The daemon ignores an invalid value or a clashing tag, logs a warning that names the key and the allowed values, and uses the stored value. The write paths refuse a bad new value before saving. `mxr accounts identity <key> --color <slot> --tag <tag> [--dry-run]` sets them without editing the file.

## IMAP connection limit

Each IMAP account accepts `max_connections` (default `4`), `archive_folder`, and
`trash_folder` in its sync block. Lower `max_connections` for servers with a small
per-user session limit, and set `archive_folder` or `trash_folder` to an exact
IMAP mailbox name when a server uses non-standard folders without RFC 6154
special-use flags:

```toml
[accounts.legacy.sync]
type = "imap"
host = "mail.example.com"
port = 993
username = "user@example.com"
password_ref = "mxr/legacy-imap"
use_tls = true
max_connections = 1
# archive_folder = "Filing/Done"
# trash_folder = "Deleted Mail"
```

`max_connections` caps the folder sessions opened in parallel during initial and
delta sync. `archive_folder` and `trash_folder` take precedence over special-use
and alias resolution; blank values normalize to unset, and IPC account saves
preserve configured values.

Raw `async_imap` TRACE events are always suppressed. The dependency includes
LOGIN commands and complete server response buffers in those events, which can
contain passwords and full message bodies. mxr's own TRACE events remain
available through `[logging].level`, with `RUST_LOG` taking precedence.

## `[logging]`

```toml
[logging]
level = "info"
max_size_mb = 250
max_files = 10
stderr = true
event_retention_days = 90
```

Keep the shipped 250/10 defaults. The size cap is per-file MiB and the count
includes active `mxr.log`; zero is invalid. Records over 64 KiB become a small
valid JSON diagnostic. Cross-process locking and reopen-on-write prevent stale
daemon handles through rotation. Stderr is mirrored only when owned by an
ordinary CLI or foreground daemon, never stdout/TUI/stdio/dial-stdio logging.
`mxr logs --purge --dry-run` previews manual owned-archive, event and sync cleanup.
The daemon also prunes event and sync history daily to `event_retention_days`
(see chapter 18). See the
[observability guide](../../site/src/content/docs/guides/observability.md) for
exact filenames, restart, follow and failure semantics.

## `[search]`

- `default_sort`
- `max_results`
- `default_mode`

`default_mode` controls the search mode used when a request does not specify one explicitly.

`default_sort` and `max_results` apply to user searches that leave the sort or page size out: `mxr search`, the TUI search screen, the web `/search` API and the MCP `mxr_search` tool. The bundled web app leaves both out until the user picks a sort; its Sort control reads Default. Triage keeps its own page of 100. The TUI mailbox filter (`Ctrl-f`) follows `default_sort` but keeps its own result limit, because it does not page. `default_sort` is the sort order (`date_desc`, `date_asc` or `relevance`). `max_results` is the default page size, not a cap: an explicit `--limit` above it is honoured. An explicit `--sort` or `--limit` always wins. The daemon owns both values, so a client attached to a remote daemon gets that daemon's defaults. A `max_results` of `0` is read as `1`. Both values are read when the daemon starts, so restart it (`mxr restart`) after `mxr config set search.*`.

## `[search.semantic]`

### `enabled`

Semantic retrieval toggle. The built-in default is `true`, but `default_mode` remains `lexical`; dense retrieval is used only when a request asks for `hybrid` or `semantic`.

Current behavior:

- `false`
  - sync still prepares semantic chunks for changed messages
  - embeddings are not generated
  - dense retrieval is off
  - lexical search keeps working normally
- `true`
  - mxr installs the active local profile if needed
  - generates embeddings from stored chunks
  - rebuilds/uses the dense ANN index
  - falls back to lexical results if dense retrieval is unavailable or errors

This is deliberate. `enabled = false` does **not** mean “no semantic-ready data exists.” It means “do not generate/use embeddings right now.”

Default-on semantic is opportunistic. It must not block sync, read, send, or lexical search. Builds without the local semantic backend behave as degraded lexical-first builds even when the config value is `true`.

### `auto_download_models`

- `true`: first enable/profile use may download the selected local model automatically
- `false`: profile activation/reindex may fail until the active local model is already installed; hybrid/semantic search should fall back to lexical ranking on backend errors

### `active_profile`

Current supported values:

- `bge-small-en-v1.5`
- `multilingual-e5-small`
- `bge-m3`

This is the local embedding profile mxr will use when semantic search is enabled.

### `max_pending_jobs`

Reserved/internal. Currently parsed and persisted in config, but not yet enforced by a separate semantic job queue. Keep it as configuration shape, not as an active runtime guarantee today.

### `query_timeout_ms`

Reserved/internal. Currently parsed and persisted in config, but the dense search path does not yet enforce a separate timeout budget from this value. Document it as reserved/currently inactive rather than pretending it is wired.

## What happens when semantic is enabled later

If you explicitly sync mail for a while with `enabled = false`, mxr still stores semantic chunks for changed messages.

When you later enable semantic search:

1. mxr installs the active local profile if needed
2. mxr backfills missing chunks for messages that do not already have them
3. mxr generates embeddings from stored chunks
4. mxr rebuilds the active ANN index

This is cheaper than rebuilding chunk text for every message from scratch.

Operationally, that means:

- `enabled = false` still keeps semantic-ready chunk text warm
- later enablement is mostly an embedding/profile build step
- lexical search freshness is unaffected by semantic enablement

## Profile install, switching, and reindex

### Install / inspect

```bash
mxr semantic status
mxr semantic profile list
mxr semantic profile install bge-small-en-v1.5
```

### Switch profile

```bash
mxr semantic profile use multilingual-e5-small
```

Current behavior:

- installs the selected local model if needed
- backfills missing chunks if needed
- rebuilds embeddings for the selected profile from stored chunks
- enables semantic search in config

### Full reindex

```bash
mxr semantic reindex
mxr doctor --reindex-semantic
```

Use reindex when:

- chunk extraction rules changed
- attachment extraction behavior changed
- you want a full correctness rebuild for the active profile

Reindex rebuilds chunks from message content, then regenerates embeddings.

## Local model cache and privacy

The intended semantic path is local:

- message content stays on the machine
- model weights are cached locally
- embeddings are stored in local SQLite

No cloud embedding backend is the default path. This task does not change that.

## Enablement example

```toml
[search]
default_mode = "hybrid"

[search.semantic]
enabled = true
auto_download_models = true
active_profile = "bge-small-en-v1.5"
```

Expected first-enable behavior:

- local model install/download if missing
- embedding build from stored chunks
- ANN rebuild

Expected ongoing behavior:

- sync keeps preparing chunks
- active profile embeddings are updated only when semantic is enabled
- `mxr semantic status` shows whether the active profile is actually ready

## Fielded hybrid examples

```bash
mxr search "body:house of cards" --mode hybrid --explain
mxr search "subject:house of cards" --mode hybrid --explain
mxr search "filename:house of cards" --mode hybrid --explain
```

Dense side intent:

- `body:` -> body chunks
- `subject:` -> header chunks
- `filename:` -> attachment chunks

Lexical side remains literal and field-aware through Tantivy.

## Keybindings and secrets

Keybindings still live in `keys.toml`.

Credentials are never stored raw in `config.toml`; it only references them by
`password_ref` / `token_ref`.

**IMAP/SMTP passwords are disk-first.** They live in `<config_dir>/secrets.toml`,
a plaintext TOML file at mode `0600`, keyed by (scoped `password_ref`, username).
This is the standard CLI model (same as `~/.aws/credentials`, `~/.config/gh/hosts.yml`):
the deliberate tradeoff is plaintext-at-rest protected only by filesystem
permissions, chosen because an ad-hoc-signed release binary loses its OS-keychain
ACL on every upgrade — which previously hard-failed daemon startup for
password-auth accounts. The disk file survives upgrades untouched.

- IMAP/SMTP passwords: `secrets.toml` (0600) first; the OS keychain is an
  optional fallback. On the first read after upgrading from a keychain-only
  version, a keychain hit is automatically migrated (mirrored) to `secrets.toml`
  and served from disk thereafter. Writes (`accounts add` / `accounts repair`)
  are disk-authoritative with a best-effort keychain mirror that can never block
  the operation.
- Gmail OAuth: encrypted token files (0600) under the active token dir; the key is in the OS secret store, and the files stay plain when there is none
- Outlook OAuth: JSON token files under the active token dir
- Keychain backends when used: macOS Keychain; Linux Secret Service / GNOME Keyring / KDE Wallet

**`MXR_KEYCHAIN=off` turns the OS keychain off entirely** (mirrors
`MXR_ACTIVITY=off`). With it set, mxr never touches the keychain for IMAP/SMTP
passwords — neither the best-effort write mirror nor the read fallback — so
`secrets.toml` is the sole source of truth. Use it on headless / disk-only hosts
where no keychain (Secret Service / login keychain) is available, so a disk miss
fails fast instead of blocking on an absent keychain. It also keeps Gmail token
files as plain text, because their key needs the keychain. It does not affect
Outlook token files.

`secrets.toml` lives in the config dir, so it is treated like `config.toml`:
`mxr reset` / `mxr reset --hard` preserve it (credentials survive a runtime-state
wipe), and it is overridable with `MXR_SECRETS_PATH`.

## Resolution order

Later wins:

1. built-in defaults
2. active `config.toml`
3. environment overrides such as `MXR_EDITOR`, `MXR_SYNC_INTERVAL`, `MXR_DEFAULT_ACCOUNT`, `MXR_ATTACHMENT_DIR`, `MXR_DOWNLOAD_DIR`, and `MXR_SAFETY_POLICY`

Environment overrides apply to the process that reads them and are never saved into the file. Every write to `config.toml` (settings changes, account forms, `mxr accounts identity`, `mxr config set`) reads the file as written, changes only what was asked, and keeps the comments and layout of the keys it leaves alone. A save adds a key the file doesn't have only when its value differs from the default, so a default left out keeps following mxr's default (and any path it derives from `MXR_DATA_DIR`) instead of being pinned; a key the file already writes stays, even at its default value. When there is no file yet, the first save writes every setting, so `mxr config edit` opens a full template. Keys mxr doesn't recognise are dropped on save. The new file is written to a temporary file in the same directory, synced and renamed over the old one, so an interrupted save leaves the old file.

Path roots are resolved outside the TOML model:

- `MXR_INSTANCE` picks the runtime identity (`mxr`, `mxr-dev`, `mxr-demo`, or custom)
- `MXR_CONFIG_DIR`, `MXR_DATA_DIR`, `MXR_TOKEN_DIR`, and `MXR_SOCKET_PATH` override individual roots
- `MXR_BRIDGE_TOKEN_PATH` and `MXR_BRIDGE_PORT_PATH` override bridge files
- `MXR_DAEMON_ADDR` selects the client transport for the CLI: `unix://<path>` (default), `tcp://<host:port>` (loopback + token), or `cmd://<command>` (spawn-and-pipe, e.g. `cmd://ssh -T host mxr daemon dial-stdio`). TUI/web/MCP honor `unix://` only. Precedence over `MXR_SOCKET_PATH` and the per-instance default.
- `MXR_DAEMON_TOKEN` supplies the daemon bearer token directly, overriding the token file. Shared by the HTTP bridge and the TCP transport.
- `MXR_DAEMON_AUTOSTART=off` disables client daemon creation and automatic replacement. Use it for a supervised foreground daemon; clients can still connect to a reachable compatible owner. Without it, a client never replaces a daemon that a systemd user unit or launchd job runs: it restarts the unit through the service manager. When the service runs a different binary, the client keeps the daemon if the IPC protocol matches and reports an incompatibility if it does not. A systemd system unit needs root, so the client prints the `sudo` command.
- `MXR_IDLE_EXIT_SECS` sets how long a daemon with no enabled real account (none, or fake only) waits with no client connected before it exits; default 1800, `0` disables. Daemons with a real account never idle-exit.

`mxr config` shows resolved values.

## Client transports (`[transports]`)

The daemon always serves a Unix domain socket. Additional transports are opt-in
under `[transports]` (phase 5, transport adapters):

```toml
[transports.tcp]
enabled = false        # opt-in; when true, bind a loopback TCP listener
bind = "127.0.0.1"     # loopback only — 127.0.0.1 or ::1; non-loopback is refused
port = 42830           # one above the bridge's 42829
```

The TCP transport has **no implicit peer identity**, so it requires a bearer
token: a client sends an in-band `Authenticate` handshake before any request,
and the daemon rejects everything (and withholds events) with an `auth` error
until it succeeds. The client then declares its kind; events remain withheld
until that declaration is acknowledged. Connect with it via
`MXR_DAEMON_ADDR=tcp://127.0.0.1:42830 MXR_DAEMON_TOKEN=… mxr status`.

### Daemon IPC token (distinct from the bridge token)

The TCP transport authenticates with the daemon **IPC** token, resolution
precedence: `MXR_DAEMON_TOKEN` (env, non-empty) **>** a dedicated file at
`<config_dir>/daemon-token` (mode 0600, minted atomically on first daemon
start, `MXR_DAEMON_TOKEN_PATH` override).

This is a **different secret** from the HTTP bridge token
(`<config_dir>/bridge-token`). The bridge hands its token to any loopback
caller via `GET /api/v1/auth/local-token` to bootstrap the web SPA, so reusing
it for raw-IPC auth would let any local process fetch it over HTTP and then
reach the daemon over TCP. The IPC token is never exposed by any HTTP endpoint.
The token comparison in the auth gate is constant-time.

### Per-transport security policy

| Transport | Implicit auth | Required policy |
|---|---|---|
| UDS (`unix://`, always on) | filesystem perms (0600) + peer creds | none extra |
| In-memory (tests, in-process bridge) | in-process | none |
| stdio (`mxr daemon --stdio`, `dial-stdio`, `cmd://`) | inherits the spawner's trust | none extra — the spawner is the authenticator |
| TCP loopback (`tcp://`) | **none** — any local process, plus browsers via DNS-rebinding | bearer token even on loopback; **non-loopback bind refused** (no in-daemon remote — use `dial-stdio` over SSH) |
