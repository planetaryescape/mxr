# Providers, sync and transport

Paths are relative to the repository root.

### IMAP network waits are bounded per response, with a slow bound for STATUS and QRESYNC
**Chosen**: every IMAP command has a deadline. Streaming commands (bounded `UID FETCH` page and chunk queries) use an inactivity bound that each arriving response resets, so large healthy transfers are not cut off. `UID SEARCH` has one deadline from the command to its tagged reply, and fails without a tagged OK. `STATUS` and `SELECT (QRESYNC)` get a slower bound. IDLE init and DONE are bounded too.
**Rejected**: one total deadline on a streaming command (breaks large initial syncs); a per-response bound on `UID SEARCH` (an untagged keepalive is not progress, so a server that never finishes holds the account's provider lock); async-imap's own `uid_search` (on a NO, a BAD or a closed connection it returns the UIDs read so far, and the deletion diff takes the rest for removed); no bound on the raw IDLE session (a half-open connection wedges the account's idle task with no event, no error, no reconnect); an aggressive STATUS deadline (a total sync outage is worse than a slow listing).
**Where**: `core/provider-imap/src/session.rs`, `collect_bounded`, `uid_search_within`, `list_folders`, the IDLE watcher init/DONE.

### An IMAP timeout fails the sync; only a tagged NO/BAD falls back to plain SELECT
**Chosen**: a QRESYNC timeout aborts that sync and the next tick retries on a fresh session. A tagged NO/BAD leaves the connection consistent, so a plain SELECT on the same session is safe. A STATUS failure on one folder yields that folder with unknown counts; a STATUS timeout aborts the whole listing.
**Rejected**: falling back to SELECT after a timeout (late untagged QRESYNC lines parse as SELECT's reply and corrupt the folder cursor); aborting LIST on any STATUS error.
**Where**: `core/provider-imap/src/lib.rs` QRESYNC branch of the delta sync; `session.rs` `list_folders`.

### IMAP deletion detection diffs `UID SEARCH ALL` on every non-QRESYNC path
**Chosen**: CONDSTORE-only servers and the first delta after a legacy cursor run `UID SEARCH ALL` and diff against the UIDs believed present at the last sync (1..old.uid_next-1).
**Rejected**: trusting CHANGEDSINCE alone, which never reports expunges.
**Where**: `core/provider-imap/src/lib.rs`, `delta_sync_folder`.

### IMAP treats an omitted UIDNEXT as unknown and paginates from `UID SEARCH ALL`
**Chosen**: a SELECT that omits UIDNEXT maps to 0. If the folder has messages, delta sync discovers existing UIDs with `UID SEARCH ALL` (reusing the non-QRESYNC deletion search when available), filters UIDs at or above the saved `uid_next`, and fetches them in bounded pages of up to 500 messages and 100-UID chunks. Each page advances `uid_next` to `max_fetched_uid + 1` (or preserves the saved `uid_next` when the folder is empty) so later deltas never rescan already synced UIDs or regress `uid_next` to 0.
**Rejected**: trusting 0 (the folder would never fetch new mail) or running an unpaginated `UID FETCH 1:*` body fetch on every delta (buffers the entire folder in RAM).
**Where**: `core/provider-imap/src/lib.rs`, `discover_new_mail_window`, `fetch_new_mail_page` and `delta_sync_folder`.

### IMAP fails a sync when SELECT omits UIDVALIDITY
**Chosen**: RFC 3501 requires UIDVALIDITY in every SELECT reply. When a sync SELECT has none, that sync fails and the saved cursor stays as it was; the next tick retries. Zoho sent such replies while it was dropping connections on 2 December 2026.
**Rejected**: saving the missing value as 0. The next good SELECT then looks like a UIDVALIDITY change and refetches the whole folder. On a large folder that refetch can time out on every attempt, so the account never syncs.
**Where**: `core/provider-imap/src/types.rs`, `MailboxInfo::require_uid_validity`; its callers in `lib.rs` and `generic_backfill.rs`.

### IMAP delta sync bounds every body fetch and paginates discoveries, changes and bursts
**Chosen**: every IMAP delta batch shares a 500-message page budget across folders and fetches message bodies in chunks of at most 100 UIDs across generic CONDSTORE, QRESYNC, new-mail, and Gmail All Mail changed and retry paths. A newly discovered non-empty folder fetches no bodies in the delta and hands off to the `v2` paged backfill with `has_more = true`, preserving any in-progress `folder_delta` state for the other folders until the backfill returns to `v1`. Both generic CONDSTORE and Gmail All Mail deltas discover changed stored UIDs below `old_uid_next` with windowed `(UID) (CHANGEDSINCE <saved>)` fetches (capped at 32,000 UIDs per window) before loading full bodies, and QRESYNC deltas paginate large `changed` sets through the same per-folder `FolderDeltaCursor`. Large new-mail bursts in both generic folders and Gmail All Mail discover UIDs at or above `old_uid_next` in bounded UID windows (capped at 32,000 UIDs per `UID SEARCH`). Intermediate burst pages advance `uid_next` only to `max_fetched_uid + 1` (or the next unsearched window boundary), while the final page uses the selected mailbox's `UIDNEXT` (floored to the lowest failed UID when a parse failure occurs), and the previous `highest_modseq` remains unchanged until the burst catches up to its `target_modseq` (recorded in `NewMailBurstCursor` so continuation pages skip redundant `CHANGEDSINCE` scans and never loop). If `HIGHESTMODSEQ` rose during a multi-page walk or burst, the final page saves the walk's frozen horizon and sets `has_more = true` so the next delta fetches those mid-walk changes immediately. Parse failures on changed stored UIDs or intermediate burst pages queue into `retry_uids` instead of flooring `uid_next` backwards so one bad message cannot stall forward progress.
**Rejected**: `UID FETCH 1:*` for newly discovered folders or CONDSTORE changes, unchunked `{old_uid_next}:*` or 500-UID body fetches, unwindowed new-mail `UID SEARCH` or `(UID) (CHANGEDSINCE ...)` scans over multi-million UID spans when `UIDNEXT` is known (non-QRESYNC deletion detection and omitted-`UIDNEXT` discovery intentionally still use `UID SEARCH ALL`, as recorded in the two entries above), or keeping `highest_modseq` unchanged without a burst marker (the next page would re-scan all newly fetched UIDs via `CHANGEDSINCE` and loop).
**Where**: `core/provider-imap/src/cursor.rs`, `FolderDeltaCursor` and `NewMailBurstCursor`; `core/provider-imap/src/lib.rs`, `discover_changed_uids`, `discover_new_mail_window`, `fetch_new_mail_page`, `delta_sync`, `delta_sync_folder` and `delta_gmail_all_mail_sync`; `core/provider-imap/src/generic_backfill.rs`, `generic_backfill_page` and `reconcile`.

### IMAP refetches a folder whose UIDVALIDITY changed through the paged backfill
**Chosen**: when a delta sync finds a new UIDVALIDITY, that folder fetches nothing in the delta. The delta returns a generic backfill cursor with the folder pending and the other folders' fresh delta cursors completed, and `has_more`. The engine then fetches the folder newest first, 500 messages a page, and saves the cursor after each page. The refetched mail does not count as new arrivals. Gmail over IMAP, when it finds All Mail, syncs only that folder. A new UIDVALIDITY there also fetches nothing in the delta: the delta returns a Gmail All Mail backfill cursor, and the engine fetches All Mail oldest first, 500 UIDs a page. That backfill verifies ARC on each message, retries a message that failed to parse from the first delta after it, and also does not count as new arrivals.
**Rejected**: `UID FETCH 1:*` inside the delta. A large folder cannot finish in one sync, nothing is saved until it does, so each retry starts again from the first message.
**Where**: `core/provider-imap/src/lib.rs`, `delta_sync`, `delta_sync_folder` and `delta_gmail_all_mail_sync`; `generic_backfill.rs`.

### Gmail over IMAP refetches stored mail whose MODSEQ rose, a page at a time
**Chosen**: when All Mail's HIGHESTMODSEQ has risen since the saved cursor and the server has CONDSTORE, the Gmail delta walks the UIDs below the saved UIDNEXT. Each delta scans ascending windows of at most 32,000 UIDs with `UID FETCH <start>:<end> (UID) (CHANGEDSINCE <saved>)` until it fills the shared 500-message page budget, then fetches those bodies in 100-UID chunks with the full Gmail query and returns `has_more` while more remain. The cursor keeps the walk, and the mailbox keeps the saved MODSEQ until the walk ends. When the walk finishes, it saves the HIGHESTMODSEQ seen when the walk began, and sets `has_more` if `HIGHESTMODSEQ` rose during the walk. The sync upsert replaces each message's flags and labels, so a read, a star or an archive done in Gmail reaches mail mxr already has. A changed message that fails to parse, or whose fetch stays malformed, goes on a retry list in the cursor. While a `changes` or `new_mail` walk is active, retries wait so the walk keeps moving. When no walk is active, a delta fetches up to 500 retries in 100-UID chunks until they parse or leave All Mail. If a full fetch has an invalid response, mxr retries each requested UID on its own. The list is a queue: the ones a delta did not reach go before the ones that failed again, so 500 that keep failing cannot hold back the rest.
**Rejected**: fetching only from the saved UIDNEXT (stored mail keeps its old state, and the Inbox and unread counts drift above Gmail's); one unwindowed scan or one fetch over every stored UID (a bulk change in Gmail means thousands of bodies in one response, and a retry starts it again); fetching only `FLAGS` and `X-GM-LABELS` as label changes (a `LabelChange` adds and removes, so the adapter would have to name every label a message lost); lowering UIDNEXT for a parse failure in that range (the next delta would refetch every newer message); dropping a parse failure (the MODSEQ moves on, so the message would stay stale).
**Where**: `core/provider-imap/src/lib.rs`, `delta_gmail_all_mail_sync`, `gmail_changed_since`, `discover_changed_uids` and `fetch_uids_in_chunks`; `core/provider-imap/src/cursor.rs`, `GmailChangesCursor`.

### Gmail over IMAP finds mail that left All Mail with a `UID SEARCH` diff
**Chosen**: a Gmail delta ends with `UID SEARCH ALL` on All Mail, unless UIDVALIDITY changed (the delta hands off to a refetch before it searches) or the saved UIDNEXT is 0 or 1: 0 when SELECT gave none, so the search waits until a sync has saved one again, and 1 when nothing below it was stored. It reports as removed each UID that the answer lacks, above the lowest UID it lists and below the saved UIDNEXT. With Gmail's IMAP folder size limit on, All Mail lists only the newest messages, and the older ones are still in Gmail. Deleting a message, or moving it to Trash or Spam, takes it out of All Mail, and Gmail has no QRESYNC to send `VANISHED`. A failed search removes nothing, and so does an answer that is empty or lists fewer messages than SELECT's EXISTS. The session reads the search answer itself and needs the tagged OK, since async-imap's `uid_search` returns what it has read when the server answers NO or BAD or the connection ends early. The mail fetched in that sync is kept either way, and the next sync searches again. A message the same delta fetched and then found gone is left out of its upserts. The cursor keeps the lowest UID the last search listed, the UID it diffed below (the saved UIDNEXT, or where a capped walk stopped), and how many UIDs it listed between them. UIDs never come back, so when a search lists as many there with the same lowest UID, none of that mail has left, and the delta diffs only the UIDs that arrived since. Otherwise it diffs every UID above the lowest listed again. An idle sync then costs the search, not the UID span. A delta lists at most 100,000 removed UIDs: with more left, it keeps the UID after the last one it listed as that bound, returns `has_more`, and the next delta goes on from there. That bounds the removal ids a delta holds; the search answer itself still grows with the number of messages All Mail lists.
**Rejected**: diffing from UID 1 (with the folder size limit on, every stored message older than the newest ones listed would be removed, and one more each time new mail pushes the oldest out; it would also list every UID of the mailbox's whole span on each sync); trusting the answer as it comes (a refused or cut-short search would remove most of the mailbox); failing the sync when the search fails (it would drop the mail fetched in the same sync); searching only when EXISTS has dropped since the last sync (a search that failed would not be tried again until the next delete); diffing the answer against the UIDs mxr has stored (the provider can't read the store, so the batch would have to carry the listing to the sync engine, a change to `SyncBatch` for every provider; it would bound the work after a removal too, which still lists every gap once).
**Where**: `core/provider-imap/src/lib.rs`, `delta_gmail_all_mail_sync` and `gmail_uids_gone_from_all_mail`; `core/provider-imap/src/session.rs`, `uid_search`; `core/provider-imap/src/cursor.rs`, `GmailListedCursor`.

### Gmail over IMAP mutates labels through `X-GM-LABELS` and refuses All Mail or Trash in `ModifyLabels`
**Chosen**: when the server advertises `X-GM-EXT-1` and exposes All Mail, `apply_modify_labels` runs `UID STORE <uid> +X-GM-LABELS.SILENT (...)` and `-X-GM-LABELS.SILENT (...)` instead of folder copy, move or expunge. System labels use a closed `GmailSystemLabel` enum that maps to unquoted Gmail atoms (`\Inbox`, `\Sent`, `\Junk` and `\Important`). User labels must exist in the server's `LIST` output, are unescaped from parser-preserved IMAP quoting before formatting, are validated against control characters and are sent as escaped quoted strings. `UNREAD` maps to the `\Seen` flag instead of a user label. Adding a label takes precedence over removing the same label, so `mxr move INBOX` on an Inbox message is a safe no-op on generic IMAP and adds `\Inbox` on Gmail over IMAP. Passing `TRASH`, `DELETED`, All Mail or an unknown label in `ModifyLabels` is refused before any mutating IMAP command (`UID STORE`, `COPY` or `MOVE`) runs after session setup and `LIST`. If Gmail hides All Mail, `apply_modify_labels` falls back to the generic folder path just as sync does.
**Rejected**: running the generic folder path on `[Gmail]/All Mail` (archiving silently did nothing and `label INBOX` ran `UID COPY` instead of `+X-GM-LABELS`); mapping `TRASH` to `+FLAGS (\Deleted)` on Gmail over IMAP (it risks expunging the message from All Mail); sending unknown label names to `X-GM-LABELS` (Gmail creates stray user labels for internal names or typos); double-escaping `LIST`-derived folder names; cancelling overlapping `add` and `remove` labels completely (moving an archived Gmail message to `INBOX` would become a no-op).
**Where**: `core/provider-imap/src/session.rs`, `GmailSystemLabel`, `format_uid_store_gmail_labels_command` and `uid_store_gmail_labels`; `core/provider-imap/src/lib.rs`, `apply_modify_labels_gmail`, `apply_modify_labels_generic`, `unescape_imap_quoted_name` and `classify_gmail_label`.

### Gmail over IMAP reconciles label mutations in place and fetches `X-GM-LABELS` on single-message loads
**Chosen**: `ImapProvider` records whether the server both advertised `X-GM-EXT-1` and exposed All Mail, and exposes that through `MailSyncProvider::mutates_labels_in_place`. When true, daemon label reconciliation and snooze keep the stable `[Gmail]/All Mail:<uid>` message id and update local `message_labels` and system flags (`READ`, `UNREAD`, `STARRED`) immediately instead of waiting for a `HIGHESTMODSEQ` bump during `sync_account`. `Trash` still reconciles via `sync_account` on IMAP because `UID MOVE` to Trash removes the source UID. If any non-flag label reference has no local match on Gmail over IMAP, reconciliation falls back to `sync_account` so newly created remote labels do not stay missing locally. `fetch_message` also checks `X-GM-EXT-1` and uses `gmail_fetch_query` so body hydration and invite backfill do not strip Gmail labels. `capabilities().mutate.labels` stays `false` because generic IMAP accounts use folder moves and an all-archived Gmail All Mail account would otherwise trigger the empty-label full-resync loop.
**Rejected**: setting `capabilities().mutate.labels = true` unconditionally on `ImapProvider` (breaks folder-based IMAP servers and triggers full resyncs when an account has only archived All Mail rows); relying only on `sync_account` after Gmail over IMAP label mutations (local labels stay stale whenever `highest_modseq` is absent or unchanged).
**Where**: `core/core/src/provider.rs`, `mutates_labels_in_place`; `core/provider-imap/src/lib.rs`, `record_capabilities` and `fetch_message`; `core/daemon/src/handler/mod.rs`, `reconcile_label_mutation_deferred`, `reconcile_label_ids_deferred`, `reconcile_label_mutation` and `apply_snooze`.

### IMAP connections send TCP keepalives
**Chosen**: every IMAP socket sends keepalive probes after 60 seconds of silence. An IDLE connection is silent for up to 25 minutes, and some home routers drop a silent flow sooner. The client then learns of the loss only when it sends DONE, and new mail is not pushed until then.
**Rejected**: a shorter re-IDLE interval (more IMAP commands for the same effect, and it still guesses the router's timeout); the OS default keepalive time (two hours on macOS).
**Where**: `core/provider-imap/src/transport.rs`, `tcp_connect`, used by both the password and the XOAUTH2 session factories.

### IMAP refuses a move or delete without MOVE or UIDPLUS before touching the server
**Chosen**: without MOVE a move is COPY plus delete, and the delete needs UIDPLUS to target one UID. A server with neither is refused before COPY, so no partial move leaves a duplicate that grows on each daemon retry. Bare EXPUNGE is never used for the same reason (it removes every `\Deleted` message).
**Rejected**: COPY first and fail on the delete.
**Where**: `core/provider-imap/src/lib.rs`, `move_selected_message` and the delete helper.

### IMAP rejects a mutation whole if any keyword atom is unsafe
**Chosen**: before any `UID STORE`, every custom keyword must be a safe RFC 3501 flag atom; otherwise the entire mutation is refused.
**Rejected**: passing keywords through (`uid_store` does not validate; a crafted keyword injects command tokens such as `\Deleted`); dropping only the bad atom.
**Where**: `core/provider-imap/src/lib.rs`, `apply_set_keywords`.

### IMAP does not advertise server-side search
**Chosen**: the adapter reports `search_remote` false; all search uses the local index.
**Rejected**: advertising it (the core default `search_remote` errors, so the daemon would route searches into an error).
**Where**: `core/provider-imap/src/lib.rs`, capabilities.

### Generic IMAP backfill reports no exact remaining count and never passes the frozen horizon
**Chosen**: the backfill walks a UID range downward from a horizon frozen at SELECT time; mail above it is left to the first delta. Progress reports no count, because UIDs are sparse.
**Rejected**: `EXISTS` as the denominator (it counts the whole mailbox, not what is left); a `SEARCH` per page for the true count (cost); advancing past the horizon (mail arriving mid-backfill would be skipped).
**Where**: `core/provider-imap/src/generic_backfill.rs`, `discover_uids`; `core/provider-imap/src/lib.rs`, `gmail_all_mail_page`.

### A parse failure floors the folder's `uid_next` instead of skipping the message
**Chosen**: after a batch, `uid_next` is floored to the lowest UID that failed to parse, so the next delta re-fetches it.
**Rejected**: advancing the cursor past it (the message is lost silently).
**Where**: `core/provider-imap/src/lib.rs`, `floor_uid_next_to_failed`.

### IMAP falls back to INTERNALDATE when a message has no parseable Date
**Chosen**: use the server's INTERNALDATE, so spam, bounces and drafts get a stable time.
**Rejected**: `Utc::now()` (re-sorts to the top and changes on every resync).
**Where**: `core/provider-imap/src/parse.rs`, envelope conversion.

### IMAP skips a bare `text/calendar` part when filling `text_plain`
**Chosen**: the calendar is captured into `metadata.calendar`; the part is not also written as body text.
**Rejected**: mail_parser's `PartKind::Text` default (raw `BEGIN:VCALENDAR` lands in `text_plain`).
**Where**: `core/provider-imap/src/parse.rs`, body extraction.

### IMAP keeps keyword atoms exactly as the server wrote them
**Chosen**: no case folding; system flags go to the bitfield and everything without a `\` prefix stays a custom keyword.
**Rejected**: normalising (round trips back to the server would change the on-the-wire form).
**Where**: `core/provider-imap/src/parse.rs`, `flags_and_keywords_from_imap`.

### IMAP walks `msg.root().parts()` to keep outer attachment ids stable
**Chosen**: body extraction and attachment downloads iterate `msg.root().parts()` so nested `message/rfc822` parts stay out of the outer part sequence and never shift existing `imap:{message_id}:{idx}` attachment ids or replace the outer body.
**Rejected**: `msg.parts()`, which flattens nested message parts into the same slice and breaks stored attachment indices on forwarded mail.
**Where**: `core/provider-imap/src/parse.rs`, `parse_message_body`; `core/provider-imap/src/lib.rs`, `fetch_attachment`.

### IMAP and POP3 keep the last downloaded message in memory for a minute
**Chosen**: `fetch_attachment` reads the raw message through `RecentMessage`, which holds one message per account. Both protocols download the whole message for one attachment, so a message with ten attachments was downloaded ten times. Simultaneous reads of the same message wait for one download. A read of another message replaces the slot and does not wait. A timer frees the memory after 60 s, and a failed download is not kept. IMAP also clears it when UIDVALIDITY changes, because the same UID can then name another message.
**Rejected**: fetching all attachments in one trait call, which helps only callers that know the whole list, not a user who opens files one by one; fetching one IMAP part by section number, because stored attachment ids are `mail_parser` part indices and not section numbers, and POP3 has no such command; one lock across the download, because a slow background download would block an open.
**Where**: `core/mail-parse/src/recent_message.rs`; `download_message` in `core/provider-imap/src/lib.rs` and `core/provider-pop3/src/lib.rs`.

### POP3 deletes a message with attachments only after they are saved
**Chosen**: when attachments download automatically and `leave_on_server` is false, sync puts a new message with attachments in `pending_delete` in the cursor. A later sync asks the store which of these still miss a file and sends `DELE` for the others. Without the option, messages are deleted as they are fetched. Only messages in `pending_delete` are deleted later, so mail that was left on the server under an earlier setting stays there.
**Rejected**: downloading inside sync, which would hold sync for every file; skipping these accounts, because their attachments would be lost.
**Where**: `core/provider-pop3/src/lib.rs`, `DeleteHold`; `core/provider-pop3/src/cursor.rs`; `core/daemon/src/attachment_downloads.rs`, `KeepUntilDownloaded`.

### Gmail uses its internalDate as the received time and drops out-of-range values
**Chosen**: `internalDate` is the canonical received time. An out-of-range or ambiguous value returns `None` and is logged, and the caller falls back to the parsed `Date:` header.
**Rejected**: stamping `Utc::now()` (corrupts sort order and threading with no trail); trusting sender-controlled `Date:` headers first.
**Where**: `core/provider-gmail/src/parse.rs`, `parse_internal_date`, `gmail_message_to_envelope`.

### Gmail never retries a send that may have been dispatched
**Chosen**: once HTTP dispatch may have begun, a timeout, 5xx or unreadable response is ambiguous. A retry is never authorised from error text. A 429 produced by mxr's own held gate (before auth and HTTP) is the only retryable case, and it is typed. A deferred reply send re-resolves its parent thread and fails rather than send into the wrong conversation. Absence from Gmail's index never proves non-acceptance.
**Rejected**: retrying on error text; sending a reply without a thread lookup.
**Where**: `core/provider-gmail/src/provider.rs`, `classify_send_error`, `send_classified`; `client.rs` rate-limit gate.

### Gmail rate limits are a typed error, not an auth failure
**Chosen**: a 429 from the token endpoint or Gmail becomes a typed rate-limit error carrying the wait. It stays out of the "Auth error" label so sync health does not tell the user to sign in again. It is reported before any mail request exists, so a send is never retried because of it.
**Rejected**: mapping 429 to auth failure.
**Where**: `core/provider-gmail/src/client.rs`; `auth_refresh.rs`; `error_response.rs`.

### Gmail token refresh is serialised, never opens a browser, and treats persistence failure as non-fatal
**Chosen**: cache lookup, refresh and persistence run under one lock so simultaneous API calls reuse the new token. Background acquisition never starts an interactive flow. If the new token is live but persisting it failed, the grant is intact and no sign-in is requested. The refresh-token client is built once with a 30s total timeout inside `access_token()`'s 60s bound; device-flow polls get 60s because yup-oauth2 treats a poll transport error as flow-fatal.
**Rejected**: parallel refreshes of one grant; a per-call client (loses its connection pool); equal bounds (non-deterministic error).
**Where**: `core/provider-gmail/src/auth_refresh.rs`; `auth.rs` `with_refresh_token_at`.

### Gmail OAuth token caches live on disk; the keychain holds their key
**Chosen**: `DiskTokenStorage` reads and writes the 0600 token file under the token dir. Only when that file does not exist does it read the `mxr-gmail-oauth` keychain item, and on a hit it copies the cache to disk. An unreadable or malformed file loads as an empty cache and is never replaced from the keychain. `load_existing` reads the keychain through the storage, not in a separate check. `MXR_KEYCHAIN=off` skips that read. This extends the IMAP/SMTP secrets decision in `other-crates.md` to OAuth caches.
**Rejected**: keychain first with a disk fallback. The Homebrew binary is ad-hoc signed, so each upgrade gives it a new identity, and macOS then refuses a non-interactive read of an item an older build created (`errSecAuthFailed`). Every daemon start logged a WARN for each Gmail account and wrote the disk copy back to an item the next build still could not read.
**Where**: `core/provider-gmail/src/auth_storage.rs`, `load_initial`; `auth.rs`, `load_existing`.

### OAuth token files are encrypted with a key that Apple's `security` tool reads
**Chosen**: Gmail and Outlook seal their token files with AES-256-GCM through `mxr-keychain`. Each provider has one random key per runtime instance in the OS secret store, under the `mxr-gmail-oauth-key` and `mxr-outlook-oauth-key` services, so a lost key affects one provider. On macOS mxr creates and reads that item through `/usr/bin/security`, because its code signature stays the same when mxr is upgraded; a test with two differently signed builds read the item without a prompt. The key goes in on standard input, since other users can read process arguments. A new key never replaces an existing one, and mxr reads it back before it encrypts anything. Store calls stop after 15 seconds. A plain file is sealed when it loads.
A store that cannot be read is not a lost sign-in: `load_existing` succeeds, `access_token` returns a retryable error and tries the key again on each call, and an encrypted file is never overwritten. A key that is gone, or does not match, loads as an empty cache, so the daemon starts and the account asks for a sign-in. The sign-in and account-test paths use `load_usable`, which does not count such a file as signed in.
Outlook reads its file for each new access token instead of keeping a cache. A locked store returns `SignInLocked`, whose text the daemon classifies as temporary, and a lost key returns no tokens. It tries to encrypt an old plain file once per start, so a server with a broken store does not wait at every connection.
Without a secret store, or with `MXR_KEYCHAIN=off`, the file stays plain, so headless hosts keep working.
**Rejected**: calling the Security framework from mxr, which ties the item to one ad-hoc signature and fails after each upgrade; a key file beside the token file, which protects nothing; refusing to run without a secret store, which would break servers.
**Limit**: any program that runs as the same user can ask `security` for the key. This protects a copied file, a backup or a lost disk.
**Where**: `core/keychain/src/saved_tokens.rs`, `token_encryption.rs` and `token_cipher.rs`; `core/provider-gmail/src/auth_storage.rs`, `read_disk_token_cache`; `core/provider-gmail/src/auth.rs`, `load_saved`; `core/provider-outlook/src/auth.rs`, `TokenFile`.

### Receiver verdicts need one aligned signature and the earlier of two signed clocks
**Chosen**: a sender signature must be exactly one aligned signature, failed ones included, so adding bogus signatures cannot pick a new identity for an intact replay. Both signed clocks must be non-future and the earlier is used, so old evidence is never freshened. The pin is checked before DNS and again against the validated chain.
**Rejected**: first-match signatures; using the later clock.
**Where**: `core/mail-parse/src/receiver_arc.rs`, `verify_inner`.

### Delivered-To is read only from a column-0 header scan that we delimit ourselves
**Chosen**: `Delivered-To:` counts only when the block is well formed. We normalise line endings, split at the first blank line, skip folded continuations, count only the first physical line, and return empty on anything ambiguous. The residual risk is bounded: the caller picks only among the account's owned addresses, and the effective From shows at dry-run and send-confirm.
**Rejected**: a permissive parser (it strips leading CRLF/WSP and recovers a missing separator, which promotes a sender-controlled body line); rewriting an invalid header name when serialising (it would synthesise a real header, so the pair is dropped).
**Where**: `core/mail-parse/src/lib.rs`, `delivered_to_addresses` and the header serialiser.

### Sync batches commit once per chunk, and the lexical index commits before counts and cursor
**Chosen**: after a batch SQLite has the envelope and body and Tantivy the lexical corpus. Semantic chunk prep is left to the daemon's post-sync step. Writes use the store's batched path (one transaction per chunk). The page is consumed so two copies of each body are never alive. Reply pairs resolve after the batch so same-batch parents pair directly. Labels are skipped during backfill; counts are recalculated every batch.
**Rejected**: about eight commits per message through the single writer; semantic prep inside sync.
**Where**: `core/sync/src/engine.rs`, `sync_account_reporting`.

### Sync reads stored ids back and tracks vacated threads
**Chosen**: the store keeps the id an existing row already has, so the engine reads ids back off the page and the index, reply pairs and daemon list use those. A message that moves threads adds its old thread to the touched set, tombstoned if emptied.
**Rejected**: using provider-supplied ids (rows and index would disagree).
**Where**: `core/sync/src/engine.rs`, `sync_account_reporting`.

### Sync keeps a stored message's thread when the provider has no thread ids
**Chosen**: for a provider without native threading, the engine looks up the thread of each message in the batch that is already stored and keeps it. Such a provider gives every fetched message a new thread id, so a message fetched again after a flag or label change would otherwise leave its conversation.
**Rejected**: letting the rethread pass repair it (it reads only the newest 10,000 messages, so an older message would stay split); keeping the stored thread for every provider (Gmail's API reports real thread moves).
**Where**: `core/sync/src/engine.rs`, `stored_threads`; `core/store/src/message.rs`, `thread_ids_by_provider_id`.

### IMAP rethreading reads only the fields it needs
**Chosen**: After a sync page changes mail, accounts without native threading regroup their newest 10,000 messages. The store reads the IDs, threading headers, subject and date. The engine moves the strings into `threading_input`. The threader borrows that slice and groups headerless replies by subject. The query matches `list_envelopes_by_account` by sorting on stored `sort_date` descending, then ID descending. Future dates can share a clamped `sort_date`. This order determines which message keeps a duplicate `Message-ID`.
**Rejected**: Loading full envelopes fetched unused addresses, snippets, labels and keywords and kept two copies of the threading headers. Skipping a pass could miss a late parent, a deleted root or a subject match outside the page.
**Where**: `core/sync/src/engine.rs`, `rethread_account`, `core/store/src/rethread.rs`, `list_threading_rows_by_account`.

### Reading and Paper trail mail keeps INBOX at screening
**Chosen**: they are views over the inbox, so their mail keeps INBOX like allowed mail.
**Rejected**: dropping INBOX (the sender's new mail leaves the place the user just moved them to).
**Where**: `core/sync/src/engine.rs`, `apply_screener_decision`.

### Outbound HTML from a caller goes out as base64 bytes; mxr-generated HTML stays quoted-printable
**Chosen**: a caller's designed HTML is base64 and passed as bytes so it round-trips exactly. Inline assets wrap the alternative in multipart/related. Invite replies omit the text/html half because calendar servers match only the calendar part. Inline assets are loaded up front so each future owns its inputs.
**Rejected**: quoted-printable and string bodies (lettre canonicalises line endings to CRLF); multipart/mixed (inline images render as attachments); borrowing `&InlineAsset` across the await (rustc rejects it under the boxed `#[async_trait]` return type).
**Where**: `core/outbound/src/email.rs`, `build_message_with_id_and_parts`; `attachments.rs`, `load_inline_assets_async`.

### Outbound HTML validation refuses what it cannot check
**Chosen**: over the parser budget, or if the HTML helper died or timed out, the document is refused. The nested parses run on parts of the same document. `<animate>`, `<foreignObject>` and SVG animation are refused outright. A content-ID that could end a header line is refused. The plain-text alternative always has a tag-strip fallback so a sent message always has text.
**Rejected**: a weaker linear scan (it cannot see attribute counts or entities); sanitising (the caller holds their exact source and can fix it).
**Where**: `core/outbound/src/html.rs`, `validate_html`, `generate_text_alternative`; `attachments.rs`, `validate_cid`.

### A non-empty From must parse in every compose mode, and clearing intent keeps the original
**Chosen**: a bad From is a hard error and never falls through to the account primary. Clearing `intent:` keeps the draft's intent. An HTML draft is guarded on the way back in so conversion to markdown cannot orphan its inline assets.
**Rejected**: silent fallback to the primary; downgrading a reply to a new message.
**Where**: `core/compose/src/lib.rs`, `validate_draft_with_mode`; `draft_codec.rs`, `apply_edited_compose_file`.

### Demo attachment ids are derived and scoped to the account
**Chosen**: ids derive from the message so regeneration is stable, and include the account because both demo accounts number messages from 1.
**Rejected**: unscoped ids (`attachments.id` is the primary key, so the second account to sync steals the first's row).
**Where**: `core/provider-fake/src/fixtures.rs`, `demo_attachments`.

### TCP transport is loopback-only on both ends
**Chosen**: a bind or connect to a non-loopback address is refused before a socket opens, because the token travels in plaintext. The connector never advertises the token for a non-loopback target. Remote access goes through `dial-stdio` over SSH.
**Rejected**: remote TCP without TLS.
**Where**: `core/transport/src/tcp.rs`, `bind`, `connect`.

### UDS bind records its socket identity and cleanup never unlinks a successor's socket
**Chosen**: after bind the transport captures the socket file's identity and fails the bind if `stat` fails; a failed bind unlinks its own file. Cleanup unlinks only when the identity matches, because during an upgrade restart a successor can re-bind the path while the old daemon drains. A missing peer credential drops that one connection instead of fabricating a peer or ending the accept loop.
**Rejected**: unconditional unlink; falling back without identity.
**Where**: `core/transport/src/uds.rs`, `bind`, `accept`, `cleanup`.

### The command transport kills its child on drop and a stopped memory transport refuses connects
**Chosen**: the child gets a kill signal when the stream drops, reaping is best effort, and normal completion does not rely on it. A stopped in-memory listener fails `connect` atomically with enqueue.
**Rejected**: leaking the child; handing back a client whose server end is never accepted.
**Where**: `core/transport/src/cmd.rs`, `connect`; `memory.rs`, `connect`.

### html-worker keeps the inherited hard limit, runs with a clean environment, and retries once on a fresh helper
**Chosen**: the helper never changes the hard rlimit; the soft limit's SIGXCPU ends it. On memory exhaustion it aborts. The helper gets a cleared environment and its own process group. One retry on a fresh helper tells a bad input from an OS kill; a second death marks the input bad. Slow inputs are not retried.
**Rejected**: raising or lowering the hard limit; retrying slow inputs; sharing the terminal's process group.
**Where**: `core/html-worker/src/limits.rs`; `supervisor.rs`, `spawn`, `run_blocking`.

### Generic IMAP archive and trash resolve aliases, auto-provision when absent, and fail closed with Unsupported
**Chosen**: `resolve_folder_for_label` matches RFC 6154 special-use flags first, then exact folder names, then curated leaf aliases (`Archive`, `Archives`, `Trash`, `Deleted Items`, `Deleted Messages`, `Deleted`, `Bin`) using the folder's advertised delimiter when present and falling back to `/` and `.` when absent, returns `Some("INBOX")` when LIST omits INBOX as the standard fallback, and otherwise returns `None` when no listed folder matches instead of inventing a synthetic folder name. Configured `archive_folder` and `trash_folder` overrides take precedence and are wired from `SyncProviderConfig::Imap`. Destination validation and capability checks run before `UID STORE` flag changes so checked capability or destination failures do not leave partial flag mutations (a later server-side move error after `UID STORE` still leaves the flag change). Copy-only archive additions do not require `MOVE` or `UIDPLUS`; moves require `MOVE` or `UIDPLUS` and multi-copy deletes require `UIDPLUS`, returning `MxrError::Unsupported` (mapped to `IpcErrorKind::Unsupported`) when unsupported or when `CREATE` fails. Archiving a non-INBOX message by removing `INBOX` is a no-op. Removing a message from its only non-INBOX folder without a destination never calls `delete_selected_message`: it moves to an existing Archive folder or returns `MxrError::Unsupported`. Gmail-over-IMAP with `X-GM-EXT-1` and All Mail keeps in-place `X-GM-LABELS` mutations.
**Rejected**: Falling back to synthetic `"ARCHIVE"`, `"Trash"`, or unlisted custom folder names (causes `NO [TRYCREATE]`), applying flag changes before validating destinations, silently dropping INBOX archives, or expunging non-INBOX mail on unlabel.
**Where**: `core/config/src/types.rs` `SyncProviderConfig::Imap`; `core/daemon/src/state.rs`; `core/provider-imap/src/config.rs`; `core/provider-imap/src/folders.rs`; `core/provider-imap/src/lib.rs` `resolve_folder_for_label`, `ensure_system_folder`, `apply_modify_labels_generic`, `apply_trash`; `core/core/src/error.rs` `MxrError::Unsupported`; `core/daemon/src/handler/error.rs`.

### IMAP MessageId derives from a move-invariant key while provider_id stays mailbox:uid
**Chosen**: `derive_imap_message_id` hashes `X-GM-MSGID` (`imap:gm`) when present, otherwise normalized RFC 5322 `Message-ID` (`imap:msgid` via `mxr_core::text::normalize_message_id_header`), and falls back to `mailbox:uid` (`imap`) only when neither exists. `provider_id` remains `mailbox:uid` for IMAP `FETCH`, `STORE`, and `MOVE` routing. Legacy `imap:<mailbox>:<uid>` rows reconcile in place on move for both `imap:msgid` and `imap:gm` incoming IDs when `(account_id, message_id_header_norm, from_email, subject)` uniquely match. Undo reads the message's current `provider_id` from the store rather than the pre-move snapshot `provider_id`.
**Rejected**: Hashing `mailbox:uid` unconditionally, which changed `MessageId` on every move and broke undo snapshots, snooze, semantic chunks, and open views.
**Where**: `core/provider-imap/src/parse.rs` `derive_imap_message_id`; `core/store/src/message.rs` `upsert_envelope_tx`; `core/daemon/src/handler/mutations.rs` `restore_snapshot`, `restore_flag`, `ingest_sent_message`; `core/daemon/src/handler/mod.rs` `apply_snooze`.

### Gmail API derives MessageFlags::ANSWERED from sent replies for search parity
**Chosen**: Gmail API batches and `Store::sync_answered_flags_for_batch` set `MessageFlags::ANSWERED` on parent messages matched by outbound or `SENT` non-draft replies using one precedence order: normalized `In-Reply-To` when present, else reverse `References` when present, else same-thread fallback when reply headers are absent and native threading is enabled. Newly answered rows enqueue `search_reindex_pending` inside the same transaction and clear the pending marker only after lexical indexing succeeds. `upsert_envelope_tx` preserves stored `ANSWERED` across re-syncs for non-IMAP accounts and for non-draft `i_replied` reply pairs, so `is:answered` matches identically on Gmail API and IMAP.
**Rejected**: Leaving `MessageFlags::ANSWERED` unset on Gmail API (breaks `is:answered` parity), falling back to `References` or thread order when an explicit `In-Reply-To` parent is simply not yet synced, or clearing `search_reindex_pending` before search commit succeeds.
**Where**: `core/provider-gmail/src/parse.rs` `apply_answered_flags_in_batch`; `core/provider-gmail/src/provider.rs` `sync_messages`; `core/store/src/reply_pairs.rs` `sync_answered_flags_for_batch`; `core/store/src/message.rs` `upsert_envelope_tx`; `core/sync/src/engine.rs`; `core/daemon/src/handler/mutations.rs` `ingest_sent_message`.

### Gmail asks for `gmail.modify` only, and a wider saved grant still counts
**Chosen**: `GMAIL_SCOPES` holds one scope. It covers every Gmail call mxr makes, including send and drafts. `DiskTokenStorage::get` returns a saved token when its scopes include all the requested ones, so accounts that granted the earlier three scopes keep working without a new sign-in.
**Rejected**: keeping `gmail.readonly` and `gmail.labels`, which `gmail.modify` already includes and which Google's verification would ask us to justify; an exact match on scopes, which would sign out every existing Gmail account.
**Where**: `core/provider-gmail/src/auth.rs`, `GMAIL_SCOPES`; `core/provider-gmail/src/auth_storage.rs`, `get`.

### Mail settings discovery sends the domain, never the address, and trusts only TLS servers
**Chosen**: the order is known domains, the MX host, settings the domain publishes over HTTPS, then Mozilla's Thunderbird database and SRV records, then the Thunderbird entry for the MX host's domain. Requests go through the guarded fetcher and carry only the domain. Results without TLS, with OAuth-only login, or with an IP, localhost or private host name are ignored. A lookup that finds nothing returns `unknown`, and the user enters the servers.
**Rejected**: guessing `imap.<domain>` and testing it, which would send a password to a host nobody named; plain HTTP autoconfig, which lets a network attacker choose the server; sending the address to the domain, which some autoconfig servers accept.
**Where**: `core/daemon/src/account_discovery.rs`, `discover`; `core/reading/src/fetch.rs`, `Accept::MailSettings`.
