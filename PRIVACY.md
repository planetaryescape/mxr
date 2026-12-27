# Privacy Policy

**Effective date**: 2026-03-18
**Last updated**: 2026-12-24

mxr is a local-first, open-source email client. Your mail data is stored on your machine, and mxr does not run a hosted relay, analytics service, or remote database.

---

## Data Storage

mxr stores mail metadata, local draft state, activity history, and searchable indexes under the active local profile.

Default release-build locations:

| Data | Linux / XDG | macOS |
|---|---|---|
| Config | `$XDG_CONFIG_HOME/mxr/config.toml` | `~/Library/Application Support/mxr/config.toml` |
| SQLite database and local data | `$XDG_DATA_HOME/mxr/` | `~/Library/Application Support/mxr/` |
| Token fallback files | `$XDG_DATA_HOME/mxr/tokens/` | `~/Library/Application Support/mxr/tokens/` |

`MXR_CONFIG_DIR`, `MXR_DATA_DIR`, and `MXR_TOKEN_DIR` can override these paths.

The Tantivy search index and semantic model cache are local and rebuildable. Attachments opened or saved through mxr are written locally. With `general.auto_download_attachments = true` (off by default), the daemon downloads the attachments of all synced mail from your own mail provider to the same local cache.

Records (receipts, orders, bookings, bills and documents) are rows in the local SQLite database, read from your mail by rules and schema.org markup on your machine. No model reads them, and the activity log records nothing about them. Set `records.enabled = false` in `config.toml` to file no records.

The daemon downloads some attachments from your own mail provider before you open them: the PDFs of emails filed as records, files that look like bills or statements (for Todos), and files that look like orders or dispatch notes (for Deliveries). mxr reads them on your machine and stores them in the same attachment cache as files you open. Downloads stop when that cache reaches 512 MB, and skip any file over 15 MB. Set `records.pdf_prefetch = false` to download them only when opened. If you use a cloud model to confirm deliveries, it receives the first 6,000 characters of the email and its attachment text together.

---

## Credentials

IMAP and SMTP passwords are stored in `secrets.toml` in the mxr config directory, a plaintext file with mode `0600` (owner read and write only). This is the same model as `~/.aws/credentials`: any process running as you can read it, and it is not encrypted at rest. mxr chose this because macOS revokes keychain access for the release binary on every upgrade, which used to stop the daemon from starting.

mxr encrypts Gmail and Outlook OAuth tokens with AES-256-GCM and saves them in files with mode `0600` under the active token directory. Each provider has its own key in the OS secret store: macOS Keychain, or Secret Service such as GNOME Keyring or KWallet on Linux. If that store is missing, or you set `MXR_KEYCHAIN=off`, the files stay plain text and only the file mode protects them. Other programs that run as you can ask for the keys, so encryption protects a copied file or a lost disk, not a computer someone already controls.

Older builds saved Outlook OAuth tokens as plain text. mxr encrypts such a file the next time it uses the account. Older builds kept Gmail tokens in the OS secret store. When a Gmail token file is missing, mxr reads that old item once and copies it to the file. `MXR_KEYCHAIN=off` stops that read. `config.toml` refers to credentials and never contains a password.

---

## No Telemetry

mxr does not collect telemetry, analytics, crash reports, tracking pixels, or anonymous usage statistics.

Released mxr binaries contain no tracing code. A developer can build mxr with the `langfuse` feature to record each model call (prompt, reply and token counts, so mail included) in a [Langfuse](https://langfuse.com) they run themselves; such a build sends traces only to a Langfuse on the same machine and refuses any other address, including Langfuse Cloud.

---

## Network Requests

mxr makes network requests for the following:

- Gmail API calls to sync messages, send mail, and manage labels.
- Google OAuth calls to authorize and refresh Gmail access.
- IMAP, POP3 and JMAP connections to configured mail servers.
- SMTP connections to configured mail servers.
- Microsoft identity/OAuth calls for Outlook-style OAuth accounts.
- Mail settings lookups when you enter an email address in account setup. mxr
  recognizes common providers without a request. For other addresses it asks
  DNS, the mail domain itself and Mozilla's Thunderbird settings database
  (`autoconfig.thunderbird.net`). It sends only the part after the `@`.
- Remote images in HTML messages, and unsubscribe requests to the address a
  message supplies.
- Embedding model downloads from Hugging Face for semantic search, which is on
  by default.
- External LLM calls, when you configure a nonlocal provider.
- Reading: the linked article's site when you ask to fetch it, and your
  Marginalia server when you connect one.
- Your CalDAV server, to check your sign-in when you connect one, and when you
  choose to add or delete an event.
- GitHub, where the Mac app looks for a new version each time it starts and
  downloads it when there is one. The request carries no mail.
- GitHub, when you choose to install Email To-Dos. mxr downloads the installer and
  the app from there. The requests carry no mail.
- Apple's push notification service. The iPhone app registers with Apple when you
  allow notifications. mxr sends alerts through Apple only if you add your own
  Apple push key. See [phone notifications](https://mxr.sh/privacy/#phone-notifications).

The [website policy](https://mxr.sh/privacy/#network-requests) explains these
requests and the settings that control them. The Mac app has no setting that turns
off its update check.

mxr does not contact an mxr-operated server.

---

## Gmail API Scope

mxr requests this Gmail API scope:

| Scope | Purpose |
|---|---|
| `gmail.modify` | Read messages, send mail, sync drafts, manage labels, mark read or unread, archive and trash |

This one scope covers every Gmail feature in mxr. It does not let mxr delete
mail permanently. Accounts connected before this change keep their earlier
grant, which also included `gmail.readonly` and `gmail.labels`, until you sign
in again.

mxr uses Google user data only to provide local mail sync, search, display, drafting, sending, and user-requested mailbox actions. mxr does not sell Google user data, use it for advertising, use it to train AI models, or transfer it to third parties except as necessary to provide user-directed email functionality. mxr's use and transfer of information received from Google APIs adheres to the [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy), including the Limited Use requirements.

---

## Optional AI Features

Local search, reading, and core mailbox operations do not require a hosted AI service. If you configure a nonlocal LLM provider, mxr sends only the prompts required for the enabled feature to that provider. Agent, MCP, and LLM workflows should be treated as user-directed exports of local mail context.

The assistant (the web sidebar and `mxr assistant`) sends your messages, and the mail it reads to answer them, to the model you configure for it. With a model off this machine it runs only when `llm.allow_cloud_relationship_data` is on, because it reads across your mailbox; the sidebar names the model and says whether it leaves the machine. Conversations, including the mail text the assistant read, are stored in the local database, are not included in portable backups, and are removed with `mxr assistant delete`. Changes it makes after your approval are recorded in the activity log with the source `assistant`; the chat text is not.

---

## Third-Party Services

mxr does not integrate with third-party analytics, advertising, or tracking services. The third-party services involved are the mail providers and optional AI/model providers you explicitly configure, plus the services listed under Network Requests.

---

## Data Deletion

When an email is deleted from your mailbox, mxr deletes everything it derived from that email: search and semantic index entries, summaries, briefings, extracted commitments and decisions, and downloaded attachment files. Since data is local, you can delete all mxr data by removing the active config and data directories. To inspect them:

```bash
mxr status --format json
```

To revoke Gmail access, visit [Google Account Permissions](https://myaccount.google.com/permissions) and remove mxr or your custom OAuth app.

---

## Open Source

mxr is open source under the MIT and Apache-2.0 licenses. You can audit the code to verify these claims.

---

## Contact

For privacy-related questions, open an issue on the [GitHub repository](https://github.com/planetaryescape/mxr).
