# mxr — Compose Flow

## Philosophy

mxr does not compete with your text editor. You already know how to write in neovim, helix, vim, kakoune, VS Code, or whatever `$EDITOR` points to. mxr uses that.

The compose flow is one of mxr's strongest product bets. People hate typing in web email clients. The input is laggy, the formatting is unpredictable, and there's no vim mode. mxr gives you your own editor with full muscle memory, markdown formatting, and a clean metadata model via YAML frontmatter.

## The compose file format

When a user composes or replies, mxr creates a temporary markdown file with YAML frontmatter:

### New message

```markdown
---
to: 
cc: 
bcc: 
subject: 
from: bk@example.com
attach: []
---

```

### Reply

```markdown
---
to: alice@example.com
cc: bob@example.com
bcc: 
subject: Re: Deployment rollback plan
from: bk@example.com
in-reply-to: <msg-id-123@example.com>
attach: []
---



# --- context (stripped before sending) ---
# From: alice@example.com
# Date: 2026-03-15 14:30
#
# Hey team, what's the rollback strategy for the
# v2.3 deployment? We need a plan by Friday.
#
# From: bob@example.com
# Date: 2026-03-15 15:12
#
# I think we should keep the v2.2 containers warm
# and use a blue-green switch. Alice, can you check
# if the load balancer config supports it?
```

### Forward

```markdown
---
to: 
cc: 
bcc: 
subject: Fwd: Deployment rollback plan
from: bk@example.com
attach: []
---

---------- Forwarded message ----------

# --- context (stripped before sending) ---
# Original from: alice@example.com
# Date: 2026-03-15 14:30
#
# Hey team, what's the rollback strategy for the
# v2.3 deployment? We need a plan by Friday.
```

## Key design decisions

### YAML frontmatter for metadata

We chose YAML frontmatter because:
- Anyone who's written a Hugo post, Obsidian note, or Jekyll page already knows this pattern
- It's human-readable and human-editable
- It separates routing metadata from body cleanly
- It's easy to parse programmatically (serde_yaml in Rust)
- It supports structured data (arrays for cc, attach lists)

The frontmatter fields:
- `to`: recipient (comma-separated for multiple)
- `cc`: carbon copy (comma-separated)
- `bcc`: blind carbon copy
- `subject`: email subject line
- `from`: sender address (pre-populated from account config)
- `in-reply-to`: message ID for threading (auto-populated for replies, invisible plumbing)
- `attach`: list of file paths for attachments

### Context block for reference

When replying, the original thread is included as a commented-out context block below the compose area. This solves the "I need to reference the original while writing" problem without building a split-pane multiplexer.

**Why not a split pane?** We considered building tmux-style pane splitting into mxr so users could view emails and compose side by side. We rejected this because:
- Our target users already run tmux, zellij, or a tiling WM. They already know how to split panes.
- Building a terminal multiplexer inside the email client is massive scope for marginal benefit.
- It violates the principle "mxr is an email client, not a terminal multiplexer."
- The context block solves 80% of the reference need with 20 lines of code.

The context block is:
- Populated from the thread's messages (reader-mode cleaned text, not raw HTML)
- Prefixed with `#` so it's visually distinct and ignored by markdown parsers
- Everything from `# --- context (stripped before sending) ---` downward is stripped before the markdown is converted and sent

### Cursor position

When $EDITOR opens, the cursor should land on the empty line between the frontmatter and the context block. The user starts typing immediately. In vim/neovim, this can be achieved by passing a `+{line_number}` argument to the editor command.

### Attachments via frontmatter

```yaml
attach:
  - ~/documents/invoice-2026-03.pdf
  - ~/documents/receipt.png
```

File paths are resolved relative to $HOME. Tilde expansion is supported. Files are verified to exist when the draft is processed. Missing files produce a clear error, not a silent failure.

## Compose lifecycle

```
1. User presses 'c' (compose) or 'r' (reply) or 'f' (forward) in TUI
   → TUI sends CreateDraft command to daemon

2. Daemon creates Draft in SQLite
   → Generates temp file at /tmp/mxr-draft-{uuid}.md
   → Populates frontmatter (to, subject, from, etc.)
   → For replies: populates context block from thread
   → Returns file path to TUI

3. TUI spawns $EDITOR with the temp file
   → Editor opens, user writes their message
   → User saves and quits

4. TUI detects editor exit
   → Sends UpdateDraft command to daemon with file path

5. Daemon reads the temp file
   → Parses YAML frontmatter → extracts routing metadata
   → Strips context block
   → Remaining markdown → this is the body
   → Updates Draft in SQLite

6. Daemon validates:
   → 'to' field is non-empty and valid email(s)
   → 'subject' is non-empty (warn if blank, don't block)
   → Attachment paths exist (error if not)

7. If validation passes:
   → Prompt user: "Send? [y/n]" (in TUI)
   → Or auto-send if configured

8. On send:
   → Convert markdown body to multipart:
     - text/plain: the raw markdown (or a plain-text rendering)
     - text/html: markdown rendered to HTML via comrak
   → Attach files from the attach list
   → Build RFC 2822 message
   → Dispatch to MailSendProvider (Gmail API or SMTP via lettre)
   → Store in sent messages locally
   → Clean up temp file
   → Remove draft from SQLite
```

## Markdown to multipart rendering

Email messages can be multipart: `text/plain` + `text/html`. mxr generates both from the markdown source.

### text/plain part

The raw markdown, with frontmatter and context block stripped. Most plain-text email clients will display this directly, and markdown is readable as plain text.

### text/html part

Rendered via `comrak` (Rust CommonMark/GFM parser). Supports:
- Headings, bold, italic, strikethrough
- Lists (ordered and unordered)
- Code blocks with syntax highlighting (optional)
- Links
- Block quotes
- Tables (GFM extension)

The HTML is wrapped in a minimal, clean template (no heavy CSS, no images, just semantic HTML that email clients render well).

## Draft management

Drafts persist in SQLite. If the user starts composing and quits $EDITOR without saving, or saves but doesn't send, the draft is preserved. They can resume later:

- `mxr drafts` — list all drafts
- Command palette: "Resume draft" → select from list → opens $EDITOR with the draft file

Drafts remain local-first. Saving, editing, changing reply audience, or deleting
a draft commits to local SQLite immediately without blocking on provider I/O. On
accounts whose `MailSyncProvider` supports mailbox drafts (Gmail and IMAP
servers that expose or allow `\Drafts`, including iCloud Mail), local writes
commit `sync_state = 'syncing'` and `Message-ID` atomically with the local row
write (leaving already-`conflicted` drafts conflicted) and wake the background
draft sync worker. `mxr drafts push DRAFT_ID` remains available for an explicit
synchronous push, and `mxr drafts retry DRAFT_ID` retries a failed or pending
sync. Normal sync compares provider revisions and synced local revisions, pulls
clean remote edits into the same local `DraftId`, and removes a clean local row
after an explicit provider-side deletion or send. When both sides change (or a
remote copy is sent while local edits are pending), mxr marks the draft
`conflicted`, preserves both versions, blocks sending, and requires
`mxr drafts resolve` (`--keep-local` or `--keep-remote`). Deleting locally
removes the local row and inserts a `pending_provider_draft_deletions` outbox
row in one SQLite transaction so offline discards clean up the server copy on
reconnect. Before dispatching a linked draft (immediate, scheduled, or retried),
mxr verifies current state with the provider and fails closed when verification
is indeterminate.

Every stored draft has a durable local `revision`, separate from the provider
revision. `mxr drafts --format json` exposes it; saving and updating return the
canonical draft. Editing an existing draft or deleting it must carry its last
read revision. A successful edit increments that revision. Concurrent editors
cannot overwrite one another: the stale editor receives
`code: "draft_revision_conflict"` with `expected_revision` and
`current_revision` in the error details. CLI and TUI preserve the editor file;
the CLI prints its path. Browser conflicts preserve the current text and the
session file. Read the current saved draft and resolve the two versions before
trying again; there is no automatic overwrite retry.

A draft that is no longer there has its own codes. `draft_sent` means that the
message was sent. `draft_not_found` means that the draft was deleted. The bridge
answers `draft_gone` (410) when only the browser's session file is missing. The
browser then puts the text on the screen into a new draft. It does not send the
message again.

Browser autosave keeps one `DraftId` across save, daemon restart and reopen.
Its private session metadata carries the canonical draft and revision, retaining
reply headers, HTML body constraints and inline assets. Linked-provider edits,
deletes, reconciliation and sends serialize per draft, then per account when a
provider operation is needed. Revision checks happen before provider effects.
Provider reconciliation that changes content advances the local revision too.

Clients negotiate `draft_revision_supported` through daemon status before draft
writes. A new client refuses writes to an older daemon without that capability;
reads remain supported. A new daemon rejects edits or deletes without a
revision. Binary downgrade is unsupported for revision safety: older binaries
can read the database's extra migration row but do not enforce revision checks.
Use a forward fix rather than running an older daemon against this store. Close and reopen clients around the upgrade: an already-running old client cannot safely write, and its draft-creation response may be incompatible after the write commits.

A compose window opened before the upgrade has no durable session metadata.
Keep its text, copy it into a newly opened compose window, and save there; do not
invent a revision for the old window. Confirm Discard to delete a saved draft and
any provider copy. Close saves the current draft and closes the window.

The isolated synthetic journey is repeatable with
`scripts/smoke-draft-revisions /path/to/mxr`. It saves, restarts, reads, races two
CLI editors, checks the rejected editor's scratch text and previews deletion.
It uses fake providers and sends no mail.

Gmail supports this through its stable draft resource id and changing nested
message id. IMAP and iCloud support this through RFC 6154 `\Drafts` discovery,
anchoring logical identity on `imap-draft:<local_draft_id>:<bare_message_id>`
and revision on `<uid_validity>:<uid>:<mailbox>`, append-then-delete replacement
with `\Draft \Seen`, and non-UIDPLUS safe expunge. Ephemeral send-only providers
(such as `FakeProvider`) do not auto-link unpushed drafts. Providers without
server-draft support keep drafts `local_only`.

## Editor integration details

### Spawning the editor

```rust
let editor = std::env::var("EDITOR")
    .or_else(|_| std::env::var("VISUAL"))
    .unwrap_or_else(|_| "vi".to_string());

let status = Command::new(&editor)
    .arg(&draft_file_path)
    .status()
    .await?;

if status.success() {
    // Editor exited normally, process the draft
} else {
    // Editor was killed or errored, don't send
}
```

### Fallback chain

1. `$EDITOR` environment variable
2. `$VISUAL` environment variable
3. Config file: `editor = "nvim"`
4. Fallback: `vi`

### File watching (optional enhancement)

For editors that stay open (VS Code), we could watch the file for changes using `notify` crate (filesystem events). But for v1, the simple "wait for editor to exit" flow covers vim/neovim/helix/nano which are the primary target audience.
