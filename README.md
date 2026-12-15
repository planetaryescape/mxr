# mxr

mxr (say “Mixer”) syncs your existing email accounts to your computer and gives
your scripts, apps and agents a local API for that mail. You keep your address
and provider. mxr does not host mail or deliver it for your domain.

## Try it with sample mail

On macOS or Linux, you need [Homebrew](https://brew.sh/) for this install
and [jq](https://jqlang.org/) for the search. You can also
[install a binary or the Mac app](https://mxr.sh/getting-started/install/).
No email account is required. Changing the sample size resets an existing demo.

```bash
brew install planetaryescape/mxr/mxr jq
mxr demo --messages 2000 --no-tui
```

When the demo is ready, use [jq](https://jqlang.org/) to list failed GitHub Actions runs.

```bash
mxr search 'from:notifications@github.com subject:failed' --format json | jq -r '.results[].subject'
```

```text
[acme/api] Run failed: CI - main (9f8e7d6)
[acme/api] Run failed: CI - main (a1b2c3d)
```

Run `mxr` to read those messages in the terminal. Later commands use the demo
profile until you stop it.

```bash
mxr demo stop
```

## Build something that reads your mail

The [Raycast extension](https://www.raycast.com/bhekanik/mxr) has a command called
[Copy Latest Code](apps/raycast/src/copy-code.ts). It asks the
[HTTP bridge](apps/raycast/src/bridge/mail.ts) for recent codes and copies
a current one. The daemon handles provider sync and
[code extraction](crates/daemon/src/handler/codes.rs).
The extension needs no Gmail, Outlook or IMAP integration of its own.

| If you want to… | Start here |
| --- | --- |
| Search mail from a script | [Query syntax](https://mxr.sh/guides/search/) and [JSON output](https://mxr.sh/reference/json-output/) |
| Write a client | [HTTP bridge](https://mxr.sh/reference/bridge/) and [API routes](https://mxr.sh/reference/api-explorer/) |
| Let an agent prepare a reply | [Agent setup](https://mxr.sh/getting-started/agent-quick-start/), [MCP tools](https://mxr.sh/reference/mcp/) and [CLI skill](packaging/agent-skill/mxr/SKILL.md) |
| Review a batch before applying it | [Automation contract](https://mxr.sh/guides/automation-contract/) |
| Work through your own inbox | [Connect an account](https://mxr.sh/getting-started/quick-start/) and [use the five modes](https://mxr.sh/guides/email-modes/) |

The terminal, web and Mac clients share the daemon's mailbox. Messages
groups conversations by person. Todos collects tasks. Notices groups
notifications. Newsletters and Records keep your reading and receipts in reach.
Each client has its own permissions.

Local search covers what has synced so far. Sending, syncing changes and
fetching uncached attachments need a connection. If you give an external
agent access, its host can receive mail content.
Read about [privacy and storage](https://mxr.sh/guides/security-and-privacy/).

## Check a fresh clone

You need Git, Node.js 24 or later and HTTPS access to GitHub. This check
uses Node's built-in modules. It needs no package install, database, Docker,
SSH key, mailbox credentials or `.env` file.

```bash
git clone https://github.com/planetaryescape/mxr.git
cd mxr
node scripts/check-readmes.mjs
```

This verifies local documentation links and command targets. It does not
build the product or run integration tests. For Rust, use the
[build prerequisites and scoped tests](CONTRIBUTING.md). Cargo writes to
`target-cli/` by default. The web app, Raycast extension and docs site
each have their own npm lockfile. The [web app](apps/web/package.json)
pulls [reader v0.1.3](https://github.com/planetaryescape/reader/tree/v0.1.3)
from GitHub.

## Find the right source

- [Architecture](ARCHITECTURE.md) traces a request from client to provider.
- [Project docs](docs/README.md) separate current guides from design history.
- [Contributor guide](CONTRIBUTING.md) explains checks and pull requests.
- [Agent instructions](AGENTS.md) list development constraints.
- [Troubleshooting](https://mxr.sh/troubleshooting/) covers installation and sync.

## License

[MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE)
