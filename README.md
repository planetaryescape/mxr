# [![mxr. Make your email programmable.](site/public/og.png)](https://mxr.sh/)

<p align="center">
  <a href="https://mxr.sh/#film">Watch the video</a> ·
  <a href="https://mxr.sh/#demo">Try it online</a> ·
  <a href="https://mxr.sh/getting-started/install/">Install</a> ·
  <a href="https://mxr.sh/#clients">Apps</a> ·
  <a href="https://www.raycast.com/bhekanik/mxr">Raycast</a> ·
  <a href="https://mxr.sh/reference/api-explorer/">API</a>
</p>

Build software on top of your email without writing a sync engine or search
index. mxr (say "Mixer") is local-first email infrastructure that syncs Gmail,
Outlook, IMAP, JMAP and POP3 to your computer and exposes your mailbox over
HTTP, SSE, direct IPC, CLI and MCP. Use the built-in CLI, terminal UI, Mac app,
[iOS app](clients/ios/README.md) and Raycast extension, or build your own client
with the [TypeScript, Rust, Swift and Blood SDKs](sdks/README.md). You keep
your address. Your provider still hosts your mail.

Like PostgreSQL for databases, mxr gives you one local engine, built-in clients
and an open local protocol for custom tools. Opinionated workflow modules
(email modes, snooze, reminders, screener, deliveries, relationships and
assistant) are on by default and can be turned off in
[config](https://mxr.sh/reference/config/#optional-workflow-modules) when you
want a bare mail runtime.

[![Watch the mxr launch video on mxr.sh (2:36).](site/public/videos/mxr-launch.jpg)](https://mxr.sh/#film)

[Watch the video on mxr.sh (2:36)](https://mxr.sh/#film)

## Find two failed builds in 2,000 sample messages

Try mxr without connecting an account. This example uses
[Homebrew](https://brew.sh/) on macOS or x86_64 Linux with glibc 2.39 or later.
Changing the message count resets an existing demo.

```bash
brew install \
  planetaryescape/mxr/mxr
mxr demo \
  --messages 2000 --no-tui
mxr search \
  'subject:"Run failed"'
```

Look for two GitHub Actions alerts for `acme/api`. The builds for commits
`9f8e7d6` and `a1b2c3d` both failed on `main`.

<details>
<summary>See which messages mxr would archive</summary>

Pipe the matching message IDs into `mxr archive`. With `--dry-run`,
both messages stay in the inbox.

```bash
mxr search --format ids \
  'subject:"Run failed"' |
  mxr archive --dry-run
```

[Review a batch before you apply it](https://mxr.sh/guides/automation-contract/)

</details>

<details>
<summary>Print just the subjects with jq</summary>

Only this example needs [jq](https://jqlang.org/). It reads the
[JSON output](https://mxr.sh/reference/json-output/) and prints one subject per line.

```bash
mxr search --format json \
  'subject:"Run failed"' |
  jq -r '.results[].subject'
```

```text
[acme/api] Run failed: CI - main (9f8e7d6)
[acme/api] Run failed: CI - main (a1b2c3d)
```

</details>

Run `mxr` to read the messages in your terminal. Press <kbd>q</kbd> to quit.
The CLI uses sample mail until you stop the demo.

```bash
mxr demo stop
```

[Connect an account](https://mxr.sh/getting-started/quick-start/#2-add-your-account) ·
[Downloads](https://mxr.sh/getting-started/install/#pre-built-binaries) ·
[Troubleshooting](https://mxr.sh/troubleshooting/)

## mxr finished first in 499 of 500 searches

We ran five queries 100 times each on one Gmail account with over 100,000
messages. The mxr CLI and [gog](https://gogcli.sh/) returned the same set
of ten message IDs in every round.

| CLI | Median | 95th percentile |
| --- | ---: | ---: |
| mxr | 62.7 ms | 172.4 ms |
| gog | 371.4 ms | 692.8 ms |

mxr searched a warm local index. gog called Gmail over the network.
We timed mxr 0.6.306 and gog 0.34.1 on an Apple M3 Max after sync and indexing.

[How we tested](https://mxr.sh/guides/search/#gmail-message-search) ·
[Gmail MCP thread results](https://mxr.sh/guides/search/#gmail-thread-search) ·
[Raw totals](docs/research/gmail-search-2026-12-13.json)

## Read both alerts in Raycast

[Open the demo inbox in Raycast](clients/raycast/README.md#try-it-with-sample-mail).
Search for `from:notifications@github.com subject:failed` and press
<kbd>⌘D</kbd> to read each alert beside the results.

[![Raycast shows both GitHub alerts beside the failed run for commit 9f8e7d6.](clients/raycast/media/search.jpg)](clients/raycast/README.md#try-it-with-sample-mail)

The [Raycast extension](https://www.raycast.com/bhekanik/mxr) uses the
same local API you can build on. Its
[Copy Latest Code](clients/raycast/src/copy-code.ts) command asks the
[HTTP bridge](clients/raycast/src/bridge/mail.ts) for a current sign-in code.
The mxr daemon syncs mail and [extracts the codes](core/daemon/src/handler/codes.rs).

## One mailbox for your apps and scripts

The Mac app, web app and terminal share the same [five mail modes](https://mxr.sh/guides/email-modes/).
Read conversations in Messages and check build alerts in Notices.
Use Todos for deadlines, Newsletters for reading and Records for receipts.

| What you want to do | Where to start |
| --- | --- |
| See who needs a reply and which tasks are due | [Now](https://mxr.sh/guides/your-day/) and [Raycast widgets](https://mxr.sh/guides/raycast/#add-widgets-to-root-search) |
| Find receipts or group alerts by sender | [Search syntax](https://mxr.sh/guides/search/) and [CLI options](https://mxr.sh/reference/cli/search/) |
| Build a client for all your accounts | [SDKs](sdks/README.md), [HTTP bridge](https://mxr.sh/reference/bridge/) and [API explorer](https://mxr.sh/reference/api-explorer/) |
| Let an agent draft a reply for review | [Agent setup](https://mxr.sh/getting-started/agent-quick-start/), [MCP tools](https://mxr.sh/reference/mcp/) and [CLI skill](packaging/agent-skill/mxr/SKILL.md) |

You can search synced mail offline. Sending mail, syncing changes
and fetching uncached attachments need a connection. By default, mxr fetches an
attachment when you open it. To keep all attachments on your machine, set
[`general.auto_download_attachments`](https://mxr.sh/reference/config/#auto_download_attachments).
If you give an external
agent access, its host can receive mail content.
[Read about privacy and storage](https://mxr.sh/guides/security-and-privacy/).

## Check a fresh clone

You need Git, Node.js 24 or later and HTTPS access to GitHub. The check
uses only Node's built-in modules. You can run it without a mailbox,
a database, Docker, an SSH key or a `.env` file.

```bash
git clone https://github.com/planetaryescape/mxr.git
cd mxr
node scripts/check-readmes.mjs
```

This checks local documentation links and command targets. To build mxr
or run tests, follow the [contributor guide](CONTRIBUTING.md).

<details>
<summary>Find your way around the source</summary>

[Architecture](ARCHITECTURE.md) traces a request from client to provider.
[Core crates](core/README.md) hold the daemon, providers, storage, search and terminal tools.
[SDKs](sdks/README.md) cover the Rust, TypeScript, Swift and Blood client packages.
[Clients](clients/README.md) hold the web, desktop, iOS, Raycast and Blood apps.
[Project docs](docs/README.md) separate current guides from design history.
[Agent instructions](AGENTS.md) list development constraints.

Cargo writes to `target-cli/` by default. The web app, Raycast extension
and docs site each have their own npm lockfile. The
[web app](clients/web/package.json) pulls
[reader v0.1.3](https://github.com/planetaryescape/reader/tree/v0.1.3)
from GitHub.

</details>

## License

[MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE)
