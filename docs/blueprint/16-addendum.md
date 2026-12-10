# mxr — Blueprint Addendum

> This document captures decisions and refinements made AFTER the main blueprint (docs/blueprint/) was finalized. The coding agent should treat these as amendments that override or extend the corresponding blueprint sections.

---

## A001: CLI compose without $EDITOR

**Affects**: 06-compose.md, 09-cli.md

**What was missing**: The blueprint only described the `$EDITOR` flow for composing. It did not account for fully inline CLI compose, which is essential for scripting, automation, and Unix composability.

**The rule**: If `--to` and `--body` (or `--body-stdin`) are both provided, skip `$EDITOR` entirely and go straight to send (with confirmation prompt unless `--yes` is passed). If anything is missing, fall back to opening `$EDITOR` with whatever was provided pre-populated in the frontmatter.

### Full CLI compose syntax

```bash
# Full inline compose (no editor opens)
mxr compose --to "alice@example.com" --subject "Quick update" --body "Deployment is done."

# Multiple recipients
mxr compose --to "alice@example.com,bob@example.com" --cc "carol@example.com" --subject "Update" --body "All good."

# Attach files
mxr compose --to "alice@example.com" --subject "Invoice" --body "Attached." --attach ~/invoice.pdf --attach ~/receipt.png

# Specify which account to send from
mxr compose --from work --to "boss@company.com" --subject "Status" --body "On track."

# Pipe body from stdin
echo "Here are the logs" | mxr compose --to "alice@example.com" --subject "Logs" --body-stdin

# Pipe a file as body
cat report.md | mxr compose --to "alice@example.com" --subject "Weekly report" --body-stdin

# Skip confirmation prompt (for scripts/cron)
mxr compose --to "alice@example.com" --subject "Automated alert" --body "Disk usage at 90%" --yes

# Dry run (show what would be sent without sending)
mxr compose --to "alice@example.com" --subject "Test" --body "Hello" --dry-run

# Partial: pre-populate frontmatter, open editor for the rest
mxr compose --to "alice@example.com"
# Opens $EDITOR with 'to' already filled in, user writes subject + body

# Reply inline without editor
mxr reply MESSAGE_ID --body "Sounds good, let's do it."

# Forward inline without editor
mxr forward MESSAGE_ID --to "bob@example.com" --body "FYI, see below."
```

### Flags

| Flag | Description |
|---|---|
| `--to` | Recipient(s), comma-separated |
| `--cc` | CC recipient(s), comma-separated |
| `--bcc` | BCC recipient(s), comma-separated |
| `--subject` | Subject line |
| `--body` | Message body as string argument |
| `--body-stdin` | Read message body from stdin |
| `--attach` | File path to attach (repeatable) |
| `--from` | Account name to send from (uses default if omitted) |
| `--yes` | Skip confirmation prompt |
| `--dry-run` | Show what would be sent without sending |

### Behavior logic

```
if --to AND (--body OR --body-stdin):
    → Build message from flags
    → If --dry-run: print message summary, exit
    → If --yes: send immediately
    → Else: prompt "Send to alice@example.com? [y/n]"
else:
    → Open $EDITOR with whatever flags were provided
      pre-populated in YAML frontmatter
    → Normal editor compose flow from 06-compose.md
```

### Why this matters

Without inline compose, `mxr compose` is only useful interactively. With it, mxr becomes scriptable:

```bash
# Cron job: daily digest
mxr search "label:alerts date:today" --format json | \
  jq -r '[.[].subject] | join("\n- ")' | \
  mxr compose --to "me@example.com" --subject "Today's alerts" --body-stdin --yes

# CI/CD: notify on deploy
mxr compose --from work --to "team@company.com" \
  --subject "v2.3 deployed" \
  --body "Deployment completed at $(date). All health checks passing." \
  --yes

# Batch: send file to multiple people
for email in alice@ex.com bob@ex.com carol@ex.com; do
  mxr compose --to "$email" --subject "Q1 Report" \
    --body "Please find attached." --attach ~/q1-report.pdf --yes
done
```

This aligns directly with principle #8 (shell hooks over premature plugin systems) and the Unix philosophy of composable tools.

### Decision record

**D025: CLI compose without editor**

**Chosen**: Support fully inline compose via CLI flags, skipping $EDITOR when sufficient flags are provided.

**Why**: A CLI tool that always requires an interactive editor isn't scriptable. Unix tools should work in pipelines, cron jobs, and shell scripts. The $EDITOR flow is the default for interactive use. Flags are the override for scripted use. Both paths produce the same Draft and go through the same send pipeline.

---

## A002: Markdown rendering is invisible to recipients

**Affects**: 06-compose.md

**Clarification needed because**: It was unclear from the blueprint whether recipients would see raw markdown. They do not.

**How it works**: The send pipeline converts the markdown body into a standard multipart email:

- **text/html**: Markdown rendered to proper HTML via comrak. `**bold**` becomes `<strong>bold</strong>`, lists become `<ol>`/`<ul>`, links become `<a>` tags. The recipient's email client renders this as a normal formatted email.
- **text/plain**: The raw markdown as the plain text fallback. Markdown is readable as plain text (lists, paragraphs, links all make sense), so this is fine for plain-text-only clients.

Recipients see a normal email. They have no idea it was written in markdown. This is the same approach used by Fastmail's compose and several other email clients.

---

## A003: Web client feasibility via daemon architecture

**Affects**: 01-architecture.md

**Context**: The question was raised whether the daemon architecture would support a web-based client. The answer was yes, and that client now exists in `crates/web/`.

**How it works**:

```
Browser (React/Svelte/whatever)
    ↓ HTTP / WebSocket
Thin HTTP/WebSocket bridge (axum)
    ↓ Unix socket (existing JSON IPC protocol)
mxr daemon (unchanged)
```

The HTTP server is a dumb proxy: receives REST requests, converts them to the same IPC commands the TUI uses, forwards to daemon, returns JSON response. Every endpoint maps 1:1 to an existing daemon Command. For real-time updates, a WebSocket connection subscribes to the same DaemonEvent stream the TUI listens to.

This is now implemented. The architectural point still stands: daemon-backed IPC made a web client additive rather than architectural churn.

---

## A004: Complete CLI command surface for scriptability

**Affects**: 09-cli.md, 08-tui.md, 14-roadmap.md

**What was missing**: The blueprint's CLI command list only covered read operations (search, export, sync, doctor) and compose. Every mutation that exists as a TUI keybinding was missing from the CLI. If you can do it in the TUI, you should be able to script it from the shell. Otherwise mxr is an interactive tool, not a Unix citizen.

### Complete CLI command reference

This supersedes the command list in 09-cli.md.

#### System & daemon

```bash
mxr                                  # Open TUI (start daemon if needed)
mxr daemon                           # Start daemon explicitly
mxr daemon --foreground              # Foreground mode (systemd/launchd/debugging)
mxr daemon stop                      # Stop running daemon gracefully
mxr daemon status                    # Show daemon status (running/stopped, uptime, connected clients)
mxr doctor                           # Run diagnostics (config, auth, connectivity, index health)
mxr doctor --reindex                 # Rebuild Tantivy index from SQLite
mxr config                           # Show fully resolved configuration
mxr config path                      # Print config file path
mxr version                          # Version info (binary version, build info, data dir)
mxr completions bash|zsh|fish        # Generate shell completions
```

#### Accounts

```bash
mxr accounts                         # List configured accounts with status
mxr accounts show NAME               # Show account details
mxr accounts add gmail               # Interactive Gmail account setup (OAuth2 flow)
mxr accounts add imap                # Interactive IMAP account setup
mxr accounts add smtp                # Interactive SMTP account setup
mxr accounts remove NAME             # Remove an account (with confirmation)
mxr accounts default NAME            # Set default account for compose
mxr accounts reauth NAME             # Re-authenticate (refresh OAuth2 tokens)
mxr accounts test NAME               # Test connectivity (sync + send)
mxr accounts --format json           # Machine-readable account list
```

#### Sync

```bash
mxr sync                             # Sync the default account
mxr sync --all                       # Sync all enabled sync-capable accounts
mxr sync --account NAME              # Sync specific account
mxr sync --status                    # Show sync status per account
mxr sync --history                   # Recent sync log
mxr sync --watch                     # Live sync output
```

#### Reading messages

```bash
mxr cat MESSAGE_ID                   # Print message body (reader mode applied)
mxr cat MESSAGE_ID --raw             # Print body without reader mode
mxr cat MESSAGE_ID --html            # Print original HTML body
mxr cat MESSAGE_ID --headers         # Print full headers + body
mxr cat MESSAGE_ID --all             # Print everything
mxr cat MESSAGE_ID --format json     # Full message as structured JSON
mxr thread THREAD_ID                 # Print full thread (chronological, reader mode)
mxr thread THREAD_ID --format json   # Thread as structured JSON
mxr headers MESSAGE_ID               # Print raw email headers only
```

#### Search

```bash
mxr search "query"                   # Search, output to stdout
mxr search "query" --format table|json|csv|ids
mxr search "query" --limit 50
mxr search "query" --sort relevance|date_asc|date_desc
mxr search "query" --account NAME
mxr search --saved "name"            # Run a saved search
mxr count "query"                    # Count matching messages
```

#### Saved searches

```bash
mxr saved                            # List all saved searches
mxr saved add "name" "query"         # Create
mxr saved delete "name"              # Delete
mxr saved run "name"                 # Execute
mxr saved --format json
```

#### Compose / Reply / Reply-All / Forward

```bash
# Interactive (opens $EDITOR)
mxr compose
mxr reply MESSAGE_ID
mxr reply-all MESSAGE_ID
mxr forward MESSAGE_ID

# Inline (skip $EDITOR — see A001)
mxr compose --to "X" --subject "Y" --body "Z" [--yes] [--dry-run]
mxr reply MESSAGE_ID --body "LGTM" [--yes]
mxr reply-all MESSAGE_ID --body "Agreed" [--yes]
mxr forward MESSAGE_ID --to "X" --body "FYI" [--yes]
```

#### Drafts

```bash
mxr drafts                           # List all drafts
mxr drafts show DRAFT_ID
mxr drafts edit DRAFT_ID
mxr drafts delete DRAFT_ID
mxr drafts push DRAFT_ID              # Explicitly push/update provider draft
mxr drafts sync-status [DRAFT_ID]     # Inspect provider sync state and conflicts
mxr drafts retry DRAFT_ID             # Retry a failed or pending draft sync
mxr drafts --format json resolve DRAFT_ID --keep-local --dry-run
mxr drafts --format json resolve DRAFT_ID --keep-remote --dry-run
mxr drafts resolve DRAFT_ID --keep-local --expected-revision N
mxr drafts resolve DRAFT_ID --keep-remote --expected-revision N
mxr send DRAFT_ID [--yes]
```

#### Single message mutations

```bash
mxr archive MESSAGE_ID
mxr trash MESSAGE_ID
mxr spam MESSAGE_ID
mxr star MESSAGE_ID
mxr unstar MESSAGE_ID
mxr read MESSAGE_ID
mxr unread MESSAGE_ID
mxr label MESSAGE_ID "work"
mxr unlabel MESSAGE_ID "work"
mxr move MESSAGE_ID "archive"
mxr snooze MESSAGE_ID --until tomorrow|monday|weekend|tonight|"2026-03-20"|"2026-03-20 14:00"
mxr unsnooze MESSAGE_ID
mxr unsubscribe MESSAGE_ID [--yes]
mxr open MESSAGE_ID                  # Open HTML in system browser
```

#### Batch mutations via --search

Every single-message mutation also accepts `--search` to operate on all matching messages:

```bash
mxr archive --search "label:newsletters is:read" [--yes] [--dry-run]
mxr trash --search "from:spam@junk.com" --yes
mxr read --search "label:notifications" --yes
mxr label --search "from:boss@work.com" "important"
mxr snooze --search "label:todo is:unread" --until monday
mxr unsubscribe --search "has:unsubscribe label:newsletters -label:keep" --yes
```

Batch operations require `--yes` or interactive confirmation showing count. `--dry-run` shows what would happen.

#### Snooze management

```bash
mxr snoozed                          # List snoozed messages with wake times
mxr unsnooze MESSAGE_ID
mxr unsnooze --all
```

#### Attachments

```bash
mxr attachments MESSAGE_ID
mxr attachments download MESSAGE_ID [INDEX] [--name FILE] [--dir PATH]
mxr attachments open MESSAGE_ID INDEX
```

#### Labels management

```bash
mxr labels
mxr labels create "name" [--color "#hex"]
mxr labels delete "name"
mxr labels rename "old" "new"
```

#### Export

```bash
mxr export THREAD_ID [--format markdown|json|mbox|llm] [--output PATH]
mxr export --search "query" --format mbox > archive.mbox
```

#### Rules

```bash
mxr rules
mxr rules show RULE_ID
mxr rules add "name" --when "query" --then action
mxr rules enable|disable RULE_ID
mxr rules delete RULE_ID
mxr rules dry-run RULE_ID [--after DATE]
mxr rules dry-run --all
mxr rules history [RULE_ID]
```

#### Notification / status

```bash
mxr notify                           # Unread summary (for status bars)
mxr notify --format json
mxr notify --watch                   # Continuous output on new messages
mxr count "query"                    # Just a number
```

### Universal flags

Output commands: `--format table|json|csv|ids`, `--account NAME`, `--limit N`, `--quiet`, `--verbose`

Mutation commands: `--yes`, `--dry-run`, `--search "query"`

Auto-format detection: TTY → table, piped → json. Override with explicit `--format`.

### TUI-to-CLI cross-reference

| TUI | Action | CLI |
|---|---|---|
| `c` | Compose | `mxr compose` |
| `r` | Reply | `mxr reply MESSAGE_ID` |
| `a` | Reply all | `mxr reply-all MESSAGE_ID` |
| `f` | Forward | `mxr forward MESSAGE_ID` |
| `e` | Archive | `mxr archive MESSAGE_ID` |
| `#` | Trash | `mxr trash MESSAGE_ID` |
| `!` | Spam | `mxr spam MESSAGE_ID` |
| `s` | Star | `mxr star/unstar MESSAGE_ID` |
| `I` | Mark read | `mxr read MESSAGE_ID` |
| `U` | Mark unread | `mxr unread MESSAGE_ID` |
| `l` | Apply label | `mxr label MESSAGE_ID "name"` |
| `v` | Move to label | `mxr move MESSAGE_ID "label"` |
| `D` | Unsubscribe | `mxr unsubscribe MESSAGE_ID` |
| `Z` | Snooze | `mxr snooze MESSAGE_ID --until ...` |
| `O` | Open in browser | `mxr open MESSAGE_ID` |
| `E` | Export | `mxr export THREAD_ID` |
| `y` | Summarize thread | `mxr summarize THREAD_ID` |
| `R` | Reader mode | `mxr cat --raw` vs `mxr cat` |
| `/` | Search | `mxr search "query"` |
| `Enter`/`o` | View | `mxr cat MESSAGE_ID` |

### Decision records

**D026**: Durable mail actions go through daemon-backed CLI/IPC surfaces; first-party clients should not bypass the daemon. **D027**: `mxr cat` for reading messages. **D028**: `reply` and `reply-all` are separate commands. **D029**: `mxr attachments` subcommand tree. **D030**: `mxr notify` for status bars. **D031**: `mxr count` for quick counts. **D032**: Auto-format detection (TTY vs pipe). **D033**: `mxr spam` command. **D034**: `mxr open` for browser viewing.

---

## A005: Keybinding scheme — vim-native first, Gmail for email actions

> Superseded by [chapter 35](35-keyboard.md): Gmail and vim keys stay frozen, and custom keys now follow its verb grammar (D163-D172).

**Affects**: 08-tui.md, 12-config.md

**The hierarchy**:
1. **Vim-native first**: Navigation uses vim conventions.
2. **Gmail second**: Email actions use Gmail keyboard shortcuts.
3. **Custom last**: Only invent a keybinding if neither applies.

### Complete revised keybinding map

#### Navigation (vim-native)

```
j / ↓           Move down in list
k / ↑           Move up in list
gg              Jump to top
G               Jump to bottom
Ctrl-d          Half-page down
Ctrl-u          Half-page up
H               Top of visible area
M               Middle of visible area
L               Bottom of visible area
zz              Center current item
Enter / o       Open selected message
Escape          Back / close / cancel
q               Quit current view
/               Search
n               Next search result
N               Previous search result
?               Help
```

#### Email actions (Gmail-native)

```
c               Compose                (Gmail: c)
r               Reply                  (Gmail: r)
a               Reply all              (Gmail: a)
f               Forward                (Gmail: f)
e               Archive                (Gmail: e)
#               Trash                  (Gmail: #)
!               Spam                   (Gmail: !)
s               Star/unstar            (Gmail: s)
I               Mark read              (Gmail: Shift+I)
U               Mark unread            (Gmail: Shift+U)
v               Move to label          (Gmail: v)
l               Apply label            (Gmail: l)
x               Select/check message   (Gmail: x)
```

#### Gmail go-to navigation (`g` prefix)

```
gi              Go to inbox
gs              Go to starred
gt              Go to sent
gd              Go to drafts
ga              Go to all mail
gl              Go to label (picker)
```

Uses same multi-key state machine as `gg`.

#### mxr-specific actions

```
Z               Snooze menu
Ctrl-p          Command palette
R               Toggle reader mode
O               Open HTML in browser
E               Export thread
D               Unsubscribe ("don't subscribe")
Tab             Switch panes
F               Toggle fullscreen
```

#### Attachment handling (in message view)

```
A               Show attachment list
1-9             Select by number
Enter           Download
O               Open with xdg-open
```

### Key changes from original blueprint

| Action | Old | New | Reason |
|---|---|---|---|
| Archive | `a` | `e` | Gmail uses `e` |
| Reply all | `A` | `a` | Gmail uses `a` |
| Trash | `d` | `#` | Gmail uses `#` |
| Unsubscribe | `U` | `D` | `U` is now mark-unread (Gmail) |
| Mark unread | `u` | `U` | Gmail: Shift+U |
| Mark read | implicit | `I` | Gmail: Shift+I |
| Open browser | `o` | `O` | `o` is now open/enter (vim) |

### Multi-select with `x`

`x` toggles selection. When messages are selected, action keys apply to ALL selected. Status bar shows "N selected". `Escape` clears selection.

### Decision records

**D035**: Vim first, Gmail second, custom last. **D036**: Gmail `g` prefix for navigation. **D037**: Multi-select with `x`. **D038**: Archive is `e` not `a`.

---

## A006: Daemon observability — logs, monitoring, diagnostics

**Affects**: 01-architecture.md, 04-sync.md, 09-cli.md, 14-roadmap.md

### Structured logging

Daemon uses `tracing` crate. Output goes to:
1. Log file: `$XDG_DATA_HOME/mxr/logs/mxr.log` (rotated)
2. JSON stderr when configured and owned by an ordinary CLI/foreground daemon;
   background, TUI/demo and stdio/dial-stdio paths stay file-only. Never tracing
   stdout. Raw async-imap/tungstenite TRACE is filtered before either sink.
3. Existing client diagnostics remain separate; the local log CLI does not add
   a daemon subscription protocol.

### CLI observability commands

```bash
mxr logs                             # Tail daemon logs (live)
mxr logs --level warn                # Filter by level
mxr logs --since "1h"                # Time filter
mxr logs --search "gmail"            # Text filter
mxr logs --purge --dry-run           # Preview owned archives and manual event cutoff
mxr logs --format json
mxr status                           # Single-command overview of everything
mxr status --format json
mxr status --watch                   # Live dashboard
mxr events                           # Watch daemon event stream
mxr events --type sync|message|snooze|rule|error|send
mxr events --format json             # JSONL for piping
mxr doctor --check                   # Health check (exit 0 = healthy)
mxr doctor --check --format json
mxr doctor --index-stats
mxr doctor --store-stats
```

### Schema addition: event_log table

```sql
CREATE TABLE IF NOT EXISTS event_log (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    timestamp   INTEGER NOT NULL,
    level       TEXT NOT NULL CHECK (level IN ('error', 'warn', 'info')),
    category    TEXT NOT NULL,
    account_id  TEXT,
    message_id  TEXT,
    rule_id     TEXT,
    summary     TEXT NOT NULL,
    details     TEXT,
    FOREIGN KEY (account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE INDEX idx_event_log_time ON event_log(timestamp DESC);
CREATE INDEX idx_event_log_category ON event_log(category, timestamp DESC);
CREATE INDEX idx_event_log_level ON event_log(level, timestamp DESC);
```

### Logging config

```toml
[logging]
level = "info"
max_size_mb = 250
max_files = 10
stderr = true
event_retention_days = 90
```

These shipped defaults supersede the old 50/5 sketch. `max_size_mb` is per-file
MiB; `max_files` includes active `mxr.log`. The 20-digit numeric archive namespace,
native cross-process lock, bounded record diagnostics and restart/follow/purge
policy are described in the [observability guide](../../site/src/content/docs/guides/observability.md).
Event and sync history is pruned automatically once a day to
`event_retention_days`; `0` keeps everything. Sync history keeps each account's
newest 50 rows. This does not change activity retention.

### TUI status bar enhancement

```
Normal:  [INBOX] 12 unread | personal: synced 2m ago | work: synced 2m ago | reader
Syncing: [INBOX] 12 unread | personal: syncing (47/200)... | reader
Error:   [INBOX] 12 unread | ⚠ work: auth expired | reader
```

### Decision records

**D039**: Structured logging with tracing + event_log table. **D040**: `mxr logs` with filtering. **D041**: `mxr status` single-command overview. **D042**: `mxr events` for real-time stream. **D043**: `mxr doctor --check` for monitoring.

---

## A007: TUI batch operations — vim Visual mode + Gmail select patterns

**Affects**: 08-tui.md, A005 keybinding scheme

### Three selection modes

#### 1. Toggle select (Gmail `x`)
```
x               Toggle select on current message
```

#### 2. Visual line mode (vim `V`)
```
V               Enter visual line mode
j/k             Extend selection
G/gg            Extend to bottom/top
Escape          Cancel, clear selection
```

#### 3. Pattern select (`*` prefix)
```
*a              Select all in current view
*n              Select none (clear)
*r              Select all read
*u              Select all unread
*s              Select all starred
*t              Select all in current thread
```

### Vim count support

`5j` = move down 5. `V 10j` = select 11 messages. Digit presses accumulate before motion key.

### How actions apply to selections

If messages are selected, action keys apply to selection. If none selected, applies to cursor position. Same pattern as vim.

### Configurable batch confirmation

```toml
[behavior]
batch_confirm = "destructive"  # "always" | "destructive" | "never"
```

### Decision records

**D044**: Vim Visual Line mode. **D045**: Pattern select with `*` prefix. **D046**: Vim count support. **D047**: Configurable batch confirmation.

### Decision note, 2026-10-21

- Counts apply in visual line mode only. Digits are the tab keys `1` to `5` everywhere else, so a count outside visual mode would take a key that already opens a tab. Counted `j` and `k` move the range; any other key drops a pending count.
- `behavior.batch_confirm` is not built. Multi-message confirmation stays always on, per the preview rule in `AGENTS.md`: a bulk action shows the messages it will touch before it runs.
- The confirm lists the messages the request will mutate, read from the request itself, in list order. Ids the current list does not show are counted on their own line instead of dropped.

---

## A008: IMAP support promoted to first-party in v1

**Affects**: 03-providers.md, 04-sync.md, 14-roadmap.md, 15-decision-log.md (overrides D015)

### Why this changed

Shipping an open-source, local-first email client where the only sync backend is a proprietary Google API is a contradiction. Target audience disproportionately uses IMAP (Fastmail, Proton Bridge, self-hosted Dovecot, Migadu, etc.). IMAP also validates the provider-agnostic architecture against a genuinely different protocol.

### Implementation details

New crate: `crates/provider-imap/` — implements `MailSyncProvider` only. Send uses existing SMTP adapter.

**Connection management**: `async-imap` crate. Persistent connections with reconnection logic.

**Sync strategy** (layered):
1. **CONDSTORE/QRESYNC (RFC 7162)**: Delta sync via MODSEQ (Fastmail, Dovecot support this)
2. **UID-based polling**: Fallback. Track UIDVALIDITY + UIDNEXT per mailbox.
3. **IDLE (RFC 2177)**: Real-time push notifications.

**Threading**: JWZ algorithm from `In-Reply-To` + `References` headers. Lives in sync crate as shared module.

**Folder → label mapping**: INBOX/Sent/Drafts/Trash/All Mail → system labels. Custom folders → Label { kind: Folder }. IMAP flags → MessageFlags. RFC 6154 SPECIAL-USE for folder detection. Gmail-over-IMAP detects `\\All` / `[Gmail]/All Mail` and uses it as the canonical sync source when available so archived-only Gmail messages remain searchable locally.

**Mutations**: Archive = COPY to Archive + DELETE from source. Star = `\Flagged` flag. Read = `\Seen` flag. Move = COPY + DELETE (or MOVE if RFC 6851 supported).

**Labels vs folders**: Documented honestly. IMAP is folder-based. Applying multiple labels creates copies. Don't pretend IMAP has Gmail-style labels.

**Config**:
```toml
[accounts.fastmail]
name = "Fastmail"
email = "bk@fastmail.com"

[accounts.fastmail.sync]
provider = "imap"
host = "imap.fastmail.com"
port = 993
username = "bk@fastmail.com"
password_ref = "mxr/fastmail-imap"
use_tls = true

[accounts.fastmail.send]
provider = "smtp"
host = "smtp.fastmail.com"
port = 587
username = "bk@fastmail.com"
password_ref = "mxr/fastmail-smtp"
use_tls = true
```

**Roadmap placement**: Phase 2, after Gmail sync is proven. IMAP validates the provider-agnostic model.

### Decision records

**D048**: IMAP promoted to first-party (overrides D015). **D049**: CONDSTORE first, UID fallback, IDLE for push. **D050**: JWZ threading. **D051**: Honest labels vs folders documentation.

---

## A009: Bug reporting and log management

**Affects**: 09-cli.md, 12-config.md, 13-open-source.md

**What was missing**: The blueprint defined logging infrastructure (A006) and issue templates, but no automated diagnostic capture. Users hitting bugs had to manually gather version info, logs, config, sync history, and daemon status — too much friction for good bug reports.

**The rule**: `mxr bug-report` generates a single sanitized diagnostic bundle containing system info, config (redacted), account health, sync history, recent errors, and recent logs. Auto-sanitization removes email addresses, tokens, passwords, API keys, subjects, and body content by default (D073). Users can review before sharing. `--github` opens a pre-filled issue. Text-log defaults are 250 MiB per file and 10 total files; `mxr logs --purge --dry-run` previews manual archive/event cleanup at the configured 90-day cutoff (D074).

**Full specification**: See [18-bug-reporting.md](18-bug-reporting.md).

### Decision records

**D072**: `mxr bug-report` as single diagnostic capture command. **D073**: Automatic log sanitization with opt-out. **D074**: Shipped log defaults (250 MiB/file, 10 total files; 90-day manual event cutoff), superseding the original 250 MB-total sketch.

---

## A010: CLI v1 ship gate

**Affects**: 06-compose.md, 09-cli.md, 03-providers.md, 15-decision-log.md

**What was missing**: The blueprint promised "every TUI action has a CLI equivalent" (D026) and "Pipeable JSON is mandatory," but the alpha CLI shipped with several commands that violated those promises. This addendum records the v1 gate decisions.

**The rule** — CLI v1 requires:

1. **Compose journeys end-to-end.** `mxr compose | reply | reply-all | forward` accept inline `--body` (and `--body-stdin`) and skip `$EDITOR` when given. With `--yes` they send via the daemon's `SendDraft`; without it they save via `SaveDraft` and print the draft id. Reply contexts (PrepareReply / PrepareForward) carry the originating `account_id` and a provider-native `thread_id` hint so the CLI can build a Draft without an extra IPC roundtrip. (D080)

2. **Mutations are local-truth coherent.** Every mutation handler (`archive`, `read-and-archive`, `trash`, `spam`, `star`, `read`, `label`, `move`) reconciles labels in SQLite (`reconcile_label_mutation`) and re-indexes the affected message in Tantivy after provider success. Search results immediately reflect the new state. Reply-all dedupes the configured account address from To/Cc and includes the original recipients. (D081)

3. **`$EDITOR` accepts shell command strings** like `code --wait` or `flatpak run org.gnome.gedit`. We split with `shell-words` and treat the first token as the program; the rest are arguments. An empty `$EDITOR` errors clearly. (D082)

4. **IMAP delete refuses without UIDPLUS.** Bare `EXPUNGE` (RFC 3501) deletes every `\Deleted` message in the mailbox, not just the targeted one. mxr now refuses to expunge unless the server advertises UIDPLUS (RFC 4315). When MOVE is available we route deletes through `UID MOVE` to the configured Trash folder. (D083)

5. **IMAP delta sync detects deletes without QRESYNC.** When neither QRESYNC (RFC 7162) nor CONDSTORE is available, the delta path issues `UID SEARCH ALL` and diffs against the cached UID range to surface server-side deletions. UIDVALIDITY resets still trigger a full mailbox resync. (D084)

6. **`--format json` is uniform.** `accounts`, `sync` (trigger + `--status`), `count`, `config show`, `logs`, plus mutation results all emit stable JSON via the existing `OutputFormat` enum. `mxr config` defaults to printing the resolved config (TOML or JSON); `mxr config edit` opens `$EDITOR`. (D085)

7. **No silently-ignored flags.** `mxr sync --history` is removed (the dedicated `mxr history` subcommand is canonical). `mxr logs --since` is wired to RFC 3339 timestamps and short relative durations (`10m`, `2h`, `1d`). (D086)

8. **Label CRUD is dry-runnable and confirmation-gated.** `mxr labels create|delete|rename` accept `--dry-run`; delete and rename require `--yes` (or an interactive `y/N` prompt) so that scripts cannot accidentally erase user labels. (D087)

9. **Provider-fake is selectable from config.** `[accounts.foo.sync] type = "fake"` and `[accounts.foo.send] type = "fake"` route the daemon to `mxr-provider-fake`. This is the seam used by the binary-level CLI smoke test (`crates/daemon/tests/integration/cli_journey.rs`). (D088)

10. **Default Cargo features exclude semantic-local; release artifacts opt in.** The root `mxr` crate's default feature set is empty so local `cargo build`/`cargo test` stay fast (~1 min vs ~6 min). CI runs both lanes (`Test (fast / no semantic)` and `Test (semantic-local)`). Release builds in `.github/workflows/release.yml` pass `--features semantic-local,web-ui` for `x86_64-unknown-linux-gnu` and `aarch64-apple-darwin`; the embedding model is still fetched lazily at runtime by `mxr semantic enable`. Since `v0.6.297`, Intel mac (`x86_64-apple-darwin`) release artifacts also ship with `--features web-ui` (without `semantic-local` because `ort-sys` has no prebuilt x86_64 macOS binary). (D089, updated in v0.6.297)

### Decision records

- **D080**: Reply / forward / compose go through `SaveDraft`/`SendDraft`; `--yes` sends, default saves a daemon draft and prints its id.
- **D081**: All mutation paths reindex Tantivy after provider success; trash/spam additionally call `reconcile_label_mutation` so label counts and message_labels stay coherent.
- **D082**: `$EDITOR` accepts a shell command string parsed with `shell-words`; vim-style `+N` cursor positioning still applies when the first token matches `vim`/`nvim`/`vi`.
- **D083**: IMAP delete refuses without UIDPLUS; bare `EXPUNGE` is never issued.
- **D084**: IMAP delta sync falls back to `UID SEARCH ALL` + UID-range diff for deletion detection when neither QRESYNC nor CONDSTORE is advertised.
- **D085**: `OutputFormat` is mandatory across read/list/status/mutation surfaces; `mxr config` defaults to `show` (resolved config), with `edit` as an explicit subcommand.
- **D086**: Silently-ignored CLI flags are removed; `--since` is wired.
- **D087**: Label create/delete/rename support `--dry-run` and require `--yes` for destructive operations.
- **D088**: `SyncProviderConfig::Fake` and `SendProviderConfig::Fake` are recognised by the daemon and bind to `mxr-provider-fake`.
- **D089** (updated in `v0.6.297`): `semantic-local` is no longer a default feature; CI runs a fast lane plus a full-feature lane. Release artifacts for Linux x86_64 and macOS aarch64 ship with `--features semantic-local,web-ui` (model still downloaded lazily at runtime); Intel macOS (`x86_64-apple-darwin`) ships with `--features web-ui` only because `ort-sys` lacks prebuilt x86_64 macOS binaries. Notmuch-style `--format-version=N` versioning is intentionally deferred to post-v1.

### v1 shipped/deferred status

- Notmuch-style `--format-version=N` exit codes 20/21 for JSON contract versioning remain deferred.
- IMAP `IDLE` wiring is shipped. `MailSyncProvider::idle_watch` is the provider hook (`crates/core/src/provider.rs:89`), `crates/provider-imap` opens a dedicated RFC 2177 watcher when the server advertises IDLE (`crates/provider-imap/src/lib.rs:1144`, `crates/provider-imap/src/session.rs:469`), and the daemon IDLE loop wakes the account sync loop early (`crates/daemon/src/loops.rs:826`, `crates/daemon/src/loops.rs:990`). Servers without IDLE still poll.
- `Reply-To:` preference is shipped. `mxr-mail-parse` stores `Reply-To:` in `MessageMetadata.reply_to` (`crates/core/src/types.rs:934`, `crates/mail-parse/src/lib.rs:483`), and `prepare_reply` uses the first Reply-To address before falling back to `From:` (`crates/daemon/src/handler/mutations.rs:2383`). A reply to a message the account sent goes to its original recipients, not back to the account (unless the account was the only recipient); the rules live in `crates/daemon/src/handler/reply_recipients.rs`.
- Gmail provider-native reply threading is shipped through provider lookup plus draft cache. When a reply draft lacks `ReplyHeaders.thread_id`, the Gmail provider resolves it from the parent `In-Reply-To` with an `rfc822msgid:` lookup (`crates/core/src/provider.rs:157`, `crates/provider-gmail/src/provider.rs:862`), sends/drafts with Gmail's `threadId` (`crates/provider-gmail/src/client.rs:616`), and the daemon caches the accepted thread id on the local draft (`crates/daemon/src/handler/mutations.rs:3195`, `crates/daemon/src/handler/mutations.rs:3222`). Do not add an `Envelope.provider_thread_id` migration unless real off-thread replies, lookup cost, or quota pressure proves this path insufficient.

---

## A011: Opportunistic semantic and relationship-aware drafting

**Affects**: 05-search.md, 12-config.md, sync-index-lifecycle-audit.md, docs/vision.md

**What changed**: Semantic retrieval is now default-on in configuration, but remains opportunistic platform state. `lexical` is still the default search mode and the immediate correctness path. Relationship memory and humanizer scoring are wired into LLM draft/summarize flows without making them core mail dependencies.

**The rule**:

1. Semantic work must not block core mail workflows. Sync commits SQLite and Tantivy first. Semantic chunking/embedding errors degrade semantic readiness but do not fail sync, send, read, or lexical search.
2. Hybrid/semantic search falls back to lexical ranking when dense retrieval is disabled, unavailable in the binary, empty, or errors. Explain output should state why fallback happened.
3. Relationship context is weak prompt context. Current thread content and explicit user instruction override it. Prompts must not imply familiarity beyond stored known topics, commitments, or summaries.
4. Relationship/user voice/humanizer state stays local-first and inspectable. Contact style, relationship summaries, commitments, and user voice profiles live in SQLite and are exposed through daemon/profile surfaces; generated drafts return humanizer and voice-match metadata.
5. Humanizer detection is deterministic Rust code. Auto-rewrite is a later pipeline layer; detector scoring can run without any LLM.

### Decision records

- **D090**: Semantic config defaults to enabled while `search.default_mode` remains `lexical`; semantic retrieval is opt-in per query mode and graceful on failure.
- **D091**: Relationship profile data may shape draft/summarize prompts only as weak background context, never as invented relationship truth.
- **D092**: Humanizer scoring is a local deterministic quality gate independent of LLM availability.

---

## A012: Runtime identity as a local state boundary

**Affects**: 12-config.md, 18-addendum-oauth.md, web-app.md, docs/guides/http-bridge.md

**What changed**: A developer can be both the author of mxr and a real
user of an installed mxr daemon. A debug build must not share config,
SQLite, Tantivy, sockets, bridge tokens, token files, or non-production
keychain refs with the installed runtime just because the binary name is
the same.

**The rule**:

1. Resolve a runtime identity before opening durable state. Release
   builds default to `mxr`, debug builds default to `mxr-dev`, and demo
   mode uses `mxr-demo`. `MXR_INSTANCE` is the explicit override.
2. Derive config dir, data dir, token dir, socket path, bridge token,
   bridge port, PID files, search indexes, and local model/cache dirs
   from that identity unless an explicit path override is set.
3. Production keeps legacy credential names so installed users retain
   existing credentials. Non-production instances scope IMAP/SMTP
   keychain refs and Gmail OAuth keychain service names to the active
   identity.
4. Every client that can autostart or discover the daemon must preserve
   the same identity. CLI autostart, TUI autostart, `mxr web`, and the
   Vite dev proxy are all part of the boundary.
5. Status surfaces should print the active identity and resolved paths
   so users can verify which runtime they are about to mutate.

### Decision record

- **D093**: Runtime identity is a data boundary. Dev/prod/demo isolation
  includes credentials and bridge files, not just SQLite and socket paths.

---

## A013: Linked provider drafts share one lifecycle

**Affects**: 02-data-model.md, 06-compose.md, CLI, TUI, web, MCP, agent skill

**The rule**: Provider draft sync is local-first and automatic in the background
for Gmail and IMAP accounts that expose or allow `\Drafts` (including iCloud
Mail), with explicit `mxr drafts push` still available. Local edits and deletes
commit to SQLite immediately and queue background provider writes or
`pending_provider_draft_deletions` outbox entries. The first sync stores the
provider draft id and opaque revision beside the local draft; subsequent local
edits update Gmail in place or append-and-replace on IMAP. Normal account sync
pulls clean remote changes into the same local `DraftId` and removes a clean
local row after a remote deletion or send, while concurrent edits pause in
`conflicted` state for explicit `keep_local` or `keep_remote` resolution.
Every client uses daemon IPC instead of implementing its own lifecycle.

Gmail needs no content diff: its draft id identifies the stable resource and
the nested message id identifies its current revision.

### Decision record

- **D094**: A linked local/provider draft is one logical resource. Provider
  revision replacement and deletion reconcile through normal sync; local
  mutation is provider-first when losing the local row would be destructive.
  *Superseded in part by migration 122 (v0.6.293, PR 1154)*: draft sync is now
  automatic in the background across Gmail and IMAP (when the server exposes or
  allows `\Drafts`, including iCloud Mail), local edits and deletes commit
  immediately to SQLite with a durable `pending_provider_draft_deletions`
  queue, provider draft CRUD runs on `MailSyncProvider` separately from send
  permission, and concurrent local and remote edits pause in `conflicted` state
  for explicit `keep_local` or `keep_remote` resolution instead of overwriting.

---

## End of addendum

Any future refinements should be appended above this section as A013, A014, etc. following the same format.
