# Store, web bridge, protocol, core and client

Paths are relative to the repository root.

### A retained archive review is reloaded from the journal, never rebuilt from the caller's buffer
**Chosen**: Reload the retained review by operation id.
**Rejected**: Trusting the caller buffer: a lost buffer would create a new identity for the same operation.
**Where**: crates/client/src/archive.rs `wait_archive`

### Draft attachments attach with the reviewed owner's revision, before any send or provider effect
**Chosen**: Attach resources under the revision the owner reviewed, ahead of any send.
**Rejected**: Attaching after effects start, which could act on an unreviewed revision.
**Where**: crates/client/src/draft_attachment_upload.rs `tests`

### Byte reviews follow the session: kept on the same connection, dropped on a different one
**Chosen**: Carry draft attachment previews over to a fresh connection only when it is the same daemon connection.
**Rejected**: Always carrying them: reviews for a different daemon would be trusted without being reviewed again.
**Where**: crates/client/src/connection.rs `is_paired_remote`

### Connection setup is hidden; ordinary request ids stay unchanged
**Chosen**: Authenticate, then declare the cooperative profile, with setup requests on id 0; neither releases events ahead of its ack. A connector that sets `pipelines_declaration` sends its first request before the declaration ack and reads the ack first. The WSS remote does so only when the gateway's upgrade response carries `x-mxr-declaration-pipelining`; an older gateway reads only the declaration from a coalesced message and would strand the request.
**Rejected**: Consuming ordinary correlation ids in setup, which would shift bridge-supplied start ids. Waiting for the ack on WSS, which cost one proxied round trip (about 0.5 s over a tailnet) per command.
**Where**: crates/client/src/connection.rs `setup_request`; crates/client/src/connection.rs `await_declaration`; crates/web/src/remote_gateway.rs `forward_buffered`

### Version checks ask for the daemon identity, not the full status
**Chosen**: The CLI pre-check and supervised connections send `GetDaemonIdentity`, which reads no store. A daemon that drops the connection on it gets a second connection with `GetStatus`.
**Rejected**: `GetStatus` for every check: it reads accounts, counts, sync state and recovery with 2 s budgets, and ran once per CLI command and twice per hosted-web request.
**Where**: crates/client/src/connection.rs `connect_with_identity`; crates/cli/src/server.rs `fetch_daemon_status_snapshot_from_path`

### Reader and writer pools bound SQLite memory, close idle readers, and keep temp tables in memory
**Chosen**: Up to four read-only reader connections (`min_connections(0)`, `idle_timeout(5s)`, `max_lifetime(None)`) with `cache_size=-2048` (2 MiB each), a single long-lived writer with `cache_size=-1024` (1 MiB), `soft_heap_limit=12582912` (12 MiB), `journal_size_limit=67108864` (64 MiB), `statement_cache_capacity(16)`, and `temp_store=MEMORY` on both pools and backup staging databases. `Store::shrink_memory` clears cached prepared statements and runs `PRAGMA shrink_memory` periodically on the writer and any idle readers. `conversation_summaries` streams rows directly instead of building one `json_group_array` string in SQLite. `BACKGROUND_DB_PERMITS` stays at 1 so interactive view reads keep three concurrent reader slots.
**Rejected**: `cache_size=-32768` across six permanent connections (retains ~192 MiB of page cache while the OS page cache already caches `mxr.db`), single-string `json_group_array` aggregation on large mailboxes (multi-tens-of-MiB spike per cold view load), and `temp_store=FILE` (risks spilling plaintext mail into `/tmp` or `/var/tmp`).
**Where**: `crates/store/src/pool.rs` `READER_CACHE_SIZE`, `WRITER_CACHE_SIZE`, `SQLITE_SOFT_HEAP_LIMIT`, `Store::shrink_memory`; `crates/store/src/conversation_summaries.rs` `conversation_summaries`; `crates/daemon/src/state.rs` `BACKGROUND_DB_PERMITS`

### Pairing and proof handshakes against a saved remote origin use a 30 second timeout
**Chosen**: SETUP_TIMEOUT and the remote connection timeout are 30s.
**Rejected**: Five seconds: it was not enough for a loopback gateway reached through a proxy and tailnet relay.
**Where**: crates/client/src/remote_connection.rs `authority`; crates/client/src/selected_daemon.rs `SETUP_TIMEOUT:`

### A host paired with itself reads its own daemon over the Unix socket
**Chosen**: before it dials a saved remote origin, the client tries the local socket. It uses that daemon only when the protocol matches and the daemon's archive has the saved `workspace_id` and `recovery_generation`; otherwise, or after 2 s, the saved remote connection runs as before. The `DeclareClient` handshake checks the protocol, and the probe then sends only `GetArchiveWorkspace`, without the client's usual `GetStatus` capability check. A registration without a recorded host identity skips the check. The client never starts a local daemon for it. The TUI takes its paired-remote read-only mode from the connection it opens, not from the saved selection. A session keeps the route its first connection chose: the reconnects of a session on its own daemon never switch to the remote, and the reverse. The workspace is the same on both routes, but the connection state differs: a remote connection sets `selected_remote`, `remote_workspace` and `remote_registration_identity`, and a local one leaves them unset. The draft attachment guard (`retain_draft_attachment_previews_from`) compares those fields, so it would refuse every reconnect that switched routes. Both routes reach the same daemon, so an outage stops both. Anyone who can open the socket already has full access to that mailbox, so the pairing's narrower grants protect nothing on that machine.
**Rejected**: Always dialling the origin. On Hume, which hosts the mailbox and stays paired to `mxr.justlivin.life` so `mxr web` can issue browser codes, `mxr accounts` took 3.9 s through Caddy and the tailnet and 0.06 s through the socket (2026-12-02). Switching the host to `--local`: it revokes the pairing and every browser session it issued. Falling back to any local daemon: D197 keeps a client free of a local daemon, and a different archive must never answer for the saved one. A restore writes a new `recovery_generation`, so a restored copy elsewhere does not match. Sending `GetStatus` in the probe: the daemon gives its status snapshot the same 2 s budget, so under load the probe gave up just before the reply. The daemon then logged a broken pipe for each probe, and the session moved to the gateway, which reaches the same daemon.
**Where**: crates/client/src/selected_daemon.rs `connect_own_host`

### Proof cleanup recreates only an unapproved proof record
**Chosen**: When start was lost or expired, rebuild just the unapproved record.
**Rejected**: Touching approved records during cleanup.
**Where**: crates/client/src/remote_connection.rs `retire_pairing`

### mxr-client re-exports TransportAddr
**Chosen**: Consumers select a daemon through mxr-client.
**Rejected**: A direct mxr-transport dependency in each consumer. The web bridge keeps its Unix-only resolver.
**Where**: crates/client/src/lib.rs `TransportAddr`

### Owned-address matching folds ASCII case only
**Chosen**: ASCII-only folding for From validation and reply membership.
**Rejected**: Unicode folding: one spelling would be dropped and the other would stop validating as a sender.
**Where**: crates/core/src/lib.rs `owned_addresses_match_ignoring_case_and_whitespace_and_keep_primary_first`

### The owned-address set fails closed: a failed rebuild keeps the old sets and the readiness gate reads false
**Chosen**: Sync writes Unknown direction when the gate is closed; a pass that began while current keeps answering from its set.
**Rejected**: Writing Inbound or a guess from a stale set.
**Where**: crates/core/src/lib.rs `stale_account_address_lookup_reads_as_not_loaded_until_replaced`

### Natural-time input is rewritten with ASCII-only normalisation so byte offsets stay identical
**Chosen**: Spans computed on the normalised text index straight into what the user typed.
**Rejected**: Unicode-changing normalisation, which would shift offsets.
**Where**: crates/core/src/natural_time/grammar.rs `tokenize`

### A skipped DST wall time is read with the offset in force just before the gap
**Chosen**: The result falls after the change, at the requested time plus the real gap, whatever its length.
**Rejected**: Assuming a one-hour gap.
**Where**: crates/core/src/natural_time/resolve.rs `offset<Tz:`

### Days, weeks and months keep wall-clock time; hours and minutes are elapsed time; arithmetic is checked
**Chosen**: "in 1d" across a clock change is the same time tomorrow. Every step returns an error on overflow.
**Rejected**: Unchecked arithmetic: a phrase with huge parts such as "999999w" would panic.
**Where**: crates/core/src/natural_time/resolve.rs `offset`

### Reply-email strings are plain templates with no Fluent or ICU dependency
**Chosen**: Placeholder syntax stays simple.
**Rejected**: Adding a localisation library for a handful of strings.
**Where**: crates/core/src/i18n.rs `str`

### A draft body is HTML or markdown, never both, and a text alternative needs an HTML document
**Chosen**: A payload carrying both bodies is rejected, even when body_markdown is empty; body_text without body_html is rejected; markdown_source is None for HTML drafts; markdown drafts always emit body_markdown, even empty.
**Rejected**: Precedence rules (ignore an empty markdown key, fall through to empty markdown, empty-string fallback): each silently drops a body or makes safety checks analyse nothing, which is how the wrong message gets sent. Omitting the key on an empty markdown body would break legacy clients that read it unconditionally.
**Where**: crates/core/src/types.rs `deserialize<D:`; crates/core/src/types.rs `itself`; crates/core/src/types.rs `legacy_payload_without_html_keys_deserialises_as_markdown`; crates/core/src/types.rs `carrying_both_bodies_is_rejected_rather_than_resolved_by_precedence`; crates/core/src/types.rs `markdown_draft_carries_body_markdown_at_the_top_level`; crates/core/src/types.rs `draft_fixture`; crates/core/src/types.rs `SendIdentity`

### SyncCursor has a custom Debug that hides the payload
**Chosen**: Logs stay bounded; use provider.describe_cursor for a richer view.
**Rejected**: Derived Debug: it could leak account-scoped tokens that adapters embed in cursors, such as Gmail page tokens.
**Where**: crates/core/src/types.rs `fmt::Debug`

### Link density uses integer arithmetic
**Chosen**: Heavy when link_count * WORDS_PER_LINK >= max(1, words).
**Rejected**: Floating point in the hot path.
**Where**: crates/core/src/types.rs `LinkDensity`

### New wire fields are optional and skipped when empty, so older peers keep decoding
**Chosen**: Additive fields default when missing and are omitted at their default; an older daemon ignores unknown keys and reads the fallback field it always read.
**Rejected**: Required fields or always-emitted fields: they would break older clients and daemons across a protocol bump.
**Where**: crates/protocol/src/lib.rs `variant`; crates/protocol/src/lib.rs `PreLabelRoleRequest`; crates/protocol/src/lib.rs `with`; crates/protocol/src/lib.rs `legacy_status_response_defaults_new_fields`; crates/protocol/src/lib.rs `account_scoped_requests_deserialize_legacy_payloads`; crates/protocol/src/lib.rs `BeforeRevise`; crates/protocol/src/search_degraded.rs `a_daemon_notice_replaces_the_generic_one_and_older_clients_ignore_it`; crates/protocol/src/types/assistant.rs `an_older_daemon_fails_a_step_rows_request_it_does_not_know`

### An unknown account colour slot degrades one account, not the whole accounts list
**Chosen**: A daemon that knows a slot this build does not yields an unknown colour for that account only.
**Rejected**: Failing the list decode.
**Where**: crates/protocol/src/lib.rs `replay_policy_is_not_silently_ignored_by_older_daemons`

### Every ClientKind tag the recorder writes must parse back
**Chosen**: The bridge turns Activity filter text into a ClientKind, so a test walks every tag.
**Rejected**: A missing arm silently drops that client's rows from a filtered view.
**Where**: crates/protocol/src/lib.rs `request_categories_cover_every_case`

### Activity types are duplicated between mxr-protocol and mxr-store
**Chosen**: Each crate has its own Tier and ActivityFilter, with converters at the boundary.
**Rejected**: Sharing one definition: protocol is a leaf crate and would pull in a heavier dependency graph. Filed as an issue because the duplication is a cost.
**Where**: crates/protocol/src/types.rs `ActivityTier`

### Request variants are grouped in core mail, app/platform and admin buckets
**Chosen**: Core mail is the stable contract; admin and maintenance are legitimate daemon features fenced off from it.
**Rejected**: One flat list of variants.
**Where**: crates/protocol/src/types.rs `from_str`

### Daemon Auth errors map to a non-401 HTTP status
**Chosen**: Auth and Provider errors map to a gateway-style status.
**Rejected**: 401: the daemon's Auth kind is the mail provider rejecting its credentials, and a 401 would make the SPA drop a valid bridge token.
**Where**: crates/web/src/auth.rs `code`

### Invalid drafts use the daemon's InvalidRequest code
**Chosen**: The bridge reuses the daemon's draft-validation code.
**Rejected**: A bridge-only code: clients would handle "fix your draft" twice.
**Where**: crates/web/src/auth.rs `IntoResponse`

### The ?token= query path authenticates only the WebSocket upgrade
**Chosen**: Handlers still read `token` for older query shapes, but regular HTTP routes authenticate from the header only.
**Rejected**: Query tokens on every route.
**Where**: crates/web/src/auth.rs `ensure_authorized_with_query_token`; crates/web/src/router.rs `app_with_state`

### All protected /api/v1 routes sit behind one auth layer; only health and the handshake are public
**Chosen**: Handlers keep their own checks as defence in depth.
**Rejected**: Per-handler auth only: a new route could be added without auth by forgetting a call.
**Where**: crates/web/src/router.rs `app_with_state`

### The compression layer must not buffer the event stream
**Chosen**: Only JSON, the SPA and its assets compress; images and text/event-stream are left alone.
**Rejected**: Compressing everything.
**Where**: crates/web/src/router.rs `openapi_json`

### HTTP route limit defaults mirror the protocol's serde defaults
**Chosen**: Constants in the insight, place, record and todo routes repeat the protocol defaults.
**Rejected**: Importing them: they are private to mxr-protocol. An omitted limit must behave the same over HTTP and IPC.
**Where**: crates/web/src/insight_routes.rs `DEFAULT_OWED_REPLY_LIMIT:`; crates/web/src/place_routes.rs `DEFAULT_PLACE_LIMIT:`; crates/web/src/record_routes.rs `DEFAULT_RECORD_LIMIT:`; crates/web/src/todo_routes.rs `DEFAULT_TODO_LIMIT:`

### Sidebar navigation is built across every in-scope account, with the starred flag standing in for a missing Starred label
**Chosen**: System labels and counts come from all in-scope accounts; Starred lists by flag, so an IMAP account without a Starred label still gets an item; an older daemon that ignores all_accounts or lacks the counts request falls back to the default account's data.
**Rejected**: Using only the default account's labels: another account's mailbox would be missing or miscounted.
**Where**: crates/web/src/chrome.rs `build_bridge_chrome`; crates/web/src/chrome.rs `build_sidebar_sections`; crates/web/src/lib.rs `thread`; crates/web/src/mailbox_threads.rs `ThreadLens<`; crates/web/src/mailbox_threads.rs `load_thread_page`

### Only lenses whose IPC request takes an offset paginate
**Chosen**: A subscription drilldown runs through Request::Search and paginates; saved-search and subscription-overview lenses do not.
**Rejected**: Faking pagination over requests with no offset.
**Where**: crates/web/src/chrome.rs `load_mailbox_selection`; crates/web/src/lib.rs `open_commitment_counts`

### Compose autosave and explicit retry write revisions under separate rules
**Chosen**: Automatic saves keep the editor's private destination; only an explicit retry submits its original observed revision; a lost create response reuses the identity written before submission; two unsaved views cannot both act once one saves.
**Rejected**: Letting any save submit a stale revision: a second view would perform effects with text a revised snapshot now owns.
**Where**: crates/web/src/lib.rs `update_compose_session`; crates/web/src/lib.rs `persist_compose_draft`; crates/web/src/lib.rs `submit_compose_draft`; crates/web/src/lib.rs `send_compose_session`; crates/web/src/lib.rs `RestoredComposeSession`

### Compose session files are written token-first, with sidecar metadata, and restored on partial failure
**Chosen**: The token is written before metadata so a crash cannot detach bytes; tokens without metadata block later saves; if the second replace fails the previous coherent file is restored and the accepted snapshot kept; recovery ownership is bridge-written metadata.
**Rejected**: A filename convention for ownership, and metadata-first writes that could leave bytes detached.
**Where**: crates/web/src/lib.rs `update_compose_session`; crates/web/src/lib.rs `send_compose_session`; crates/web/src/lib.rs `discard_compose_session`; crates/web/src/lib.rs `compose_recovery_source`; crates/web/src/lib.rs `write_draft_session_metadata`; crates/web/src/lib.rs `preserve_compose_snapshot`; crates/web/src/lib.rs `refresh_compose_session`

### A restored compose session owns a fresh copy; the stored draft owns its reply mode
**Chosen**: Explicit reopen copies the recovery file; autosave never enters that path; opening from another message or mode must not flip the stored intent.
**Rejected**: Sharing the remembered recovery file with another tab that may still edit or discard it.
**Where**: crates/web/src/lib.rs `set_compose_audience`; crates/web/src/lib.rs `restore_compose_session`

### An HTML draft that the markdown composer cannot edit returns 409 and is refused before any scratch file exists
**Chosen**: 409, not 502: the daemon is healthy and the draft intact, so the client must not retry. The check runs first and the body match is exhaustive. The draft list exposes content_kind so a client knows before opening.
**Rejected**: 502 or a late refusal: clients would retry, and an orphaned compose file would remain on every attempt.
**Where**: crates/web/src/lib.rs `update_compose_session`; crates/web/src/lib.rs `restore_saved_draft_session`; crates/web/src/lib.rs `subscription_summary_view`

### A committed send never fails because of leftover session files
**Chosen**: Cleanup problems become warnings. After a send the session file and invite sidecar go; the attachment directory stays because the stored draft reads those files when the send fires.
**Rejected**: Failing the request: the client would put the reply back and a retry would send it again under a new draft id.
**Where**: crates/web/src/lib.rs `SessionCleanup`; crates/web/src/lib.rs `upload_compose_attachment`

### Safety checks and promise lookups store nothing under the draft id
**Chosen**: The draft built from the file is read-only for these routes; override tokens are keyed by blocker kind.
**Rejected**: Persisting a draft just to check it.
**Where**: crates/web/src/lib.rs `suggest_compose_collaborators`; crates/web/src/lib.rs `save_compose_session`; crates/web/src/promise_routes.rs `record_promise`

### Invite-with-comment sessions persist a trusted triple and rebuild the iTIP reply at send time
**Chosen**: Only (source, attendee, partstat) is stored in the sidecar; the ICS is rebuilt server-side at the send choke point; From is the matched ATTENDEE alias.
**Rejected**: Persisting ICS bytes: they would be trusted from the sidecar.
**Where**: crates/web/src/lib.rs `create_compose_session`; crates/web/src/lib.rs `RestoredComposeSession`

### Reply, forward and invite sessions seed From with the message's own account address
**Chosen**: The daemon-computed default From for that account; New uses the default account's address.
**Rejected**: The global default account's address: a reply on another account would seed an address it does not own.
**Where**: crates/web/src/lib.rs `create_compose_session`

### A draft's kind stays `new` and its intent rides beside it
**Chosen**: `draftIntent` carries reply or forward.
**Rejected**: Changing `kind`: flows that read it would break, and a client could not ask for help with the stored draft.
**Where**: crates/web/src/lib.rs `saved_draft`

### Attachment copies are deduplicated by source, with UUID-named destinations
**Chosen**: Repeated references reuse one copy; equal basenames from different directories get distinct names.
**Rejected**: Name-based destinations that collide.
**Where**: crates/web/src/lib.rs `copy_recovery_attachments`

### The send response carries draft_id and message_id so a client can chain POST /mail/reminders
**Chosen**: The raw receipt is kept for existing readers; a bare Ack leaves the ids null.
**Rejected**: Making clients re-find the sent message.
**Where**: crates/web/src/lib.rs `send_compose_session`; crates/web/src/routes_v6.rs `save_draft_local`

### Omitted search sort defers to the daemon's default_sort
**Chosen**: The bridge sends nothing, the response reports "default".
**Rejected**: Hard-coding a sort in the bridge.
**Where**: crates/web/src/lib.rs `search`; crates/web/src/lib.rs `triage`

### Global sync has its own endpoint; the existing sync route stays scoped to the default account
**Chosen**: Additive endpoint.
**Rejected**: Widening the old route: older SPAs would change behaviour against a newer bridge.
**Where**: crates/web/src/lib.rs `trigger_sync_all`

### The event WebSocket also reads the browser side
**Chosen**: The bridge selects over daemon events and client frames.
**Rejected**: Reading only daemon events: a closed tab would keep the daemon socket open until a send fails.
**Where**: crates/web/src/lib.rs `bridge_events`

### Contact suggestions keep one entry per address, scanning past the limit
**Chosen**: Case-insensitive dedupe; the first row with a name supplies it; the scan reads 20x the limit.
**Rejected**: Cutting at the limit: duplicates would use up slots and names could be missed.
**Where**: crates/web/src/routes_v6.rs `contacts_autocomplete`; crates/web/src/routes_v6.rs `RelationshipProfileQuery`

### Remote browser access never derives trust from forwarded headers or URLs
**Chosen**: The proxy must preserve Host; the bridge credential comes from a private middleware header, never returned; the single-use code is typed into a clean form, never carried in URL or query; the editor shell, filesystem helpers and host admin have no remote authority; native gateway clients never send Origin; form POST Origin `null` is tolerated.
**Rejected**: Trusting forwarded headers, query codes or URL tokens.
**Where**: crates/web/src/remote_browser.rs `browser_security_headers`; crates/web/src/remote_browser.rs `cookie`; crates/web/src/remote_browser.rs `authorize`; crates/web/src/remote_browser.rs `authenticate`; crates/web/src/remote_gateway.rs `session`

### The gateway never drops a stopping notice because the provider also finished
**Chosen**: Both a ready response and an event can arrive in one poll; the notice is sent first.
**Rejected**: Treating the finished provider as the end.
**Where**: crates/web/src/remote_gateway.rs `tests`

### The workspace owner is checked before the body is read
**Chosen**: A stale request cannot create files or upload bytes.
**Rejected**: Reading the body first.
**Where**: crates/web/src/workspace_owner.rs `sidecar_owner`

### Account colour and identity tag are picked and written in one transaction, then stay put
**Chosen**: First-free choice among held values; ON CONFLICT leaves them alone; a rename keeps the stored tag.
**Rejected**: Absolute ranking and re-deriving the tag from the name: renaming Work to Office moved other accounts' tags.
**Where**: crates/store/src/account.rs `insert_account_reserving`; crates/store/src/account.rs `list_accounts`; crates/store/src/account.rs `tag_of`

### Restore compares legacy bundles against their immutable schema, not today's migrated schema
**Chosen**: Backup restore stages the bundle in the schema it was written with, rebuilds data introduced later (thread pages, receipts, labels' roles) and stamps the migrated staging version.
**Rejected**: Comparing against the current schema: older bundles would fail or lose protections, such as an unsubscribe receipt.
**Where**: crates/store/src/backup.rs `inventory`; crates/store/src/backup.rs `populate`; crates/store/src/backup.rs `retire_restored`

### Derived state is published in the same writer transaction that reads its inputs
**Chosen**: Take the writer transaction (BEGIN IMMEDIATE where needed) before reading; settled reads use one SELECT on one snapshot.
**Rejected**: Read-then-write across transactions: a late builder could publish facts from before a read, label, facet or input edit.
**Where**: crates/store/src/analytics.rs `super::Store`; crates/store/src/analytics.rs `backfill_message_list_ids`; crates/store/src/category_rules.rs `snapshot`; crates/store/src/conversation_summaries.rs `conversation_summaries<T:`; crates/store/src/conversation_summaries.rs `tests`; crates/store/src/assessments.rs `save_assessment_facets`; crates/store/src/todos.rs `upsert_accepted_promise_todo`; crates/store/src/todo_resolution_queue.rs `input_is_current`; crates/store/src/message_arrivals.rs `message_reports_delivery_problem`

### Bogus Date headers are floored or cut off, not trusted
**Chosen**: Epoch-0 dates are floored at year 2000; future dates are cut off or treated as undated; arrival time (stored_at) drives freshness.
**Rejected**: Trusting Date: a 1970 message would rank as the stalest thread forever, and a future one would pin a thread to the top of every lane.
**Where**: crates/store/src/analytics.rs `list_stale_threads`; crates/store/src/contacts.rs `list_contact_decay_at`; crates/store/src/desk.rs `desk_conversation_messages`; crates/store/src/thread_preview.rs `thread_previews`; crates/store/src/arrivals.rs `a_date_header_ahead_of_the_clock_arrives_when_mxr_stored_it`; crates/store/src/pool.rs `reader`

### To-do and promise upgrades never merge histories the user has acted on
**Chosen**: Aliases rather than moves; automatic rows only move when nothing took the key; undo revokes suppression; a user row copies no text from mail; the user's latest answer wins.
**Rejected**: Merging: the user's exact Undo snapshots and decisions would be lost.
**Where**: crates/store/src/asks_todos.rs `adopt_asks_payment_identities`; crates/store/src/asks_todos.rs `adopt_asks_same_source`; crates/store/src/asks_todos.rs `fresh_asks_todos`; crates/store/src/asks_todos.rs `upgrade_asks_todo`; crates/store/src/asks_commitments.rs `crate::Store`; crates/store/src/asks_commitments.rs `unique_commitment_todo`; crates/store/src/contact_commitments.rs `resolve_contact_commitment`; crates/store/src/records.rs `edit_in_tx`

### Read before write so common scans take no writer lock
**Chosen**: A read first; the write transaction re-checks.
**Rejected**: Writing unconditionally: it would queue behind the writer.
**Where**: crates/store/src/asks_todos.rs `adopt_asks_reference_identity`; crates/store/src/asks_todos.rs `adopt_asks_same_source`; crates/store/src/mutation_jobs.rs `read_archive_workspace`

### Hot queries are shaped to keep SQLite on the intended index
**Chosen**: Requested ids outermost, UNION ALL for disjoint sets, account prefix enumerating the small table, open rows found by state index.
**Rejected**: Natural SQL: an account index scan makes projection quadratic or scans the mailbox.
**Where**: crates/store/src/asks.rs `ASKS_FOR_MESSAGES:`; crates/store/src/asks.rs `FACETS_FOR_MESSAGES:`; crates/store/src/places.rs `mode_candidates_sql`; crates/store/src/record_subscriptions.rs `tests`; crates/store/src/todos.rs `find_todo_ids_by_prefix`; crates/store/src/conversation_summaries.rs `save_conversation_summaries`

### Deleting a message clears everything derived from it, inside the deletion transaction
**Chosen**: Trigger-cleared projections, receipts, briefings, relationship summaries, detected to-dos, records and decision evidence are cleared or recomputed; the user's own to-dos stay without text copied from the mail; counterparties are read before the transaction and resolved again inside.
**Rejected**: Leaving derived text behind: model text and evidence would outlive the mail.
**Where**: crates/store/src/message_deletion.rs `module`; crates/store/src/message_deletion.rs `delete_messages_and_derived`; crates/store/src/message_deletion.rs `super::Store`

### A delete costs what it deletes, not the size of the mailbox
**Chosen**: An IMAP server without QRESYNC makes every sync report each absent UID as deleted, including UIDs mxr never stored. For a list longer than one bind chunk, the store first reads the account's stored ids and keeps only the matches. With no match it returns without opening a write transaction. `CROSS JOIN` makes the joins start from the affected ids.
**Rejected**: Sending the whole list into the write transaction. On a mailbox with 122k messages and 13,829 absent UIDs, SQLite scanned `messages` twice on each sync with the writer held, because the temporary table has no statistics. Remembering absent UIDs in the provider was also rejected, because a sync that fails after the provider reports a deletion would lose it.
**Where**: crates/store/src/message_deletion.rs `stored_among`, `RETAINED_MESSAGES_SQL`, `MARK_DELETING_SQL`

### File and index cleanup owed to a deleted message survives a crash and is cancelled if the id returns
**Chosen**: The cleanup is recorded with the delete; storing a message whose id was deleted before (an IMAP UID reused) removes the pending entry under the cleanup lock.
**Rejected**: Cleanup in memory only: a failed pass or crash loses it. Without the cancel, cleanup would hit a live message's files.
**Where**: crates/store/src/message_deletion.rs `delete_messages_and_derived`; crates/store/src/sync_upsert.rs `apply_sync_upserts`; crates/store/src/sync_upsert.rs `tests`

### Message upsert keeps one row per (account, provider id) and does not clobber prior values
**Chosen**: Version 0.4.52 changed MessageId derivation, so a fresh sync can compute a different id for an existing message; the natural key decides. body_word_count is preserved; first seeing INBOX mail is not an unarchive.
**Rejected**: Trusting the derived id alone: duplicates after the upgrade.
**Where**: crates/store/src/message.rs `StoredEnvelope`; crates/store/src/message.rs `upsert_envelope_tx`

### Label upserts write only on a real change, and counts belong to recalculation
**Chosen**: Sync upserts every label every pass, so identical rewrites are skipped; ON CONFLICT never overwrites counts.
**Rejected**: Rewriting each pass: cached mode views would count changes and the WAL would grow.
**Where**: crates/store/src/label.rs `upsert_label`; crates/store/src/label.rs `list_labels_by_account`; crates/store/src/label.rs `find_labels_by_provider_ids`

### A label recount reads unread messages once, from a partial index
**Chosen**: Migration 125 indexes unread messages by account. The recount groups their labels in one pass and takes totals from the label index. On an account with 112k messages, page reads fell from 1,172 MB to 25 MB.
**Rejected**: Looking up every message behind every label. The recount runs after a message write in any account and holds the writer. The existing index on `flags` was also rejected, because a small account would then read the unread mail of every account.
**Where**: crates/store/src/label.rs `RECOUNT_LABELS_SQL`; crates/store/migrations/125_unread_messages.sql

### The unknown-direction repair reads the direction index for each account
**Chosen**: The repair joins `accounts` to `messages`, so SQLite uses the index on account, direction and date. With no unknown rows in a database of 122k messages, it reads 9 pages, down from 30,549.
**Rejected**: Filtering on `direction = 'unknown'` alone. No index starts with direction, so the query read the whole table after each sync that brought mail. A partial index was also rejected, because every message belongs to a stored account and the existing index answers the question.
**Where**: crates/store/src/analytics.rs `reclassify_unknown_directions`

### Contacts refresh aggregates on a reader, writes in chunks, and prunes against the messages table
**Chosen**: Message and reply-pair changes queue affected addresses in the same transaction. A refresh takes the newest queue entry as its cutoff and reads those addresses on a reader connection. The unary `+` on the queued email lets SQLite use the `lower(from_email)` and `lower(counterparty_email)` expression indexes. The refresh writes results in chunks, then clears the queue through the cutoff. An edit during a refresh stays queued for the next run. Only one refresh runs at a time. Before pruning a contact, the writer checks whether any mail still names it. Sync keeps its trailing-edge debounce. An explicit rebuild queues every contact address.
**Rejected**: Scanning all mail on each refresh took a reader connection away from interactive queries. A single large write blocked other writers.
**Where**: `crates/store/migrations/119_contacts_dirty.sql`, `crates/store/src/contacts.rs`, `crates/store/src/contacts_refresh_handle.rs` and `crates/store/src/backup.rs`.

Store callers use `refresh_contacts` for queued addresses, `rebuild_contacts` for all addresses, and `contacts_refresh_pending` to check for queued work. Both refresh methods return the number of contact aggregates they process.

A backup also queues copied contacts. The first refresh after restore can then prune a contact whose last message was deleted before the backup.

### The sqlite pool uses full synchronous commits and a fixed reader count
**Chosen**: synchronous=Full; up to four readers; planner statistics after migrations; a named shared-cache memory database with an anchor connection; VACUUM INTO via a scratch connection.
**Rejected**: Weaker durability, or relying on sqlx connection recycling: authority commits must survive power loss and a replaced connection would open an empty memory database.
**Where**: crates/store/src/pool.rs `new`; crates/store/src/pool.rs `optimize_all_tables`; crates/store/src/pool.rs `empty_in_memory`; crates/store/src/pool.rs `run_migrations`

### Open-time repairs run on every open
**Chosen**: Account identity backfill and the unsubscribe receipt foreign key repair run each time.
**Rejected**: Once-only repair: a restored bundle or a dev database edited in place would stay broken.
**Where**: crates/store/src/pool.rs `apply_migration`

### Migrations are additive and forward-only
**Chosen**: New columns default so old rows decode unchanged; the hints migration drops the old per-mode rows.
**Rejected**: Rewriting rows or carrying over rows for cards that no longer exist.
**Where**: crates/store/src/pool.rs `reader`

### One autocommit statement checks the credential and owner at the same fresh snapshot
**Chosen**: Remote authority reads credential and owner in one autocommit statement, and browser launches match it. Malformed proofs consume the retry budget, lost-ACK retries bind to both proofs, one outstanding launch per registration, child sessions cannot delegate.
**Rejected**: Separate reads or the writer connection: a revocation could be missed, or reads would queue behind unrelated background work.
**Where**: crates/store/src/remote_authority.rs `revoke_remote_client`; crates/store/src/remote_authority.rs `claim_remote_pairing`; crates/store/src/remote_authority.rs `cleanup_remote_client`; crates/store/src/remote_authority.rs `tests`; crates/store/src/remote_authority/browser.rs `claim_browser_code`; crates/store/src/remote_authority/browser.rs `tests`

### Safety override tokens are single-use through one atomic UPDATE ... RETURNING
**Chosen**: used_at IS NULL in the UPDATE.
**Rejected**: Select then update: concurrent sends could both use one token.
**Where**: crates/store/src/draft_safety.rs `tests`

### Draft rows update in place, and an uncertain Sending row stays blocked
**Chosen**: Plain UPDATE with created_at absent from SET; legacy Sending rows are not auto-reset; NULL html body falls back to markdown.
**Rejected**: INSERT OR REPLACE would arm the account_id cascade. Age cannot prove a provider rejected the message.
**Where**: crates/store/src/draft.rs `draft_insert`; crates/store/src/draft.rs `list_drafts`; crates/store/src/draft_recovery.rs `tests`

### Mutation receipts count for their own account across the key upgrade
**Chosen**: A receipt stored under the bare provider id still dedupes for the row's account_id.
**Rejected**: Ignoring pre-upgrade receipts: a replay across an upgrade would repeat.
**Where**: crates/store/src/mutation_dedup.rs `record_mutation_applied`

### Unsubscribe claims fail safe
**Chosen**: A row released between two statements reads as a live claim; the caller gets a retryable error.
**Rejected**: Treating it as free: two unsubscribes could run.
**Where**: crates/store/src/unsubscribe_receipts.rs `confirm_unsubscribe`

### The Microsoft promise mirror commits with the local task
**Chosen**: Mirror and local task in one transaction; the linked task is protected before any external effect.
**Rejected**: Separate commits: a failed mirror could undo a Microsoft reopening on the next To do tick.
**Where**: crates/store/src/todo_microsoft.rs `todo_microsoft_export`; crates/store/src/todo_microsoft.rs `mark_todo_microsoft_export_unknown`

### Undated model dates are mirrored undated, not as due dates
**Chosen**: A date from before due words existed is not a due date.
**Rejected**: Nagging on an unverified date.
**Where**: crates/store/src/todo_first_run.rs `promises_for_todos`

### FTS fallback lowercases ASCII on both sides and quotes user text
**Chosen**: Addresses lowercase as the index does; hidden accounts stay hidden; both flag and label exclude hidden mail.
**Rejected**: Passing user text as FTS syntax, or trusting the flag alone.
**Where**: crates/store/src/search_fts_fallback.rs `push_filters`; crates/store/src/search_fts_fallback.rs `super::Store`; crates/store/src/search_fts_fallback.rs `search_fts_fallback`

### Sync cursors are opaque UTF-8 JSON, and an idle sync writes nothing
**Chosen**: The column is TEXT; the adapter parses; an unchanged cursor leaves the row alone.
**Rejected**: Decoding in the store, or rewriting on every idle sync.
**Where**: crates/store/src/sync_cursor.rs `super::Store`; crates/store/src/sync_cursor.rs `list_sync_cursors`

### Wrapped streams one date-bounded message scan instead of fanning out separate queries
**Chosen**: `wrapped_summary` runs four sequential queries on the reader pool: `wrapped_self_addresses` on `account_addresses`, a streamed `stream_wrapped_messages` pass into `WrappedAccumulator`, a date-first `wrapped_top_mimetype` query (`messages CROSS JOIN attachments`), and one `wrapped_reply_discipline` query on `reply_pairs`. Account-scoped `messages` queries use `account_id = ?` with date bounds so SQLite can use `idx_messages_account_date`, while global `messages` queries use `idx_messages_date`. Asymmetry is still recomputed per window instead of read from the all-time contacts table.
**Rejected**: Fanning out separate concurrent SQL queries per section (`wrapped_volume`, `wrapped_time_patterns`, `wrapped_top_contacts`, and others) and buffering whole windows with `fetch_all`. On a 100k-message mailbox that scanned `messages` many times in parallel, defeated the account-scoped composite date index via `(?1 IS NULL OR account_id = ?1)`, and held the reader pool for tens of seconds.
**Where**: crates/store/src/wrapped.rs `wrapped_summary`; crates/store/src/wrapped.rs `stream_wrapped_messages`; crates/store/src/wrapped.rs `wrapped_top_mimetype`; crates/store/src/wrapped.rs `wrapped_reply_discipline`

### The desk uses one selection for preview and write, and settled homes decide ordinary lanes
**Chosen**: Same SELECTION constant; raw response evidence only for pending mail and explicit timers; unknown-direction mail filed as sent counts as yours.
**Rejected**: Separate queries: preview and write could disagree.
**Where**: crates/store/src/desk.rs `SELECTION:`; crates/store/src/desk.rs `desk_messages_sql`

### Thread listing falls back to newest-first for Relevance and restores SQL order after a batch fetch
**Chosen**: Relevance has no meaning for threads; get_threads_batch order is re-sorted.
**Rejected**: Passing Relevance to SQL, or trusting batch order.
**Where**: crates/store/src/thread.rs `list_threads`; crates/store/src/thread.rs `get_thread_envelopes_for_model`

### History reads keep legacy evidence; only the active view depends on current asks
**Chosen**: Retiring an extractor does not hide old records; thread context retains history.
**Rejected**: Filtering history by current extractors.
**Where**: crates/store/src/contact_commitments.rs `list_open_thread_commitments`; crates/store/src/contact_commitments.rs `record_own_promise`

### Derived columns that a query did not select read as unknown, never as a wrong marker
**Chosen**: source_filed_at and source_unread stay unknown and the row keeps the neutral tier.
**Rejected**: Defaulting to a concrete value.
**Where**: crates/store/src/todos.rs `row_to_todo`

### Category override decoding distinguishes missing from explicit null
**Chosen**: Missing is a C1 snapshot; null is a C2 undo of an absent override.
**Rejected**: Collapsing both.
**Where**: crates/store/src/categories.rs `deserialize_prior_manual_decision<`

### The owned-address rule for sender history follows the daemon's
**Chosen**: The accounts row email is always owned, even after another address becomes primary and its row is removed.
**Rejected**: A separate rule: samples would diverge from the daemon's.
**Where**: crates/store/src/contact_style.rs `relationship_contacts_for_messages`; crates/store/src/contact_style.rs `row_to_contact_style`

### Activity counts bucket by UTC day
**Chosen**: Clients format to local time.
**Rejected**: Server-side local time.
**Where**: crates/store/src/user_activity.rs `activity_stats_by_source`

### A Screener decision re-assesses only the threads its sender is in
**Chosen**: The triggers mark threads that have the sender in From, To, Cc or Bcc. `human_address` reads the decision for any recipient, and the message signals read it for the author. No other input to an assessment depends on it.
**Rejected**: Every thread in the account (migration 097). On 12,000 demo messages one decision marked all 2,473 threads, and the desk, Updates, rail and Screener reads waited 19 to 38 seconds for them on a busy computer.
**Where**: crates/store/migrations/116_assessment_scope.sql

### Your own sent mail does not count as sender history
**Chosen**: `assessment_effective_thread_inputs` and the desk's candidate query ignore the author of an outbound message. An assessment reads sender history only for authors of mail that is not outbound.
**Rejected**: Every author. A send changed your own address's history, so every thread you had written in was assessed again. On the same demo mailbox the desk waited 28 seconds after one send.
Both sender indexes hold `direction`. Without it the view and the desk query read matching rows from the 25-column messages table instead of the index alone: on 3,300 messages the view took 1.4 s instead of 0.02 s, and the classifier evaluation took twice as long.
**Where**: crates/store/migrations/116_assessment_scope.sql; crates/store/src/desk.rs

### Now looks up each assessment by message ID

`FACETS_FOR_MESSAGES` pairs each requested message ID with the account ID and joins on both keys. It drops duplicate IDs and checks the policy and thread revision before returning results.

SQLite’s statistics can lag behind a new classifier policy. With a separate account filter, SQLite sometimes scanned the account’s assessments once per message. These scans pushed Now past the 12-second timeout for Raycast widgets.

Run `scripts/cargo-test -p mxr-store --lib facet_lookups_use_message_ids` to check the query plan for a new account and a new policy. The test uses the query in `crates/store/src/asks.rs`.

### Uncertain asks walk mail newest first and decide on the answer summaries
**Chosen**: `uncertain_asks` scans messages by `idx_messages_date`, newest first, and stops at the hundredth match. It filters on the small `ask_view_summaries` row (context token, revision, a `not_sure` answer) and joins the full assessment last, so the full JSON is read only for a row that passes. The joins are `CROSS JOIN` so SQLite keeps that order.
**Rejected**: filtering the full `mail_assessments` JSON. An asks assessment holds the source zones and evidence, about 48 KB on average, so a 121,000-message store read about 5.8 GB on every `mxr todo` and took 16 to 36 seconds. A stored `not_sure` column: it needs a migration and a backfill over every asks row, and the summaries already hold the answers.
**Where**: crates/store/src/asks.rs, `UNCERTAIN_ASKS`.

### The paired gateway dispatches up to 8 concurrent requests per WebSocket, pools authority calls, and keeps the session open after a 125-second timeout
**Chosen**: `RemoteAuthority` pools supervised Unix-socket connections across `remote_gateway` and `remote_browser`, caches `Authenticate` responses for 5 seconds keyed by `(client_id, sha256(mail_secret))`, and throttles `TouchSession` heartbeats to once every 20 seconds (well inside the 90-second lease). Any auth failure, `remote_host_stopping`, or daemon disconnect evicts cached entries immediately. On `/api/v1/remote/ipc`, `DeclareClient` runs sequentially first, an event reader drains daemon events into a 64-slot buffer, and up to 8 business requests run concurrently on pooled worker UDS connections with `REQUEST_LIMIT` set to 125 seconds (above the CLI's 120-second default). When one request times out, the gateway drops only that worker connection, sends a non-retryable `remote_request_timeout` error for that request ID, and keeps the WebSocket open for other requests.
**Rejected**: Dialing a fresh supervised UDS connection for every request and event, serializing all requests behind a single `IpcConnection` (which caused head-of-line blocking and forced tearing down the whole WebSocket on a single timeout), or using a 1-slot event channel that collapsed bursts into `EventsLagged`.
**Where**: `crates/web/src/remote_authority.rs`; `crates/web/src/remote_gateway.rs`, `REQUEST_LIMIT`, `MAX_IN_FLIGHT`, `EVENT_BUFFER`, `session`, `dispatch_request`.

### Asks answers from earlier policies are pruned hourly, once nothing can read them
**Chosen**: The hourly maintenance loop deletes asks rows whose policy is not current, in batches of 500, but only for a message that has a current answer and no pending projection. Migration 118 stops those deletes from marking thread history stale. The run is automatic with no preview: no reader can reach these rows, so it is cleanup of unreachable derived data, not a user-visible mutation.
**Rejected**: Keeping every policy's answers: two superseded versions held about 5 GB of a 12.6 GB store and grew with each policy bump. Deleting all non-current rows at once: `asks_before_current_policy` and `asks_before_payment_grouping` read the previous answer until the current one is projected.
**Where**: crates/store/src/asks.rs `prune_superseded_asks`; crates/daemon/src/loops.rs `prune_superseded_asks`; crates/store/migrations/118_superseded_asks_quiet_delete.sql

### Compaction is one previewed rewrite, then incremental vacuum every hour
**Chosen**: `mxr doctor --compact` (`CompactStore`) sets `auto_vacuum = INCREMENTAL` and runs `VACUUM` once, after a `--dry-run` preview and a free-disk check of twice the live data. The hourly maintenance loop then runs `PRAGMA incremental_vacuum` in steps of 1,000 pages, so freed pages return to the disk without another rewrite.
**Rejected**: A `VACUUM` in the maintenance loop: it holds the single writer for minutes on a large store and needs the disk room every time. Leaving free pages in the file: pruning stops the file growing but never shrinks it.
**Where**: crates/store/src/compaction.rs; crates/daemon/src/handler/store_compaction.rs; crates/daemon/src/loops.rs `release_free_pages`

### Message sort_date clamps future dates at write time so hot-path lists use indexes
**Chosen**: `messages.sort_date` stores `0` when `date > now + 86_400` at write time and `date` otherwise, matching Tantivy `sort_date_ts` and `thread_role_pages.latest_date`. Sort-key indexes `(account_id, sort_date DESC, id DESC)`, `(sort_date DESC, id DESC)`, and `(thread_id, sort_date ASC, id ASC)` serve list and thread ordering without temp B-trees. A message whose forged `Date` header was more than 24 hours ahead at ingest stays pinned at `0` unless re-synced with a corrected date, so forged future-dated spam cannot later jump to the top of the inbox.
**Rejected**: Evaluating `CASE WHEN date > ? THEN 0 ELSE date END` on every read, which defeated indexes, forced full-account sorts on every page, and pinned WAL frames.
**Where**: crates/store/migrations/120_messages_sort_date_and_normalized_msg_ids.sql; crates/store/src/message.rs `clamp_sort_date`; crates/store/src/thread.rs; crates/store/src/thread_preview.rs; crates/store/src/system_mailbox.rs

### Message-ID dedup and joins match a stored normalized form while keeping raw RFC headers
**Chosen**: `mxr_core::text::normalize_message_id_header` trims ASCII header whitespace (`' '`, `'\t'`, `'\r'`, `'\n'`), strips leading `<` and trailing `>`, trims ASCII header whitespace again, and ASCII-lowercases. `messages.message_id_header_norm` and `messages.in_reply_to_norm` store that form (with `NULL` for empty values) alongside the raw RFC 5322 headers; `message_id_header_norm` is indexed by `idx_messages_account_msgidhdr_norm`. Search indexing, `rfc822msgid` query parsing, dedup lookups, folder reconciliation, reply pairs, and desk/places parent lookups all share this identity.
**Rejected**: Rewriting the raw `message_id_header` column, which would alter RFC 5322 header values on replies and exports, or normalizing only in Tantivy search while SQLite matched raw equality.
**Where**: crates/core/src/text.rs `normalize_message_id_header`; crates/store/migrations/120_messages_sort_date_and_normalized_msg_ids.sql; crates/store/src/message.rs `list_envelopes_by_message_id_header`; crates/daemon/src/handler/mod.rs `same_remote_message`

### Semantic backfill advances a (date, id) keyset cursor and wraps once at the tail
**Chosen**: `list_message_ids_missing_semantic_chunks_after` and `list_message_ids_missing_semantic_embeddings_after` seek past `(date, id)` on `idx_messages_date_id` instead of restarting from the newest message on every batch. `SemanticEngine` advances the cursor only when a backfill job succeeds, resets on new mail ingest, profile change, reindex, or failure, and re-probes once from the top when a cursor scan reaches the tail before declaring nothing to do.
**Rejected**: Re-scanning the completed newest prefix on every batch (O(N^2) probes across a 108k mailbox) or adding cursor fields to the public `SemanticProfileRecord` wire schema.
**Where**: crates/store/src/semantic.rs `list_message_ids_missing_semantic_chunks_after`; crates/semantic/src/lib.rs `begin_backfill`

### Multi-folder IMAP copies and in-place moves track provider locations in message_provider_locations
**Chosen**: Migration 121 adds `message_provider_locations(account_id, provider_id, message_id, label_ids_json, updated_at)` with `ON DELETE CASCADE` to `accounts` and `messages`, backfills existing rows without rewriting stored `messages.id` values, indexes `(account_id, in_reply_to_norm)`, and backfills `MessageFlags::ANSWERED` plus `search_reindex_pending` for already-replied mail. `upsert_envelope_tx` resolves by `(account_id, provider_id)`, then `message_provider_locations`, then `(account_id, id)`, and finally a unique legacy IMAP `message_id_header_norm` match, keeping `INBOX:*` as the primary `messages.provider_id` while an INBOX copy exists and merging labels across locations. `delete_messages_and_derived` removes only deleted provider locations, promotes a surviving location onto `messages.provider_id` with recomputed labels when another copy remains (including same-batch moves from `INBOX:42` to `Archive:99`), and deletes the message row only when its last location is gone.
**Rejected**: Rewriting `messages.id` during migration (breaks foreign keys, search, and semantic indexes) or storing only one `provider_id` per `MessageId` (loses labels on multi-folder copies and deletes surviving mail when one folder copy is removed).
**Where**: `crates/store/migrations/121_imap_stable_message_identity.sql`; `crates/store/src/message.rs`; `crates/store/src/sync_upsert.rs`; `crates/store/src/message_deletion.rs`; `crates/sync/src/engine.rs`; `crates/store/src/backup.rs`.

### Standalone dev client enforces a fail-closed fake-only isolation contract
**Chosen**: When `mxr-client/standalone-dev` is active, `mxr-tui-dev` rejects relative `MXR_CONFIG_DIR`, `MXR_DATA_DIR`, and `MXR_SOCKET_PATH`, pins canonical paths, and verifies `daemon.identity` before loading `tui-state.json`. Only the daemon writes `fake_only_accounts: true` after checking both `config.toml` and every row in `store.list_all_accounts()`; CLI PID adoption writes `false`, and `reload_accounts_from_disk` clears the flag with `try_exists()?` before mutating providers. `connect_supervised` verifies exact protocol and package versions, `daemon.pid`, `daemon.identity`, live process start time (`ps -o lstart=` in `spawn_blocking`), and `ListAccounts` (non-empty, all `fake`). Live sessions re-check `daemon.identity` on send, interleaved events, replies, and `next_event()` (zero overhead for production clients), preserve operation recovery details under `standalone_dev_profile_revoked` if revocation happens after a request reached the daemon, and block all local account-setup mutations on `request` and `notify` by delegating to `selected_daemon::requires_local_account_setup`.
**Rejected**: Skipping `daemon_build_id` without a profile contract, checking only enabled config accounts, maintaining a duplicate request blocklist, or adding per-frame disk reads to production clients.
**Where**: `crates/client/src/connection.rs` `connect_supervised`, `validate_standalone_dev_request`, `verify_standalone_dev_profile`; `crates/client/src/daemon_process.rs` `clear_fake_only_identity_record`; `crates/client/src/selection_recovery.rs` `standalone_dev_revoked`; `crates/daemon/src/state.rs` `is_fake_only_profile`, `reload_accounts_from_disk`; `crates/cli/src/server.rs`.

### Batch assessment lookups, report rows, superseded-asks pruning, export polling, and reply-pair reconciliation avoid full-account scans
**Chosen**: `ASKS_FOR_MESSAGES`, `ASK_FRESHNESS_FOR_MESSAGES`, and `assessments_for_messages` apply unary `+` to `account_id` predicates so stale or unseen `policy_version` histograms in `sqlite_stat4` cannot divert primary-key lookups onto `idx_mail_assessments_account` or `idx_messages_sender_history`. `assessment_report_rows` walks `idx_messages_date_id` with `+m.account_id` and `ORDER BY m.date DESC, m.id DESC` without a full-account temp B-tree sort. `prune_superseded_asks` runs two range seeks per account on `idx_mail_assessments_account` (`< current` and `> current` inside the `asks-r2c-` prefix) before scanning `mail_assessments`. `list_todo_microsoft_exports` uses `CROSS JOIN` so SQLite scans `todo_microsoft_exports` before `todos`. `ChangeFeed` tracks `messages` and `reply_pair_pending` writes separately (`reply_pair_inputs_landed`) so `reply_pair_reconciler_loop` skips non-message commits.
**Rejected**: Relying on `PRAGMA optimize` alone to keep `sqlite_stat4` current across policy bumps (a new policy version immediately triggers O(N*M) scans before `ANALYZE` runs again) or scanning all 350k `mail_assessments` rows hourly when no superseded policies exist.
**Where**: `crates/store/src/asks.rs`; `crates/store/src/assessments.rs`; `crates/store/src/todo_microsoft.rs`; `crates/store/src/change_feed.rs`; `crates/store/src/pool.rs`; `crates/daemon/src/loops.rs`.

### Remote HTTP gateway accepts paired native Bearer tokens alongside browser cookies, exposes `/api/v1/remote/ready`, and serves native Bearer API routes on bare `mxr serve`
**Chosen**: `remote_browser::authorize` accepts either the existing `__Host-mxr-session` browser cookie (with unchanged same-origin/CSRF rules) or a paired native `Authorization: Bearer <client_id>:<mail_secret>` header on `/api/v1/*` when no `Origin` or cross-site `Sec-Fetch-Site` header is present. Bare `remote_gateway::router` (used by `mxr serve` without `--public-origin`) mounts `remote_browser::native_bearer_router` as its fallback so paired native HTTP clients such as Raycast work without `--public-origin`, while unauthenticated requests without an `Authorization` header still receive `404` and browser SPA/cookie/local-token routes stay absent. Both routers expose authenticated `GET /api/v1/remote/ready` (also permitted during host drain so clients see `accepting_mail: false`, and reporting `web_enabled` so native clients hide browser handoff links on bare gateways), bind `PROOF` so every downstream IPC call wraps in `Request::RemoteRead` with the same four capability grants, reject host-only routes (`/api/v1/auth/local-token`, `/attachments/open`, `/attachments/download`, `/admin/diagnostics`) with `403`, and return `401` JSON rather than the HTML login page on invalid credentials. Inline images and portable attachment transfer endpoints emit strong SHA-256 `ETag`, `Cache-Control: private, max-age=86400, immutable`, and `Vary: Cookie, Authorization` (with `304 Not Modified` for matching `If-None-Match` on `GET`), and `remote_browser` preserves explicit handler `Cache-Control` headers while keeping `no-store` for all other API responses.
**Rejected**: Requiring `--public-origin` and browser SPA routes just to serve native Bearer HTTP clients, exposing unauthenticated routes on bare `mxr serve`, allowing `Origin` headers on native Bearer calls, or letting `remote_browser` overwrite immutable image cache headers with `no-store`.
**Where**: `crates/web/src/remote_browser.rs`, `authorize`, `authorize_native_bearer`, `run_authorized`, `native_bearer_router`, `ready`, `bearer_proof`; `crates/web/src/remote_gateway.rs`, `router`; `crates/web/src/router.rs`, `protected_v1_router`, `native_api_with_state`; `crates/web/src/inline_images.rs`; `crates/web/src/routes_v6.rs`, `get_inline_image`; `crates/web/src/lib.rs`, `cached_json_response`, `attachment_transfer_metadata`, `attachment_transfer_chunk`, `attachment_transfer_chunk_get`.

### Daemon events carry an in-memory monotonic `boot_id:seq` change ring buffer and SSE replay stream
**Chosen**: `EventChangeLog` retains up to 4,096 sequenced `DaemonEvent` entries in memory per daemon boot (`seq` starting at 1, cursor `<boot_id>:<seq>`, zero SQLite writes) while keeping `IpcMessage.id == 0` on broadcast event frames to preserve the IPC conformance contract. `Request::GetEventChanges` (permitted under `MailRead`) returns paginated deltas or `reset_required: true` when the cursor is malformed, from an earlier `boot_id`, or older than the retained window; remote callers filter `AssistantUpdated` by owner prefix and sanitize host error strings without stalling cursor advancement. `crates/web` exposes `GET /api/v1/changes` and `GET /api/v1/events/stream` (`text/event-stream`, `Cache-Control: no-cache, no-store`, `X-Accel-Buffering: no`) supporting `Last-Event-ID` / `?since=` replay, `event: reset`, wakeup-driven `GetEventChanges` draining for gap-free deduplicated live streaming, and 25-second `: ping` heartbeats while keeping `/api/v1/events` WebSocket intact.
**Rejected**: Persisting every broadcast event in SQLite (unnecessary write amplification on the single writer) or removing the WebSocket endpoint before older clients upgrade.
**Where**: `crates/daemon/src/event_changes.rs`, `EventChangeLog`; `crates/daemon/src/state.rs`, `publish_event`; `crates/daemon/src/handler/remote.rs`; `crates/web/src/changes_routes.rs`, `changes`, `events_stream`.

### Remote browser gateway supports WebAuthn passkeys, in-browser device approvals, and fragment-based QR sign-in alongside `mxr web` codes
**Chosen**: `crates/web` runs `webauthn-rs` (`0.6.3`, `conditional-ui` feature) against the configured `--public-origin` (`rp_id` = origin host, ephemeral 2-minute ceremonies in memory) while SQLite migration 129 (`remote_passkeys`, `remote_passkey_sessions`, `remote_browser_approvals`, `remote_qr_tickets`) persists credentials, 30-day host-owner browser sessions (`browser:<uuid>` cookie format), 5-minute `XXXX-XXXX` browser approval requests, and single-use 2-minute QR tickets (`#mxr-ticket=<hex>` in the URL fragment so tickets never reach server logs or Referer headers). All new authority actions require the host Unix socket (`RemoteRequest::is_local_admin()`), and `/api/v1/remote/access/*` management endpoints require a full-capability `ProofKind::BrowserCookie` session with strict same-origin `Origin` checks (never `NativeBearer`). Portable backups exclude and `backup::retire_restored` wipes all four tables so restored hosts never inherit old passkeys or sessions. Successful sign-ins emit `Clear-Site-Data: "cache", "storage"` directly from `mxr-web`, and the web Settings UI (`Devices & passkeys`) manages passkeys (with WebAuthn Signal API sync), QR tickets, pending browser and `mxr connect` approvals, and paired devices.
**Rejected**: Hand-rolling WebAuthn signature verification, placing QR secrets in HTTP query strings, allowing native Bearer tokens to register passkeys or approve devices, or breaking the existing `mxr web` / `mxr.app` `/api/v1/remote/browser-session` form contract.
**Where**: `crates/store/migrations/129_remote_passkeys_and_approvals.sql`; `crates/store/src/remote_authority/passkeys.rs`; `crates/store/src/backup.rs`; `crates/protocol/src/remote.rs`; `crates/daemon/src/handler/remote.rs`; `crates/web/src/remote_passkey.rs`; `crates/web/src/remote_browser.rs`; `crates/web/src/remote_signin.{html,css,js}`; `apps/web/src/features/settings/RemoteAccessSection.tsx`.

### A resync keeps a downloaded attachment only when the message is provably the same
**Chosen**: writing a body replaces its attachment rows, so the stored path moves to the new rows when the raw headers match and every attachment has the same name, type, disposition and content id, in order. Without raw headers (JMAP), the attachment ids must match too.
**Rejected**: matching by attachment id alone. Gmail attachment ids can change between fetches, which would download the file again and leave the old one behind. An IMAP id is built from the folder and UID, so a reused UID would show another message's file.
**Where**: `crates/store/src/body.rs`, `cached_attachments_tx`.

### The Rust SDK is mxr-sdk itself, and its internals sit behind a feature
**Chosen**: `mxr-sdk` (`sdks/rust/`) is the Rust SDK. The default build exposes the session (`Mxr`), the operations, their types and errors. Daemon-process helpers, the raw connection and pairing code are public only with the `internal` feature, which the CLI, MCP, web bridge and daemon enable. The TUI and `sdks/rust/examples/inbox.rs` do not enable it, so they prove that the public API is enough. Each mxr release publishes `mxr-sdk` and its four workspace dependencies (`mxr-core`, `mxr-config`, `mxr-protocol`, `mxr-transport`) to crates.io pinned to exact versions.
**Rejected**: A second SDK crate over the transport client: two crates would own one connection.
**Where**: sdks/rust/src/lib.rs `internal!`; core/tui/Cargo.toml

### Each daemon operation is a typed value in the SDK
**Chosen**: one table row for each request gives a struct, its setters and its answer type. `Mxr::call` returns that type. `Command` holds any operation, so an app can queue work and send it later. The conversion to `Request` and `reply_matches` are exhaustive, so a new request does not compile until it has a row. Daemon tests check every successful reply against `reply_matches`. The types module re-exports the core and protocol types, so an app needs one dependency.
**Rejected**: One method for each operation, which cannot be queued or retried as a value. Returning `ResponseData`, which makes each app match every reply.
**Where**: sdks/rust/src/ops.rs; sdks/rust/src/ops/table.rs; core/daemon/src/handler/mod.rs `handle_request_with_peer`

### The SDK session owns timeout, reconnect and retry
**Chosen**: one task runs the calls in order and bounds each one (60 seconds by default). After a timeout or a loss it opens a new connection. It repeats a call only when `classify_request` says that the request is a read, or when the request reads a file or image from the daemon. It never repeats a change. A call that finds the connection down waits for one reconnect attempt and fails with `Error::Unavailable` if that fails, so nothing is sent on a connection that the session gave up. Typed errors decide this, not error text. Every failed attempt of one outage reports the same `since`, so an app can show how long it has been offline. `on_event` runs before the call that caused the event returns, so an app sees events in order. `events()` is a bounded stream that reports `Event::Lagged` when the reader falls behind. Slow work uses `call_dedicated`, which has no time limit.
**Rejected**: Reconnect policy in each app. Skipping a frame with an unknown id. A list of safe requests kept by hand, which goes out of date.
**Where**: sdks/rust/src/session/worker.rs; sdks/rust/src/error.rs `lost_connection`

### Opt-in read concurrency pools safe reads without duplicating events or changing default sessions
**Chosen**: `Mxr::builder().read_concurrency(n)` defaults to `1` (single connection, preserving existing clients and single-accept test fixtures) and, when `n > 1` on non-`cmd://` transports, runs safe reads (`worker::may_repeat`) across a bounded pool of `n` lazy daemon connections while mutations stay strictly ordered on the primary worker. Each pooled slot drains and discards idle daemon events so socket buffers never fill and `on_event` never emits duplicates, drops its socket on idle timeout or primary disconnect/selection change, and falls back once to the primary worker on connection loss so outage reporting and daemon autostart remain single-owner.
**Rejected**: Multiplexing reads on every default session (breaks single-connection `cmd://` bridges and existing fixtures) or letting pooled connections trigger daemon autostart and outage callbacks independently.
**Where**: `sdks/rust/src/session/pool.rs`; `sdks/rust/src/session.rs` (`Builder::read_concurrency`, `Mxr::submit`); `sdks/rust/src/selected_daemon.rs` (`supports_pooled_reads`).

### One MailChanged event tells every client that mail changed
**Chosen**: the store's commit hook reports each commit that touches a message or its labels, and the daemon sends one `MailChanged` after 250 ms without another, or every 5 seconds in a long burst. It covers each path that changes mail: any client, undo, rules and sync. The event names no account and carries no mail, so scoped agents receive it too. Clients read lists and counts again. An older client decodes it as `Unknown` and ignores it, so the protocol version does not change.
**Rejected**: an event from each mutation handler, which misses the next handler. Sending the changed message ids, which the commit hook does not have.
**Where**: crates/store/src/change_feed.rs `mail_changed`; crates/daemon/src/loops.rs `mail_changed_announcer`

### The SDK checks the workspace itself only for private work
**Chosen**: the daemon refuses any request that names another workspace. A connection therefore checks once, and later requests for that workspace take one round trip. Requests that carry private drafts still check first, so a changed workspace never receives the text or reads a file. A request for a workspace the connection has not verified also checks first.
**Rejected**: two extra round trips before each request. Relying on the daemon for drafts too, because the refusal comes after the text is sent.
**Where**: sdks/rust/src/connection.rs `verified_workspace`; core/daemon/src/handler/workspace_owner.rs

### An outside app checks the protocol, and mxr checks the build
**Chosen**: `Launch` states what the app is. `Never` (the default) and `Program(path)` accept any daemon in the compatible protocol range. `ThisProgram` is for mxr itself. It starts the running binary as the daemon and keeps the exact build check for a daemon under a service manager.
**Rejected**: The exact build check for every client: no outside app could connect to a supervised daemon. Starting the current program by default: an outside app would run itself with the argument `daemon`.
**Where**: sdks/rust/src/session/launch.rs; sdks/rust/src/session.rs `build_check`

### The TypeScript client follows the selected mailbox and never moves off it
**Chosen**: `connectMxr` in `mxr-sdk/node` reads the same `client-connection.json` as the CLI, opens the paired host or the local daemon, and binds the client to the workspace it verified. A `guard` rereads the selection before each request, event-stream connection and batch of events, and fails with `selection_changed`. `MXR_BRIDGE_URL` or an explicit port path opens that bridge directly.
**Rejected**: Leaving pairing to each app, which made `createLocalMxrClient` read the wrong mailbox on a paired machine; reconnecting to the new selection inside the same client, which can mix two mailboxes in one view.
**Where**: `sdks/typescript/src/connection.ts`, `connectMxr`, `verifyRemote`; `sdks/typescript/src/client.ts`, `MxrClientOptions.guard`; `sdks/typescript/src/sse.ts`, `openEventStream`

### OpenAPI marks the routes that need a workspace, and a test compares the list with the bridge
**Chosen**: `WorkspaceOwnerHeader` adds a required `X-Mxr-Workspace` header to the listed operations and all `/compose/session` routes. The integration test calls every documented local operation without the header and requires the refused set to equal the documented set. The TypeScript client requires `workspace` on those calls unless the client has one.
**Rejected**: Describing the rule in prose, which let Undo Send call a route without a workspace and send the reply.
**Where**: `core/web/src/openapi_owner.rs`; `core/web/tests/integration.rs`, `openapi_marks_exactly_the_operations_that_need_a_workspace_owner`; `sdks/typescript/src/client.ts`, `RequiresWorkspace`, `OWNER_OPERATIONS`
