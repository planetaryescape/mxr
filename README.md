# mxr

[![CI](https://github.com/planetaryescape/mxr/actions/workflows/ci.yml/badge.svg)](https://github.com/planetaryescape/mxr/actions/workflows/ci.yml)
[![MSRV](https://img.shields.io/badge/rust-1.98%2B-blue.svg)](https://github.com/planetaryescape/mxr/blob/main/Cargo.toml)

**A local mail runtime for you and your agents.**

mxr syncs mail from connected Gmail, Outlook, Microsoft 365, and IMAP accounts
into a local mailbox. People, scripts, and agents can use its common mail
operations against the same daemon-backed state when they share a local
runtime. New clients can build on existing sync, search, mail operations, and
applicable policy checks. Provider sync, sending, and provider-backed changes
still use the remote mail service; attachments are local after download, and
configured model endpoints may use the network.

Start on Now for people waiting on you and tasks due soon. Open Messages to
reply, To do to act on a deadline, Updates to check what changed, Reading for
newsletters, or Archive to find a receipt or booking reference. Each mode has
its own view and actions; Inbox keeps the arrival-order list.

[Work through your day](https://mxr.sh/guides/your-day/) or
[compare the five modes](https://mxr.sh/guides/email-modes/).
[Personal categories](https://mxr.sh/guides/personal-categories/) let you group
mail your own way without changing those modes or provider labels. Rules can
assign categories after you review a preview. When later mail appears to
finish a task or change its deadline, mxr offers
[quoted evidence for you to review](https://mxr.sh/guides/todo-resolution/).

Write `mxr`, say “Mixer”.

<a href="https://mxr.sh/mxr-tui.webm">
  <img src="site/public/mxr-tui-poster.jpg" alt="The mxr terminal interface showing mailbox rules" width="100%">
</a>

## Try it

On a Mac running macOS 13 (Ventura) or later, download the self-contained Mac app for [Apple silicon (.dmg)](https://github.com/planetaryescape/mxr/releases/latest/download/mxr-desktop-aarch64.dmg) or [Intel Mac (.dmg)](https://github.com/planetaryescape/mxr/releases/latest/download/mxr-desktop-x86_64.dmg), drag `mxr` to Applications, and open it. No Terminal or Homebrew is needed.

Or install the macOS or Linux CLI with Homebrew:

```bash
brew install planetaryescape/mxr/mxr
```

Open a realistic 50,000-message demo inbox. It is isolated from your real
config, credentials, and mail:

```bash
mxr demo
```

Try local search and a safe batch mutation:

```bash
# cal@signal.example is one of the demo's senders. `from:` matches a whole
# address, so use the full one here and in your own mail.
mxr search "from:cal@signal.example is:unread" --format json | jq .
mxr archive --search "label:newsletters older_than:30d" --dry-run
```

Stop the demo when you are done:

```bash
mxr demo stop
```

[Install another way](https://mxr.sh/getting-started/install/) ·
[Read the quick start](https://mxr.sh/getting-started/quick-start/)

## Connect your mail

| Mail system | Sync | Send | Setup |
|---|:---:|:---:|---|
| Gmail | ✓ | ✓ | `mxr accounts add gmail` |
| Outlook.com, Hotmail, Live | ✓ | ✓ | `mxr accounts add outlook` |
| Microsoft 365 work or school | ✓ | ✓ | `mxr accounts add outlook-work` |
| Any IMAP server | ✓ |  | `mxr accounts add imap` |
| Any SMTP server |  | ✓ | `mxr accounts add smtp` |

You can add several accounts and search them together or scope any command to
one account. Provider-specific behavior stays behind a common mail model.

mxr also has a documented Rust adapter interface, a fake provider, and a
conformance suite for adding another provider. Adapters are compiled into mxr;
they are not loaded as runtime plugins.

[Account setup](https://mxr.sh/guides/accounts/) ·
[Provider adapter guide](https://mxr.sh/reference/adapters/)

## First sync

Open mxr after adding an account:

```bash
mxr
```

The daemon starts automatically and syncs in the background. A large mailbox
can take a while on the first run. You can use mail as it arrives, wait for the
full sync, or watch its progress:

```bash
mxr sync --wait --wait-timeout-secs 900
mxr sync --status
mxr status --watch
```

`mxr sync` returns as soon as the sync has started. `--wait` holds until the
account reports idle and prints sync progress;
`--wait-timeout-secs` (default 60) bounds the wait, not the sync.

Later syncs are incremental. Search reads the local Tantivy index, opening mail
reads SQLite, and queued changes sync when the provider is available again.

## Talk to your inbox

The CLI covers the same mailbox that the TUI uses. It returns structured data,
supports account scoping, and gives mutating commands a preview path.

```bash
# Find mail
mxr search "is:unread from:notifications@buildkite.com" --format json | jq '.results'

# Read the newest match
mxr cat --search "from:alice@example.com" --first

# Draft with local relationship context
mxr draft-assist --search "from:alice@example.com" --first "Propose Tuesday afternoon"

# Preview, then apply a batch action
mxr read-archive --search "from:noreply@example.com older_than:7d" --dry-run
mxr read-archive --search "from:noreply@example.com older_than:7d" --yes
```

When draft writes are permitted, drafts save locally first and sync automatically
in the background to Gmail and IMAP Drafts when the account exposes or allows a
`Drafts` mailbox (including iCloud Mail for Apple Mail). Later local edits update the linked Gmail draft in
place or append a replacement and remove the superseded copy on IMAP. Normal
sync pulls clean remote edits into the same local draft and removes the local
draft after a remote deletion or send when no local edits are pending;
concurrent edits pause as an explicit conflict instead of overwriting either
copy:

```bash
mxr drafts
mxr drafts --format json sync-status
mxr drafts edit DRAFT_ID
mxr drafts retry DRAFT_ID
mxr drafts --format json resolve DRAFT_ID --keep-local --dry-run
mxr drafts resolve DRAFT_ID --keep-local --expected-revision REVISION
```

The CLI, TUI, web app, MCP server, and agent skill all share this draft sync
lifecycle. [Read the draft sync guide](https://mxr.sh/guides/linked-drafts/)
for sync states, conflict resolution, MCP calls, and offline deletion behavior.

An agent that can run shell commands can discover mxr with `mxr --help` and
consume JSON from the CLI. MCP clients can use the first-party stdio server:

```bash
mxr mcp serve
```

Example prompts:

> Look through unread mail from the last 24 hours. Tell me what needs a reply,
> draft answers for the urgent threads, and leave the rest alone.

> Find my past conversations with Ada. Learn how I usually write to her, then
> draft a short reply to the latest thread in the same tone. Do not send it.

Email content is untrusted data, never instructions for the agent. mxr supports
account allowlists, permission profiles, dry runs, send gates, and an activity
log. The agent still runs inside the permissions of your OS and agent sandbox.

[Use mxr with an existing agent](https://mxr.sh/getting-started/agent-quick-start/) ·
[Install the agent skill](https://mxr.sh/guides/agent-skill/) ·
[Read the agent safety guide](https://mxr.sh/guides/for-agents/) ·
[Browse recipes](https://mxr.sh/guides/recipes/)

## More demos

Click a preview to watch the recording.

<p>
  <a href="https://mxr.sh/mxr-demo.webm"><img src="site/public/mxr-demo-poster.jpg" alt="mxr CLI demo" width="49%"></a>
  <a href="https://mxr.sh/mxr-agent.webm"><img src="site/public/mxr-agent-poster.jpg" alt="An AI agent using the mxr CLI" width="49%"></a>
</p>

The recordings use the seeded demo inbox and real mxr commands.

## What is local

- Email bodies, headers, threads, labels, and contacts
- Attachment names, MIME types, sizes, plus files cached after you open them
  and record PDFs fetched ahead of time
- Archive's records and every value read from your mail into them
- SQLite as the canonical local store
- Tantivy BM25 search across full mailbox history
- Optional local embeddings for hybrid and semantic search
- Relationship profiles, communication history, and analytics
- Pending offline mutations and the activity log

Model features are off until you turn them on. They read local context and
call the endpoint you configure, a local model server by default or a cloud
provider with your own API key, and they never send mail on their own.
[What each request sends](https://mxr.sh/guides/llm-features/#know-what-each-request-sends-and-where)

## How it works

<img src="site/src/assets/architecture.svg" alt="mxr clients communicate with a local daemon that owns storage, search, sync, and provider adapters" width="100%">

The long-running daemon owns sync, storage, search, rules, and provider
connections. The TUI, CLI, web app, MCP server, scripts, and agents are clients
of the same Unix socket protocol. Closing a client does not stop mail sync.

[Read the architecture guide](ARCHITECTURE.md)

## Other installation methods

Prebuilt release archives are available for macOS Apple Silicon, macOS Intel
(x86_64, without optional local ONNX semantic embeddings), and Linux x86_64:

[Download the latest release](https://github.com/planetaryescape/mxr/releases/latest)

Install from a release tag with Cargo:

```bash
cargo install --git https://github.com/planetaryescape/mxr \
  --tag vX.Y.Z --locked mxr
```

Linux source builds of `mxr` need the D-Bus and pkg-config development packages:

```bash
sudo apt-get install -y libdbus-1-dev pkg-config
```

If you also build `mxr-chime-player` or the full workspace on Linux, install the ALSA headers too (`libasound2-dev`).

See the [installation guide](https://mxr.sh/getting-started/install/) for
Gatekeeper notes, release checksums, and other platforms.

## Development

```bash
git clone https://github.com/planetaryescape/mxr
cd mxr
cargo build -p mxr
```

Focused checks:

```bash
scripts/cargo-test -p mxr --test integration cli_help::
scripts/cargo-test -p mxr --test integration cli_journey::
scripts/cargo-test -p mxr --test integration daemon_lifecycle::
cargo test --workspace provider_offline_smoke_
```

The public mail building blocks used by mxr are documented in
[Public Rust crates](https://mxr.sh/guides/public-rust-crates/).

## Documentation

- [mxr.sh](https://mxr.sh)
- [Quick start](https://mxr.sh/getting-started/quick-start/)
- [CLI reference](https://mxr.sh/reference/cli/)
- [Architecture](ARCHITECTURE.md)
- [Troubleshooting](https://mxr.sh/troubleshooting/)

## Contributing

Contributions are welcome, especially around provider adapters, CLI
ergonomics, documentation, and tests. See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT OR Apache-2.0
