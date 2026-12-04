# mxr — Bug Reporting Addendum

> This document covers log storage, the `mxr bug-report` command, and the workflow for users to capture diagnostics and open issues. Builds on top of the logging infrastructure defined in A006 (16-addendum.md).

---

## Log storage recap (from A006)

Logs go to two places:

1. **Text log file**: `<data_dir>/logs/mxr.log` for the active runtime identity.
   Shipped defaults are 250 MiB per file and 10 files including active, not the
   original 50/5 sketch. Structured tracing output; level defaults to `info`.

2. **event_log SQLite table**: Structured, queryable events (sync completions, errors, rule executions, snooze events). Kept 90 days by default: a daemon prune runs once a day and deletes older rows (`logging.event_retention_days`; `0` keeps everything).

Both are on disk, both survive daemon restarts. The text log captures configured debug/trace events except raw `async_imap` TRACE traffic, which can contain passwords and full message bodies. The event_log captures significant events at info level and above in a structured, queryable format.

---

## The problem

When a user hits a bug, you need:
- mxr version and build info
- OS and architecture
- Rust version (if built from source)
- Config (sanitized, no credentials)
- Account setup (provider types, not emails)
- Recent logs around the time of the issue
- Daemon status
- Sync history
- Index and store health
- Terminal info (for TUI rendering bugs)

Asking users to manually gather all this is friction that kills bug reports. One command should bundle everything.

---

## `mxr bug-report`

A single command that generates a sanitized diagnostic bundle ready to paste into a GitHub issue or attach as a file.

```bash
mxr bug-report
```

Output:

```
Generating bug report...

⚠ The report has been automatically sanitized:
  - Email addresses replaced with [REDACTED_EMAIL]
  - OAuth tokens and passwords removed
  - API keys removed
  - Message subjects and body content removed
  - File paths anonymized to relative paths

Please review before sharing: /tmp/mxr-bug-report-2026-03-18-019cfe3d-f800-7b2a-9f11-2a3b4c5d6e7f.md

Options:
  - Open in $EDITOR to review:  mxr bug-report --edit
  - Copy to clipboard:          mxr bug-report --clipboard
  - Open GitHub issue:          mxr bug-report --github
  - Print to stdout:            mxr bug-report --stdout
```

### What the report contains

```markdown
# mxr Bug Report

## System
- mxr version: 0.1.0 (built 2026-03-15, commit a1b2c3d)
- OS: Linux 6.8.0-45-generic (Ubuntu 24.04)
- Architecture: x86_64
- Terminal: foot 1.18.0 (TERM=foot-extra)
- Shell: zsh 5.9
- $EDITOR: nvim 0.10.2
- Rust: 1.82.0 (if built from source, otherwise "pre-built binary")

## Configuration
- Accounts: 2 configured
  - Account "personal": sync=gmail, send=gmail
  - Account "work": sync=gmail, send=smtp
- Sync interval: 60s
- Reader mode: enabled
- AI features: disabled
- Search engine: tantivy (24,871 docs, 45 MB)
- Store: 52 MB (SQLite WAL mode)

## Daemon Status
- Status: running
- Uptime: 3d 4h 12m
- PID: 12345
- Connected clients: 1

## Account Health
- personal: last sync 2m ago, OK, 12 unread
- work: last sync 2m ago, OK, 3 unread
- Snoozed: 5 messages

## Recent Sync History (last 10)
| Time | Account | Status | Messages | Duration |
|---|---|---|---|---|
| 2026-03-18 09:45 | personal | success | 3 | 1.2s |
| 2026-03-18 09:45 | work | success | 0 | 0.8s |
| 2026-03-18 09:44 | personal | success | 0 | 0.6s |
| ... | ... | ... | ... | ... |

## Recent Errors (last 20)
| Time | Category | Message |
|---|---|---|
| 2026-03-17 14:22 | sync | Rate limited by Gmail API, retrying in 60s |
| 2026-03-16 03:15 | auth | Token refresh failed, re-authenticated |

## Recent Logs (last 100 lines)
```
2026-03-18T09:45:12.345Z INFO  mxr_sync: Sync started account=personal
2026-03-18T09:45:12.890Z INFO  mxr_sync: Delta sync: 3 new, 0 deleted, 1 label change
2026-03-18T09:45:13.012Z INFO  mxr_search: Indexed 3 documents
2026-03-18T09:45:13.045Z INFO  mxr_sync: Sync completed account=personal duration=1.2s
...
```

## User Description
[Please describe the bug here]

## Steps to Reproduce
[Please describe how to reproduce]

## Expected Behavior
[What did you expect to happen?]

## Actual Behavior
[What actually happened?]
```

### Sanitization rules

This is critical. Users should feel safe sharing the report without manually redacting. The sanitizer runs automatically:

| Data | Action |
|---|---|
| Email addresses | Replaced with `[REDACTED_EMAIL]` |
| OAuth tokens | Completely removed |
| Passwords / password_ref values | Completely removed |
| API keys | Completely removed |
| Email subjects in logs | Replaced with `[REDACTED_SUBJECT]` |
| Email body content in logs | Replaced with `[REDACTED_BODY]` |
| Message IDs | Kept (they're opaque UUIDs, not sensitive) |
| File paths | Anonymized to relative paths (`~/...`) |
| Account names | Kept (user-chosen display names, not sensitive) |
| Provider types | Kept (gmail, imap, smtp — not sensitive) |
| Server hostnames | Kept (e.g., `imap.fastmail.com` — needed for debugging) |
| IP addresses | Replaced with `[REDACTED_IP]` |
| Label names | Kept (useful for debugging label sync issues) |

The sanitizer errs on the side of over-redacting. Better to remove something useful than to leak something private. Users can always add back context manually in the issue description.

```rust
pub struct BugReportSanitizer;

impl BugReportSanitizer {
    pub fn sanitize(text: &str) -> String {
        let text = Self::redact_emails(text);
        let text = Self::redact_tokens(text);
        let text = Self::redact_passwords(text);
        let text = Self::redact_api_keys(text);
        let text = Self::redact_subjects(text);
        let text = Self::redact_bodies(text);
        let text = Self::redact_ips(text);
        let text = Self::anonymize_paths(text);
        text
    }
}
```

### CLI flags

```bash
mxr bug-report                    # Generate report, save to temp file, show path
mxr bug-report --edit             # Generate and open in $EDITOR for review before sharing
mxr bug-report --stdout           # Print to stdout (for piping)
mxr bug-report --clipboard        # Copy to clipboard (via xclip/pbcopy)
mxr bug-report --github           # Open browser to new GitHub issue with report pre-filled
mxr bug-report --output ~/report.md  # Save to specific path
mxr bug-report --verbose          # Include debug-level logs (last 500 lines instead of 100)
mxr bug-report --full-logs        # Include ALL logs from today (can be large)
mxr bug-report --no-sanitize      # Skip sanitization (user's choice, warned about risks)
mxr bug-report --since "2h"       # Only include logs from the last 2 hours
```

Shipped file and stream guarantees (verified in `crates/cli/src/commands/bug_report.rs`):

- Default temp files use the full UUIDv7 (`mxr-bug-report-YYYY-MM-DD-<uuid>.md`) and open with `create_new(true)` so concurrent runs never collide or overwrite an existing file.
- On Unix, both default temp files and explicit `--output` files are set to mode `0600` (owner read/write only).
- When `--stdout` is combined with `--output`, `--edit`, `--clipboard`, or `--github`, the `Bug report saved to ...` status line goes to `stderr` rather than mixing with the Markdown report on `stdout` (note that `--edit` launches the configured editor, falling back to `$EDITOR` and then `vi`, with inherited stdio).

### `--github` flag

Opens the browser to a pre-filled GitHub issue URL:

```
https://github.com/planetaryescape/mxr/issues/new?template=bug_report.yml&body=URLENCODED_REPORT
```

There's a URL length limit (~8000 chars for most browsers). If the report exceeds this, fall back to:

1. Save report to temp file
2. Open the new issue page without pre-fill
3. Print: "Report saved to /tmp/mxr-bug-report-xxx.md — please paste it into the issue"

### GitHub issue template

The repo should have an issue template that matches the bug report format:

```yaml
# .github/ISSUE_TEMPLATE/bug_report.yml
name: Bug Report
description: Report a bug in mxr
labels: [bug]
body:
  - type: textarea
    id: report
    attributes:
      label: Bug Report
      description: |
        Paste the output of `mxr bug-report --stdout` below,
        or describe the issue manually.
      placeholder: |
        Run `mxr bug-report --stdout` and paste the output here,
        or describe the bug manually.
    validations:
      required: true

  - type: textarea
    id: description
    attributes:
      label: Description
      description: What happened? What did you expect?
    validations:
      required: true

  - type: textarea
    id: reproduce
    attributes:
      label: Steps to Reproduce
      description: How can we reproduce this?
    validations:
      required: true

  - type: textarea
    id: additional
    attributes:
      label: Additional Context
      description: Screenshots, additional logs, related issues, etc.
    validations:
      required: false
```

---

## Log retention and disk usage

Users should understand how much disk space logs consume and how to manage them.

### Defaults

| Storage | Default retention | Default max size |
|---|---|---|
| Text log files | 10 total including active | 250 MiB each (2,500 MiB named-file cap) |
| event_log table | 90 days, pruned daily (`logging.event_retention_days`; `0` keeps forever) | Age-bounded only; no size cap |
| sync_log | Same 90-day cutoff, pruned daily, except each account's newest 50 rows, which are always kept | Age-bounded only; no size cap |
| unsubscribe_receipts | Kept until the message is deleted | One row per message an unsubscribe was confirmed for, or has in flight; a stale in-flight claim expires after 10 minutes; never pruned by `mxr logs --purge` |

Purging event_log does not affect unsubscribe safety. mxr checks
`unsubscribe_receipts`, not event_log, before it sends an unsubscribe. Once an
unsubscribe is confirmed, mxr does not send it again. A failed attempt releases
its claim, so a retry can send again; if the first attempt did reach the sender,
the sender gets a second unsubscribe. A claim left by an attempt that stopped
expires after 10 minutes. A receipt holds only the message id, account, method
and time, and is removed when its message or account is deleted. A send whose
confirmation cannot be written stays marked for those 10 minutes and then expires,
so a retry after that can send again.

### Pruning

The daemon prunes `event_log` and `sync_log` once a day, about a minute after
startup and then every 24 hours, reading `logging.event_retention_days` on each
pass. The cutoff is that many days before now, in Unix seconds. Both tables store
seconds; the activity log is in milliseconds and has its own policy.

- `event_log`: rows older than the cutoff go, except the newest "Lexical index
  rebuilt" row. `mxr doctor` shows when the index was last rebuilt from that row,
  and no other row records it.
- `sync_log`: rows older than the cutoff go, except each account's newest 50 rows
  (by start time, then id). Doctor's sync history reads that same window, so a
  rarely syncing account keeps the history doctor needs.
- Deletes run in batches of 5,000 rows, so the writer is released between them.
- Unsubscribe receipts are in their own table and are never pruned.

`mxr logs --purge` runs the same selection on demand. Its `--dry-run` counts the
same rows without deleting.

### User control

```toml
# file printed by `mxr config path`
[logging]
level = "info"
max_size_mb = 250
max_files = 10
stderr = true
event_retention_days = 90
```

```bash
# Check disk usage
mxr doctor --store-stats
# Output includes: database_size_bytes, log_size_bytes (active mxr.log only),
# log_total_bytes (active file plus rotated archives), and the account count

# Preview, then manually purge owned archives, old event rows and old sync rows
mxr logs --purge --dry-run --format json
mxr logs --purge --format json
```

The active file, `.mxr-log.lock`, unknown filenames, symlinks and recent owned
archives are excluded. There is no `--before` or `--all` purge flag. See the
[observability guide](../../site/src/content/docs/guides/observability.md) for
the exact owned filenames, 64 KiB record bound, zero-cap errors, reduced-cap
startup behavior, output ownership and rotation-aware follow limits.

---

## Decision records

**D072: `mxr bug-report` as a single diagnostic capture command**

**Chosen**: One command that generates a sanitized, comprehensive diagnostic bundle: system info, config (redacted), account health, sync history, recent errors, recent logs, and placeholder sections for user description.

**Why**: Bug reports with insufficient information waste everyone's time. Most users won't manually gather version info, check sync logs, and inspect daemon state. One command captures everything needed for diagnosis. Auto-sanitization means users can share without fear of leaking credentials or email content. The `--github` flag reduces friction to the absolute minimum: run command, paste, submit.

**D073: Automatic log sanitization with opt-out**

**Chosen**: All bug reports are auto-sanitized by default. Email addresses, tokens, passwords, API keys, subjects, and body content are redacted. Users can override with `--no-sanitize` if they choose.

**Why**: Trust is critical. If users fear that sharing a bug report might expose their email content or credentials, they won't report bugs. Auto-sanitization makes the safe choice the default. The sanitizer over-redacts intentionally. Users can always add back context they're comfortable sharing in the issue description.

**D074: Log retention defaults — shipped configuration supersedes the original sketch**

**Current**: Preserve shipped 250 MiB/file, 10 total files and stderr=true. The
historical 50 MiB/five-file total is not the runtime contract. The 90-day cutoff
for event and sync history is applied automatically each day (D151).

**Why**: Preserve the shipped configuration while making its limits effective. The default named-file budget is 2,500 MiB; users with less disk space can reduce the file size or count. Operational history is bounded by age so the database does not grow without limit.
