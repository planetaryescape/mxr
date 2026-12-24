---
title: IMAP / SMTP setup
description: Connect any email provider to mxr using IMAP for sync and SMTP for sending.
---

IMAP and SMTP are first-party adapters in mxr, shipped alongside Gmail. Any email provider that supports IMAP and SMTP works: Fastmail, ProtonMail (with Bridge), Outlook, Yahoo, your company's Exchange server, self-hosted Dovecot, anything.

They sync into the same local runtime and IPC surface as Gmail accounts. The daemon still speaks the internal mxr model; IMAP folder semantics are handled in the adapter.

For Gmail-over-IMAP, mxr detects Gmail's All Mail folder (`\\All`, `[Gmail]/All Mail`, or `[Google Mail]/All Mail`) and uses it as the canonical sync source when available. Archived Gmail messages are messages without `INBOX`, so syncing All Mail prevents archived-only mail from disappearing from local search. When the server advertises `X-GM-EXT-1` and exposes All Mail, archive, label, unlabel, move, and spam mutations update Gmail labels directly through `X-GM-LABELS` and update local label membership immediately. Moving a message to `TRASH` through label or move mutations is rejected. Use `mxr trash` instead. When the server advertises `CONDSTORE`, delta syncs also use `CHANGEDSINCE` to apply reads, stars, and archives made in Gmail to already-synced mail without splitting threads. Moving mail to Trash or Spam in Gmail removes it from All Mail, and mxr does not delete local rows from an All Mail listing alone while Trash and Spam are not synced. Non-Gmail IMAP servers sync their normal folders and map archive and move operations to provider folder operations. For archive and trash, mxr checks optional `archive_folder` and `trash_folder` overrides in `[accounts.<name>.sync]` first, then RFC 6154 special-use flags (`\Archive`, `\Trash`), then common folder aliases such as `Archive`, `Archives`, `Trash`, `Deleted`, `Deleted Items`, `Deleted Messages`, and `Bin`. If no Archive or Trash folder exists and the server supports `MOVE` or `UIDPLUS`, mxr attempts to create the folder before moving the message. If the server refuses folder creation, mxr returns a typed `unsupported` error instead of dropping or expunging the message. Archiving a message that is already outside `INBOX` is a no-op. IMAP message IDs derive from `X-GM-MSGID` when present or from the normalized RFC 5322 `Message-ID` header (falling back to `mailbox:uid` when neither is available), so moving a message with a stable header ID between folders keeps the same local `MessageId` for undo, open views, and `mxr cat <id>`. Drafts saved on IMAP accounts that expose or allow an RFC 6154 `\Drafts` mailbox (including iCloud Mail) also sync automatically to the server; see [Sync drafts with Gmail and Apple Mail](/guides/linked-drafts/). The first sync fetches the newest INBOX mail first, 500 messages at a time, then the other folders from newest to oldest, so recent mail is searchable while older mail is still arriving.

Later delta syncs stay bounded too. On non-Gmail IMAP accounts, a newly discovered non-empty folder hands off to the same newest-first 500-message backfill instead of loading the whole folder in one delta. Across all folders, each delta sync shares a 500-message page budget and fetches message bodies in 100-UID chunks. `CONDSTORE` (`CHANGEDSINCE`) walks and known-`UIDNEXT` new-mail bursts discover UIDs in windows of up to 32,000 UIDs, while `QRESYNC` paginates the changed UID set returned by `SELECT (QRESYNC)` across ticks. Folders whose `SELECT` reply omits `UIDNEXT` use `UID SEARCH ALL` to discover existing UIDs and then fetch only unsynced message bodies in bounded pages instead of fetching the entire folder at once.

## Find the server settings

You usually need only your email address and password. The web, desktop and terminal setup look up the servers when you enter the address. To see what mxr finds without adding an account:

```bash
mxr accounts discover you@example.com
```

mxr knows the common providers. For other domains it checks DNS, settings published by the domain, and Mozilla's Thunderbird settings database. It sends only the domain, never your address. If it finds nothing, use the servers your provider lists.

`mxr accounts add imap` uses the same lookup when you leave out `--imap-host`.

## Add an IMAP/SMTP account

The shortest path is `mxr accounts add`. It writes the config entry, stores the password on disk in `secrets.toml`, and runs an authentication round-trip before saving anything:

```bash
# Interactive — prompts for host, port, username, password
mxr accounts add imap
mxr accounts add smtp

# Combined IMAP + SMTP — one call, both sides
MXR_IMAP_PASSWORD="$WORK_IMAP_PW" MXR_SMTP_PASSWORD="$WORK_SMTP_PW" \
  mxr accounts add imap-smtp \
    --account-name work \
    --email you@example.com \
    --imap-host imap.fastmail.com --imap-username you@example.com \
    --smtp-host smtp.fastmail.com --smtp-username you@example.com

# Or split — useful when sync and send live on different servers
MXR_IMAP_PASSWORD="$WORK_IMAP_PW" mxr accounts add imap \
  --account-name work \
  --imap-host imap.fastmail.com \
  --imap-username you@example.com

MXR_SMTP_PASSWORD="$WORK_SMTP_PW" mxr accounts add smtp \
  --account-name work \
  --smtp-host smtp.fastmail.com \
  --smtp-username you@example.com
```

Passwords resolve in this order: the `--imap-password` / `--smtp-password` flag (if present and stdin is not a TTY), then the `MXR_IMAP_PASSWORD` / `MXR_SMTP_PASSWORD` environment variables, then an interactive prompt. Pass the env-var form when scripting to keep secrets out of shell history. The credential is written to `<config_dir>/secrets.toml` (a plaintext file at mode `0600`, keyed by `password_ref` + username) — never to `config.toml`. See [Where credentials live](/guides/security-and-privacy/#where-credentials-live) for the disk-first storage model and its tradeoff.

If a password ever goes stale (provider rotated it, you regenerated an app password), re-run `mxr accounts repair work` to overwrite the stored credential without touching the rest of the account config.

### Manual TOML (escape hatch)

You can write the config by hand if you prefer. `mxr config path` shows the file location. The shape is:

```toml
[accounts.work]
name = "work"
email = "you@example.com"

[accounts.work.sync]
type = "imap"
host = "imap.example.com"
port = 993
username = "you@example.com"
password_ref = "mxr-work-imap"
use_tls = true

[accounts.work.send]
type = "smtp"
host = "smtp.example.com"
port = 587
username = "you@example.com"
password_ref = "mxr-work-smtp"
use_tls = true
```

`password_ref` is the **service name** the daemon uses to key the stored credential (paired with the `username` as the account). The password itself is not in `config.toml` — store it with the supported command, which writes it to `secrets.toml`:

```bash
mxr accounts repair work
```

If you must place the secret by hand, it goes in `<config_dir>/secrets.toml`
(find the dir with `mxr config path`) as an entry keyed by the **scoped**
`password_ref` and username, at mode `0600`:

```toml
[[secret]]
service = "mxr-work-imap"   # the scoped password_ref
account = "you@example.com" # the username
secret = "your-app-password"
```

The keychain (macOS Keychain / Linux Secret Service) is still consulted as a
fallback when a secret is absent from `secrets.toml`, and a keychain hit is
migrated to disk on first read — but `secrets.toml` is the authoritative store.

The `mxr accounts add` flow above is the supported path; the manual TOML shape is documented for advanced users only.

### Override Archive and Trash folders

When a generic IMAP server uses non-standard mailbox names that neither advertise RFC 6154 special-use flags (`\Archive`, `\Trash`) nor match common aliases (`Archive`, `Archives`, `Trash`, `Deleted`, `Deleted Items`, `Deleted Messages`, `Bin`), set `archive_folder` or `trash_folder` under `[accounts.<name>.sync]` in `config.toml`:

```toml
[accounts.work.sync]
type = "imap"
host = "imap.example.com"
port = 993
username = "you@example.com"
password_ref = "mxr-work-imap"
use_tls = true
archive_folder = "Filing/Done"
trash_folder = "Deleted Mail"
```

Restart the daemon so it picks up the override; `mxr accounts test work` only validates the saved account:

```bash
mxr restart
mxr accounts test work
```

Use the exact mailbox name the server returns from `LIST` (matching is case-sensitive except for `INBOX`). Configured overrides take precedence over special-use flags and aliases. Moves require server support for `MOVE` or `UIDPLUS`, and multi-copy deletes require `UIDPLUS`. When a server lacks the needed capability or refuses `CREATE` for a missing destination folder, mxr returns a typed `unsupported` error instead of dropping or expunging the message. See the [IMAP reference](/reference/config/#imap-sync-provider) for all sync options.

## Common provider settings

| Provider | IMAP Host | IMAP Port | SMTP Host | SMTP Port |
|---|---|---|---|---|
| iCloud Mail | imap.mail.me.com | 993 | smtp.mail.me.com | 587 |
| Fastmail | imap.fastmail.com | 993 | smtp.fastmail.com | 587 |
| Migadu | imap.migadu.com | 993 | smtp.migadu.com | 587 |
| Outlook / Office 365 | outlook.office365.com | 993 | smtp.office365.com | 587 |
| Yahoo | imap.mail.yahoo.com | 993 | smtp.mail.yahoo.com | 587 |
| ProtonMail (Bridge) | 127.0.0.1 | 1143 | 127.0.0.1 | 1025 |
| Self-hosted (Dovecot) | your-server.com | 993 | your-server.com | 587 |

Port 993 is IMAP over TLS. Port 587 is SMTP with STARTTLS. Choose the IMAP TLS mode your local bridge supports, as described below.

IMAP accounts that expose or allow an RFC 6154 `\Drafts` mailbox automatically sync local mxr drafts to the server (including iCloud Mail for Apple Mail). See [Sync drafts with Gmail and Apple Mail](/guides/linked-drafts/) for conflict resolution and offline retry details.

## Local bridges and STARTTLS

`use_tls = true` on IMAP port 143 connects in plaintext, issues `STARTTLS` and upgrades with full certificate verification. mxr refuses to continue if the server does not advertise `STARTTLS`.

A bridge that listens on the loopback interface (127.0.0.0/8, `::1` or `localhost`) can be used without TLS with `use_tls = false`. mxr refuses `use_tls = false` for any other host, because it would send your password unencrypted. For a remote server, use port 993 or port 143 with STARTTLS.

A local server with its own self-signed certificate on an implicit-TLS port is trusted by pinning that exact certificate:

```bash
mxr accounts test work
# ...
#   IMAP server certificate SHA-256: e51a57a240fc06f519fd775afd20ae622d7fb8bfa0cc628c612ebf78f5eaae80
```

The reported fingerprint is unverified. Check it against the bridge's own certificate before adding the value from your output to the account:

```toml
[accounts.work.sync]
tls_cert_sha256 = "e51a57a240fc06f519fd775afd20ae622d7fb8bfa0cc628c612ebf78f5eaae80"
```

Pass `--imap-tls-cert-sha256 <hex>` to `mxr accounts add imap-smtp` to create an account with a certificate pin. For a plaintext loopback bridge, use `--imap-no-tls` without a certificate pin. See the [IMAP reference](/reference/config/#imap-sync-provider) for how each mode verifies the server.

For SMTP, `use_tls = true` selects implicit TLS on port 465 and STARTTLS on
other ports, including 587. Set `tls_mode = "implicit"`, `"starttls"`, or `"none"`
on either `[accounts.<name>.sync]` or `[accounts.<name>.send]` when a server uses
a non-standard port. Both IMAP and SMTP support `tls_cert_sha256` leaf certificate
pinning for TLS connections, and both refuse non-loopback plaintext connections
with authentication enabled:

```toml
[accounts.work.send]
type = "smtp"
host = "smtp.example.com"
port = 465
username = "you@example.com"
password_ref = "mxr-work-smtp"
use_tls = true
tls_mode = "implicit"
# tls_cert_sha256 = "e51a57a240fc06f519fd775afd20ae622d7fb8bfa0cc628c612ebf78f5eaae80"
```

```bash
mxr accounts test work
```

If your server speaks JMAP (RFC 8620/8621) or POP3 (RFC 1939/2595), see the [JMAP](/reference/config/#jmap-sync-and-send-provider) and [POP3](/reference/config/#pop3-sync-provider) config reference sections.

## Verify the account

```bash
# Check it appears in status
mxr status

# Test connectivity
mxr accounts test work

# Trigger a sync
mxr sync --account work
```

## Multiple accounts

Add as many accounts as you need — each `mxr accounts add` invocation appends a new entry to the config:

```bash
MXR_IMAP_PASSWORD="$PERSONAL_IMAP_PW" mxr accounts add imap \
  --account-name personal \
  --imap-host imap.fastmail.com \
  --imap-username me@fastmail.com
MXR_SMTP_PASSWORD="$PERSONAL_SMTP_PW" mxr accounts add smtp \
  --account-name personal \
  --smtp-host smtp.fastmail.com \
  --smtp-username me@fastmail.com
```

You can mix and match: one account on Gmail, another on IMAP/SMTP, a third on something else. They all sync into the same local database and are searchable together.

## TUI account view

Manage accounts from the TUI:

- `gC`, or `:` then **Settings**

IMAP/SMTP accounts are fully config-backed and editable through the Accounts page.

## App passwords

Some providers require app-specific passwords instead of your regular password when IMAP access is enabled:

- **iCloud Mail**: appleid.apple.com > Sign-In and Security > App-Specific Passwords
- **Fastmail**: Settings > Privacy & Security > App Passwords
- **Yahoo**: Account Security > Generate app password
- **Outlook with 2FA**: Security > App passwords

Use the app password when `mxr accounts add` prompts for one — never your login password.
