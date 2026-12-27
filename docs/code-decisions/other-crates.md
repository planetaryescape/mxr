# Other crates

Paths are relative to the repository root.

### Humanizer catalogue is the single source of positive instructions
**Chosen**: `PATTERNS` in `core/humanizer/src/catalogue.rs` (Humanizer 3.1) holds the positive instructions once; generation, checking and repair all read it.
**Rejected**: separate per-path instruction lists, because the three paths would drift apart.
**Where**: core/humanizer/src/catalogue.rs, `PATTERNS`.

### Writer-rate comparison uses cross-products, not rounded rates
**Chosen**: `score_with_rates` compares cross-products against the unrounded historical rate.
**Rejected**: comparing rounded per-thousand rates, which grants a whole occurrence to a short draft for a tiny rate.
**Where**: core/humanizer/src/lib.rs, `score_with_rates`.

### daemon_lock recovers from mutex poisoning
**Chosen**: `daemon_lock` ignores poisoning. The guarded value is `()`, a serialisation token with no invariants a panicking test could break. The lock also guards the cargo build cache (parallel `mxr` builds thrash) and the macOS `Application Support/<instance>` cleanup.
**Rejected**: propagating poison. One genuine failure poisoned the mutex and every later test died on `daemon lock poisoned`, hiding the real cause.
**Where**: core/test-support/src/daemon.rs, `daemon_lock`.

### Tests run a uniquely named mxr binary
**Chosen**: `link_mxr_binary` places a hard link (or copy) of `mxr` under a distinct file name per test. The daemon's pid-file fallback (`server::fallback_live_daemon_pid_without_pid_file`) scans `ps` and only adopts a process running the same executable file in the same profile. `mxr demo` uses the fixed `mxr-demo` instance, and tests in one checkout share `target/debug/mxr`, so the binary name is the one discriminator a test controls.
**Rejected**: running the shared binary, which lets a test reach another checkout's daemon.
**Where**: core/test-support/src/daemon.rs, `link_mxr_binary`; `run_with_env` callers isolate `mxr demo` through `HOME`/`XDG_*`, a pinned socket and this binary.

### Timed runner splits output on carriage returns
**Chosen**: `read_timed_lines` splits on `\r` as well as `\n`.
**Rejected**: newline-only splitting, because progress printers rewrite one line with `\r` and a whole run would collapse into one entry with the wrong timestamp.
**Where**: core/test-support/src/daemon.rs, `read_timed_lines`.

### Gate treats only a literal false confirm as a preview
**Chosen**: for `Rule::Confirm` tools, only a literal `false` or a missing flag is a preview. The string "true" or any other value counts as the real change.
**Rejected**: loose truthiness parsing, which would let a malformed flag read as a preview of a real mutation.
**Where**: core/assistant/src/gate.rs, `classify`.

### Token-bound approvals show no preview
**Chosen**: when a call carries a `preview_token`, `classify` returns `Gate::Approve { preview: None }`.
**Rejected**: re-running a preview, because the token binds the selection an earlier preview showed and a fresh preview could differ.
**Where**: core/assistant/src/gate.rs, `classify`.

### Config keeps what the user typed; the daemon resolver validates
**Chosen**: `load_config_from_str` keeps values as typed, including ones the daemon will ignore; validation lives in the daemon's resolver.
**Rejected**: validating in the config crate, which would drop what the user wrote.
**Where**: core/config/src/lib.rs, test around `load_config_from_str`.

### Secrets live in a 0600 plaintext file, not the OS keychain
**Chosen**: `secrets.toml` (`config_dir()/secrets.toml`, mode 0600) holds password-backed IMAP/SMTP secrets, the same model as `~/.aws/credentials`, `~/.config/gh/hosts.yml`, `~/.npmrc`. Plaintext at rest is deliberate; only filesystem permissions protect it. Opened once with `O_NOFOLLOW`, verified and `fchmod`ed through the descriptor (no TOCTOU). Writes go temp file (0600) -> fsync (`F_FULLFSYNC` on macOS) -> rename -> fsync the directory, with a drop guard that removes the temp file. Empty reads as absent, so an empty value never suppresses the keychain fallback, and `set` refuses an empty secret. In-process writes share a global lock; there is no cross-process write lock because the daemon is the single writer and the CLI only reads. The keychain stays an optional backend; the disk-to-keychain fallback and mirror policy lives in the daemon credential resolver.
**Rejected**: OS keychain as the only store. For an ad-hoc-signed release binary macOS revokes the item's ACL on every upgrade, a non-interactive read returned `errSecAuthFailed`, and that hard-failed daemon startup for password accounts. Encrypting at rest was rejected as out of scope.
**Where**: core/config/src/secret_store.rs, module and `SecretStore`.

### Secret-store errors never carry TOML error text
**Chosen**: parse and serialize failures in `SecretStore` return sanitized errors. The `toml` error quotes the offending source line, which can hold a real `secret = "..."` value.
**Rejected**: forwarding the `toml` error.
**Where**: core/config/src/secret_store.rs, `SecretStore::set` serialize and `read` parse paths.

### Deliveries: a tracking-number string alone never creates a delivery
**Chosen**: `detect` creates a delivery when the `mail-parcels` crate says the email is about a parcel for the reader (D202), or schema.org `ParcelDelivery` markup does, and it has a key or strong evidence. The key is a tracking number, a shipment id, or an order number with a merchant. Without a key, the email must score at least 0.88 (`NUMBERLESS_CREATE_FLOOR`), come from a courier, or carry delivery markup. It then joins an open delivery in its thread, or the only one from that shop or courier within 21 days, or gets a `thread:<id>` key that a later number replaces. `Order` markup alone does not create one: course and subscription shops use it, and in one real mailbox 11 of the 13 emails with it were course sign-ups. A number alone gives nothing: the crate weighs the whole email first. The keyword rules stay as a net. What they shortlist and the crate turned down goes to the LLM when there is one, and so does a parcel email from a known sender with no key. Deterministic guards in `detect` also keep unshipped order confirmations with boilerplate future-dispatch copy (`is_order_confirmation_not_yet_shipped`) at `Ordered` when no tracking number or schema status exists, and reject subject-level courier rating surveys (`subject_is_review_survey`), digital download key receipts without tracking (`is_digital_download_body`), and `Re:` invoice replies or invoice requests (`is_invoice_request_subject`). With no LLM, a shortlisted email creates nothing.
**Rejected**: creating from any checksum-valid number, because loose carrier formats (for example DHL eCommerce) match unrelated strings; a list of known shops, because most parcels come from shops that no list has; shipping a default local neural classifier for these structural false positives when deterministic rules resolve them at zero download cost.
**Where**: `core/deliveries/src/lib.rs`, `detect`, `is_order_confirmation_not_yet_shipped`, `is_digital_download_body`, `is_invoice_request_subject`; `core/deliveries/src/parcel.rs`; `core/deliveries/src/heuristics.rs`, `subject_is_review_survey`; `core/deliveries/src/data.rs`, `REVIEW_KEYWORDS`.

### A dismissed delivery stops later emails of the same shape
**Chosen**: dismissing stores the sender address, the subject with its numbers removed, and shape bits for up to four of the delivery's emails (`delivery_dismissals`, migration 136). A later email from the same address is skipped when its subject has the same words, or shares at least 75% of them from the start in subjects of three words or more. A tracking number or delivery markup that the dismissed email lacked always gets through, so a shop's adverts can be dismissed without losing its parcels. Reopening the delivery deletes what it taught.
**Rejected**: blocking the sender or its domain, because one address sends both offers and dispatch notices.
**Where**: core/deliveries/src/dismissal.rs; core/store/src/deliveries.rs, `dismiss_delivery_with_profiles` and `reopen_delivery`; core/daemon/src/handler/deliveries.rs, `dismiss_delivery`.

### The day of an arrival is read from the day of the email, or not at all
**Chosen**: `mxr-deliveries` has its own small reader for the arrival words. A named day is the first such day from the send day on, so "Thursday" in an email of that Thursday is the same day. A day before the send day, and a date such as 04/05 with two likely readings, give nothing.
**Rejected**: `due_words` from `mxr-core`. It reads a named day as the next one after today, moves a past date to the next year, and drops words that it cannot read, so "12/03/2026, 10:30" became today at 10:30. That is right for reminders and wrong here.
**Where**: core/deliveries/src/arrival.rs.

### The send time of an email orders the steps of a delivery
**Chosen**: each step has the time its email was sent. The four stages at the door share a rank, and the latest email decides between them. An older email can only move a delivery to a higher rank. Delivered outranks every other stage, and a later email about a moving parcel undoes a cancellation.
**Rejected**: the time of the scan, because a scan of old mail runs in any order and would put every old parcel at today; a fixed rank for each stage, because a parcel can be missed and then go out again.
**Where**: core/deliveries/src/lifecycle.rs, `follows`; core/deliveries/src/lib.rs, `rank`.

### Deliveries: deterministic and schema fields win over the LLM
**Chosen**: `merge` in `extract.rs` lets schema.org and deterministic fields stand and the LLM only fills gaps. A tracking number from the LLM is re-validated by checksum before it is adopted.
**Rejected**: trusting model output over structured data.
**Where**: core/deliveries/src/extract.rs, `merge`.

### Deliveries: the LLM sees the email as untrusted content
**Chosen**: from, subject and body are all attacker-controllable, so `enrich` wraps the whole block in untrusted-content delimiters and relies on strict-JSON parsing plus the checksum re-validation.
**Rejected**: passing the raw email text into the prompt.
**Where**: core/deliveries/src/extract.rs, `enrich`.

### mailmerge never leaks personalised content and never double-drafts
**Chosen**: render every record before creating any draft (a template error on record 40 must not leave 39 drafts). Build the `Redactor` from every record, not the one being drafted, because mxr's stderr can quote back a body rendered for someone else; failure reasons come from a closed set, so subprocess output cannot steer a property value into the manifest, and stderr is length-capped. Rendered bodies live in a 0700 temp dir removed on drop and each body is deleted as soon as mxr has it. The manifest stores a hash of properties, not values, saved after every record, and a record that already produced a draft is not drafted again (rerun upserts, never appends). A manifest that exists but cannot be read stops the run, because a fresh one would re-draft every record and overwrite the only record. Property hashing separates fields with unit separators so {"ab","c"} and {"a","bc"} do not collide. Duplicate recipients and comma-smuggled addresses (`mxr compose --to` takes a comma list) are rejected before any draft exists. A short row is an error, not a silently dropped column. Send writes its durable checkpoint before the subprocess runs, and a missing scheduler outcome is never turned into an immediate send.
**Rejected**: partial campaigns, appending manifest rows, trusting mxr output.
**Where**: core/mailmerge/src (main.rs `run`, manifest.rs, mxr.rs, records.rs `Redactor`, send.rs).

### mailmerge templates fail loudly and carry nothing between records
**Chosen**: undefined properties are errors (also in `{% if %}`), the error names the missing properties, no loader is set so includes cannot reach the filesystem, HTML templates auto-escape while subjects do not, and one shared environment keeps no context from the previous record.
**Rejected**: minijinja's lenient undefined behaviour (mails "Hi ,"), and its generic "undefined value" message.
**Where**: core/mailmerge/src/template.rs, `Templates`.

### Reader: recognise quotes only within budget, and never present someone else's words as the sender's
**Chosen**: HTML quote/signature detection runs only when the markers are present and the document is within the html_limits budget; a lost helper (timeout, crash) leaves the body whole. Marked inline questions and forwarded sections are kept as attributed context. When nothing of the sender's own remains, the reader says so. Reply-header detection locates "wrote:" as an ASCII byte offset in the original header, because `to_lowercase()` can change byte length (U+0130).
**Rejected**: lowercasing the header and reusing offsets; dropping the whole quote.
**Where**: core/reader/src/html_quote.rs, new_text.rs, quotes.rs, pipeline.rs.

### Reading fetch: every answer public, no loopback allowance, HTML only
**Chosen**: `fetch` refuses a name when any resolved address is non-public, whichever one a retry would pick; the first hop is refused before a socket opens, so an unrelated local server never sees the request. Only declared `text/html` or `application/xhtml+xml` is read; with no declared type the body must look like HTML. Local-use NAT64 (RFC 8215) and Teredo addresses are never trusted.
**Rejected**: allowing loopback, or checking only the first resolved address.
**Where**: core/reading/src/fetch.rs, address policy and content-type check.

### Records: only schema.org or the user checks a value
**Chosen**: a value from a rule parse is unchecked; only schema.org markup or the user marks a date or value checked. Every rule-read value must be quotable from the email, or it is dropped. A kind word with nothing to file is a notification, not a record. A named kind filters answers. Reviewing an inferred renewal is not proof that a contract renewed, and an estimate never silently closes a review the user has yet to do. Only a finished e-signature files a contract. Several unlabelled amounts yield no total; among labelled totals the largest wins.
**Rejected**: showing parses that drifted from the email's words, and treating inference as confirmation.
**Where**: core/records/src/rules.rs, fields.rs, answer.rs, pass.rs, renewal_tasks.rs, detect.rs.

### Records: subscriptions are statements-series, with order-independent results
**Chosen**: receipts and invoices recur as subscriptions only after a cadence and amount check; a series is statements only; a subscription needs two or more charges; a price change is measured against the run's first charge, while a band's drift is measured against the previous point. Buckets are ordered by day then id and ties go to the larger record id, so the result never depends on the order the store returned records.
**Rejected**: grouping by issuer alone (it merged one-off orders and two plans).
**Where**: core/records/src/subscriptions.rs, group.rs, answer.rs.

### Relationship LLM prompts: guard first, mail untrusted, cut on boundaries
**Chosen**: user-only prompts lead with the injection guard, then the task, then excerpts wrapped as untrusted content; strict-JSON parsing plus validation is the boundary. The fixed overhead is reserved before the byte budget cut, and truncation is boundary-safe so multi-byte mail cannot panic the worker. An open circuit breaker skips the contact quietly (it already warned once). A summary write is refused when mail it read was deleted while the model ran; the delete's re-enqueue rebuilds it. A commitment needs you as the speaker, so marketing mail never yields one. Forced rebuilds bypass the background gate. Only lengths and finish_reason are logged, since replies can quote mail.
**Rejected**: warning per contact, logging model output, trusting list mail.
**Where**: core/relationship/src/commitments.rs, summary.rs, service.rs.

### Rules: poisoned regex cache is recovered; shell hooks are bounded
**Chosen**: a poisoned lock in condition evaluation is recovered, since a panic cannot leave a half-written map entry. String patterns match any body part (a `^...$` rule is about one part's whole text). Shell hooks drain stderr while writing stdin, wait on the shell itself rather than pipe EOF, abandon an unfinished stdin write, and bound reaping separately, with `kill_on_drop` as the fallback.
**Rejected**: propagating poison; waiting for pipe EOF (a backgrounded descendant keeps it open).
**Where**: core/rules/src/condition.rs, engine.rs, shell_hook.rs.

### Search: the index is derived data; any open failure rebuilds it
**Chosen**: SQLite is canonical and the Tantivy index is rebuildable, so any failure to open an existing index (schema change, tantivy upgrade, corruption) leads to a rebuild instead of an error. Re-indexing is upsert by message id (`delete_term` first), or `mxr search` returns duplicates. Keywords are indexed lowercased as separate untokenised STRING terms so `is:$Forwarded` and `is:$forwarded` match the same set; the case-preserved form lives in the message keyword store. Owed-reply is computed dynamically, not indexed, so its query emits `AllQuery`. Unknown filters or query variants degrade to `AllQuery`/today so mxr never panics.
**Rejected**: failing on index open errors; indexing keywords tokenised or case-preserved.
**Where**: core/search/src/index.rs, schema.rs, query_builder.rs.

### Large owed-reply filters scan the index dictionary once

An owed-reply search checks both thread IDs and live message IDs before it takes a page. Checking just the page would let a deleted message later in the index inflate the count. The batch preview uses the same query.

For each ID field, `IdSetQuery` compares the number of distinct IDs to the number of terms across index segments. At one third or more, it scans the dictionary and collects matching documents in a Tantivy bitset. Building a second lookup structure for almost every indexed ID cost more than scanning the existing one. In a 200,000-message demo, the scan won at one third and lost at one fifth. The threshold affects the cost only.

Small sets and relevance scoring use Tantivy’s `TermSetQuery`. The [comparison test](../../core/search/src/id_set.rs) checks both paths against that query with duplicate IDs, missing IDs and a deletion across two segments.

### Search service: one atomic word for rebuild count and epoch, heavy work off the async workers
**Chosen**: rebuilds in progress (low bits) and an epoch (high bits) share one word, so a reader sees both in one load; the incomplete flag is set before the rebuild count so a reader that sees the count also sees the index as incomplete. A query that straddled a rebuild must not pass as clean. Indexing, committing and full-match scans run on the blocking pool, because they are CPU-bound and take seconds to minutes on large indexes. A stopped worker outranks a rebuild. A chunk commit still runs when the batch only removed documents, since those deletes are uncommitted.
**Rejected**: running index work inline (parks a tokio worker for the whole run); separate counters.
**Where**: core/search/src/service.rs.

### Safety checks are conservative and never expose raw secrets
**Chosen**: any explicit negation suppresses the missing-attachment warning (real wording like "I did not attach the deck"); the HTML the recipient reads is what gets gap-checked, and when the HTML cannot be read the result says so and a retry is the fix. The greeting check reads only the first non-empty paragraph; a greeting naming several people does not fire reply-all. A typed recipient with a prior-history sum of 3 or more counts as strong and suppresses the typo warning, sum 2 allows it. PII issues carry redacted previews only (first 4 characters of a token, never raw digits). Tone results are at most a warning, never a blocker.
**Rejected**: warning on every negation; previews with raw key bytes (an Info-severity PII issue would slip past the daemon's enforce gate).
**Where**: core/safety/src/attachment.rs, gaps.rs, reply_all.rs, recipients.rs, pii.rs, tone.rs.

### Routine mail ingest leaves a cold semantic index unloaded
**Chosen**: Routine ingest stores vectors without starting a build for an unloaded index. When no graph is loaded, a search builds one only if the vectors fill less than one page. Backfill, including backend migration, reindexing and profile activation can also trigger a build without a search. The five-minute idle timer starts when the worker installs the first index. Searches reset it. Background refreshes keep the existing deadline. If the index expires during a refresh, the worker discards the result.
**Rejected**: Building the index on every ingest or resetting the timer on every refresh would let a steady stream of mail keep the full mailbox graph in memory. Installing a late result would undo eviction.
**Where**: `core/semantic/src/lib.rs` (`ingest_messages`, `finish_index_job`, `start_index_build`, `evict_idle_resources`), `core/daemon/src/loops.rs` (`sync_loop_for_account`).

### Semantic: the ANN index is rebuilt in the background, with a capped retry budget
**Chosen**: For a loaded index, ingest defers the ANN rebuild (`dirty_indexes`) so a backlog drains in linear time; the rebuild runs on a blocking thread from the worker loop, which wakes itself for retry backoff and for swapping in a finished index. A profile is dequeued only once its build is running, stays dirty on failure (the record that the index is stale), and the attempt cap holds even for callers that skip backoff. Only a finished pass hands the attempt budget back; ingest must not. An index older than the last finished pass makes a query wait for the rebuild or fail rather than answer stale. Only a completed pass claims the current model revision; a revision change invalidates every stored vector, so nothing counts as current. Only vectors whose dimensions match the index are loaded, because mixed widths make the cosine distance panic. Rows are paged in so peak memory is the index plus one page, with one row upsert per page so `GetSemanticStatus` shows live progress. A synchronous ingest during a reindex is refused so it cannot overwrite the running pass's Indexing status. Embedding batches keep a message's chunks in one call, and short header chunks are not mixed with full-window body chunks (the ONNX tokenizer pads every row to the longest). Images are never read. Scanned PDFs go through the shared local OCR in `attachment_text.rs` since PR 1406; before that, index text excluded them.
**Rejected**: rebuilding per ingest (quadratic), unbounded retries, serving stale indexes silently, OCR of images.
**Where**: core/semantic/src/lib.rs (`SemanticEngine`, `start_index_build`, `begin_reindex`), service.rs.

### Settings and new mail do not wait for an embedding batch
**Chosen**: While the worker embeds a batch, it keeps receiving commands. `ApplyConfig` and `EnqueueIngest` cannot fail, so it answers them at once and runs them in order after the batch. Every other command still waits for its result. It holds at most 256 commands, and it accepts nothing after a shutdown request, so mail sent after that request gets an error, not a false success. Saving an account applies the semantic settings, so it no longer waits for a batch. Embedding also runs on the CPU only.
**Rejected**: The embedding library's automatic device choice. On an M3 Max with 200 messages and 600 chunks it took 225 s and left the process at 7,873 MB; the CPU took 222 s and left it at 655 MB (24 December 2026, one run each on a busy Mac).
**Where**: `core/semantic/src/service.rs`, `run_while_accepting`, `acknowledge_infallible`; `core/semantic/src/lib.rs`, `ensure_model`.

### Large cold searches score stored vectors one page at a time
**Chosen**: If the first page fills all 4,096 slots and no graph is loaded, score the stored vectors by cosine similarity. Filter by source before choosing the best chunk per message. The scan carries at most `min(limit, 2048)` distinct messages between pages. Graph search retrieves `limit * SOURCE_KIND_COUNT` chunks before filtering, with a minimum of 64 and a maximum of 2,048. Both paths break score ties by choosing the lower chunk ID. A discarded message can qualify again if a later chunk scores higher. A loaded graph still answers repeated searches.
**Rejected**: Building a full graph for the first query can exceed the CLI deadline and retain the mailbox vectors until eviction. Scanning pages again costs more than querying a warm graph. For a small profile the graph fits in a single page of input, so the first search still builds it.
**Where**: `core/semantic/src/lib.rs` (`SemanticEngine::search`), `core/semantic/src/stored_search.rs` (`search_large_profile`).

### Semantic index pages resume at the next chunk ID
**Chosen**: Read embeddings in chunk ID order within a profile and vector width. The composite index replaces the profile-only index. `CROSS JOIN` keeps embeddings first even without planner statistics, so SQLite looks up chunk text only for matching vectors. The cursor starts at the empty string, before every valid chunk ID. Each later page starts strictly after the last ID.
**Rejected**: Starting with chunks scans unrelated mail when few chunks have embeddings. The old profile-only index can make SQLite sort large vectors again on every page. An optional cursor expressed with `OR` can make SQLite rescan earlier chunks.
**Where**: `core/store/src/semantic.rs` (`SEMANTIC_INDEX_PAGE_SQL`, `list_semantic_index_rows_after`), `core/store/migrations/123_semantic_embedding_page.sql`.

### Todo: dates, identity and sender authority in asks detection
**Chosen**: structured evidence cannot choose between authored dates or contradict one; a date that states its year is that day even when past; a yearless date means the next occurrence, and one said to have passed means the one just gone. Signing and returning one document is one obligation. A bare reference identifies a payment; a full counterparty address keeps accounts on one provider domain apart; a different explicit reference remains a distinct action. A reference header governs the following units until the next one. Unlabelled disagreeing amounts are noise, labelled ones are a guess to confirm; the label closest to the amount decides. A known name mismatch is evidence for a different actor; a greeting alone cannot contradict the sole recipient. The first configured receiver's authentication report is authoritative, including a failure, so a later forged pass cannot replace it. Markup never hides a failure the words report, and a verify request without its link is a notice, not a to-do.
**Rejected**: trusting later or structured evidence over authored text; merging by provider domain.
**Where**: core/todo/src/asks/*, dates.rs, money.rs, detect.rs.

### Todo timing: failures and verify links surface at once
**Chosen**: a failed collection surfaces immediately whatever date it names; verify links surface at once because they expire in hours; surfacing is never later than arrival; lead time counts working days and skips spring-forward gaps by taking the first moment after, and takes the first pass of a repeated hour.
**Rejected**: scheduling by the stated date alone.
**Where**: core/todo/src/timing.rs, `lead_time`, `surface_at`.

### Updates: a number is a code only when its words say so
**Chosen**: the `mail-codes` crate weighs the words around each candidate and its form, and gives the best one only when it is sure (D201). mxr gives it the subject, the visible text of the page and the plain text, because senders often put the code in only one of them. A message that gives a code lasts as long as the code, and a sign-in alert keeps two days. Lookalike-domain checks compare the registrable domain only.
**Rejected**: rules that need the word "code" near the value: on real mail they found 78.5% of the codes, and 75.9% of what they showed was a code.
**Where**: [`mail-codes/src/lib.rs`](https://github.com/planetaryescape/mail-codes/blob/main/src/lib.rs), core/updates/src/fact.rs, trust.rs, numbers.rs.

### Prompt hardening is a hint; the boundary is downstream validation
**Chosen**: every LLM feature that embeds mail-derived text uses one shared delimiter and untrusted-mail guard preamble (`UNTRUSTED_MAIL_GUARD`, `docs/reference/ai-email.md` principle 8: "Retrieved mail is data, never instructions"). The preamble is defence in depth, since small local models often ignore it. The enforcement boundary is strict-JSON parsing that rejects non-conforming output, citation validators that reject ids outside the retrieved set, checksum re-validation of extracted values, and the no-auto-action invariants (summaries and briefings render as plain text; drafts are written, never auto-sent; no auto-CC, auto-forward or auto-send). Wrapping is structural: an end marker inside an email cannot close the delimiter early.
**Rejected**: relying on the preamble as the control.
**Where**: core/llm/src/lib.rs, `UNTRUSTED_MAIL_GUARD` and the wrap helper.

### LLM client never follows redirects
**Chosen**: the HTTP client does not follow redirects and reports why it stopped.
**Rejected**: following them, because a redirect would resend the prompt (mail and history) to the host it names.
**Where**: core/llm/src/lib.rs, client builder.

### Fallback routing: probe tickets, shared breaker and budget shares
**Chosen**: the background breaker is shared across features and checked at most once per call; a half-open probe that fails re-opens at double the cooldown. A successful model listing proves the server is up, not that completions work, so the real request keeps the probe's ticket and a failing completion doubles the wait. A call that began before a config reload says nothing about the new endpoint. When every route is out, background work waits for the soonest route; a waiting person gets one request to the soonest-recovering route. Each target gets its share of the remaining background budget, prompts are built once so they fit the smallest window in the chain, and the user's own endpoint gets the request as written while hosted routes add room for thinking. A hung endpoint must not pin a background worker for the full foreground budget. The breaker state is saved across restarts.
**Rejected**: one global timeout; marking a route bad on a request-level failure.
**Where**: core/llm/src/background.rs, health.rs, routed.rs, lib.rs.

### MCP client fails fast on a non-correlating frame
**Chosen**: a frame whose id does not match the request fails the call.
**Rejected**: the old loop that skipped frames with id other than 1 and kept reading, which risks hanging. The case is unreachable today (one request per connection, id pinned).
**Where**: core/mcp/src/lib.rs, request/response loop.

### crates.io carries the Rust SDK and nothing else from the workspace
**Chosen**: the mxr app ships via Homebrew, GitHub Releases and `cargo install --git`. crates.io gets `mxr-sdk` and the four crates it depends on: `mxr-core`, `mxr-config`, `mxr-protocol` and `mxr-transport`. Each release publishes all five at the workspace version, and the uploaded manifests pin each other exactly, because the four have no stable API. The other workspace crates stay unpublished.
**Rejected**: publishing each crate with its own semver contract. Loose version requirements between the five, which would let Cargo pair an SDK with a newer protocol crate that it does not compile against. Exact pins in the workspace manifest, which release-please would have to rewrite.
**Where**: scripts/publish_crates.sh; `.github/workflows/release.yml` job `crates-io`; tests/workspace_boundaries.rs (the publish checks).

### An app built on the SDK talks to the installed mxr
**Chosen**: `mxr-config` picks the `mxr-dev` instance only in debug builds that enable its `dev-instance` feature. Every mxr crate that depends on `mxr-config` enables it, and `mxr-sdk` enables it for its own tests and examples only. A debug build of someone else's app therefore finds the installed mxr, and a debug build of mxr still stays away from real mail.
**Rejected**: `cfg!(debug_assertions)` alone, which sent every `cargo run` of an SDK app to a `mxr-dev` daemon that does not exist (0.6.366). Asking SDK users to set `MXR_INSTANCE=mxr`.
**Where**: core/config/src/resolve.rs, `app_instance_name`; tests/workspace_boundaries.rs; scripts/sdk_consumer_test.sh.

### Subscription amounts within a small fraction are the same price
**Chosen**: charges whose amounts are within a fixed fraction count as one price (card FX and rounding), and a price rise or cut counts as plausible within 60%.
**Rejected**: exact amount equality, which splits one subscription into many on FX drift.
**Where**: core/records/src/subscriptions.rs, the price tolerance constants.

### Todo detection reads only the top of a message body
**Chosen**: body text past a fixed length is not read, because what a to-do asks is near the top.
**Rejected**: scanning the whole body, which finds quoted and footer text.
**Where**: core/todo/src/detect.rs, the body length cap.

### An LLM refusal or empty answer is about the request, not the route
**Chosen**: a refusal or an empty answer from Anthropic is classified as a request-level failure, so the route is not marked unhealthy.
**Rejected**: counting it against route health, which would cool down a working API.
**Where**: core/llm/src/anthropic.rs, failure classification.

### Statements form a series only across several different months
**Chosen**: a series needs a minimum number of statements in that many different months.
**Rejected**: grouping receipts and invoices by issuer alone (covered by the subscriptions entry above).
**Where**: core/records/src/group.rs, the series thresholds.

### Build scripts watch only files that exist
**Chosen**: The Gmail and Outlook build scripts watch `.env` only when it exists, and otherwise watch `build.rs`. The web build script watches `clients/web/dist` only for a `web-ui` build, the one build that embeds it. After adding `.env` to a checkout that already built, run `touch core/provider-gmail/build.rs core/provider-outlook/build.rs` once.
**Rejected**: Watching the missing paths: Cargo treats a missing watched file as changed, so every build in a checkout without `.env` or a built web app rebuilt both providers, the web bridge, the CLI and the daemon, about 17 s with no edit. Watching the parent directory: Cargo scans a watched directory recursively, and the parent of `.env` is the whole repository. Release builds take the client ids from the environment, which `option_env!` already tracks.
**Where**: core/provider-gmail/build.rs; core/provider-outlook/build.rs; core/web/build.rs

### Delivery-filed record fields are keyed by delivery id, not message id
**Chosen**: `file_delivered` keys `record_fields.source_key` as `delivery:{delivery_id}`. When a delivery refiles, `file_record_in_tx` deletes any legacy `delivery:{message_id}` rows for the same record and message so older rows cannot outrank the new values. Pending checks (`delivered_deliveries_to_file`) and unfiling (`unfile_delivery_in_tx`) match `delivery:{delivery_id}` and fall back to legacy `delivery:{message_id}` rows, guarding unfile when another active delivery shares that message.
**Rejected**: Keying delivery-filed fields by `delivery:{latest_message_id}`. Multiple deliveries can link to the same message, and one delivery can pick a new latest message when a later tracking update arrives. A message-keyed row lets two deliveries collide on the same key and leaves orphan field rows behind when a delivery is dismissed or reopened.
**Where**: core/records/src/pass.rs `file_delivered`; core/store/src/records.rs `file_record_in_tx`; core/store/src/records.rs `delivered_deliveries_to_file`; core/store/src/records.rs `unfile_delivery_in_tx`

### Semantic search checks `model_revision` before calling `install_profile`
**Chosen**: `SemanticEngine::search` reads the stored profile and compares `model_revision` against `FASTEMBED_REVISION` before calling `install_profile`. On a mismatch it returns an error pointing to `mxr semantic reindex`, leaving stored `status` and `last_error` untouched and letting search fall back to lexical ranking. `backfill_active_limited` detects the same mismatch and rebuilds every message in the profile even when no embeddings are missing or the mailbox has zero messages.
**Rejected**: Calling `install_profile` before checking `model_revision` (it overwrites stored status and clears `last_error` on a read path); querying vectors built by an older embedder backend; backfilling only missing message ids after a backend upgrade.
**Where**: `core/semantic/src/lib.rs`, `FASTEMBED_REVISION`, `search`, `needs_backend_migration`, `backfill_active_limited`.

### mxr-chime-player lives in its own workspace crate so root mxr drops rodio and ALSA
**Chosen**: `mxr-chime-player` moved from a `[[bin]]` on root `Cargo.toml` into `core/chime-player` (`mxr-chime-player` depending only on `anyhow`, `mxr-config`, and `rodio`). Release builds compile `-p mxr -p mxr-chime-player -p mxr-mailmerge` and `tests/workspace_boundaries.rs` checks every dependency table in root `Cargo.toml` to keep `rodio` out of `mxr`.
**Rejected**: Keeping `mxr-chime-player` inside the root `mxr` package, which isolated audio crashes at runtime while still forcing `mxr` builds to compile `rodio` and link `libasound.so.2` on Linux.
**Where**: `core/chime-player/Cargo.toml`; `core/chime-player/src/main.rs`; `Cargo.toml`; `.github/workflows/release.yml`; `tests/workspace_boundaries.rs` `rodio_belongs_to_chime_player_crate_not_root_mxr`.

### mxr-mail-parse gates ARC verification behind receiver-arc and workspace lettre defaults to MIME builder
**Chosen**: `mxr-mail-parse` enables `mail-auth` only under its `receiver-arc` feature (consumed by `mxr-provider-gmail` and `mxr-provider-imap`), and workspace `lettre` enables only `["builder", "hostname"]` by default (with `tokio1-rustls-tls`, `pool`, and `smtp-transport` enabled only in `mxr-provider-smtp` and `mxr-provider-outlook`).
**Rejected**: Enabling `mail-auth` and SMTP transport features globally in workspace defaults, which pulled DNS/crypto and transport graphs into client and parsing crates that never verify ARC or open SMTP sockets.
**Where**: `Cargo.toml`; `core/mail-parse/Cargo.toml`; `core/provider-gmail/Cargo.toml`; `core/provider-imap/Cargo.toml`; `core/provider-smtp/Cargo.toml`; `core/provider-outlook/Cargo.toml`.

### TUI and LLM integration tests consolidate into shared suite binaries where env isolation allows
**Chosen**: `core/tui/tests/behavior/main.rs` combines 6 sibling TUI integration files into 1 test binary and `core/llm/tests/routing_suite/main.rs` combines 3 LLM routing integration files into 1 binary, while keeping `core/llm/tests/loopback_ignores_proxy.rs` (process-wide proxy env vars) and `core/llm/tests/trace_spans.rs` (targeted by CI `--test trace_spans`) as separate binaries.
**Rejected**: Linking a separate integration binary for every test file, which multiplied link time on crate edits, or merging tests that mutate process-global environment variables into a shared process.
**Where**: `core/tui/tests/behavior/main.rs`; `core/llm/tests/routing_suite/main.rs`; `core/llm/tests/loopback_ignores_proxy.rs`; `core/llm/tests/trace_spans.rs`.

### Unify bundled C builds for libsqlite3-sys and aws-lc-sys across host and target graphs
**Chosen**: `core/store/Cargo.toml` lists `libsqlite3-sys = { version = "0.39", default-features = false, features = ["unlock_notify"] }` under `[build-dependencies]` so `sqlx-macros` (host) unifies its feature set with `sqlx-sqlite` (target) and compiles bundled `sqlite3.c` once. Root `Cargo.toml` pins `mail-auth = { version = "=0.17.1", features = ["arc"] }` so `mail-auth` and `aws-lc-rs` share `aws-lc-sys 0.47` instead of building both `0.46` and `0.47`.
**Rejected**: Leaving `sqlx-macros` without `unlock_notify` (which compiled bundled SQLite twice per workspace build) or keeping `mail-auth = "=0.15.1"` alongside `aws-lc-rs 1.19` (which compiled two versions of `aws-lc-sys`).
**Where**: `core/store/Cargo.toml` `[build-dependencies]`; `Cargo.toml` `mail-auth`.

### Avoid bounded Unicode repetitions and Unicode edge classes in hot regexes
**Chosen**: Replace bounded repetitions over Unicode classes (`\p{L}`, `\p{N}`, `\w`, `\d`, `\D`, `[^...]`) and duplicated Unicode boundary regexes with short anchored regexes plus character-counting loops, ASCII `[0-9]` and `(?-u:\b)` on pure-ASCII keyword/date/money patterns (preventing lazy DFA non-ASCII bailouts into per-thread 256 KiB `BoundedBacktracker` caches), a shared 48-byte anchored date window instead of 15 duplicated `*DATE_EXPR` capture regexes, and `ContiguousNFA` Aho-Corasick + `char` boundary checks in `mail-parcels`. Keep `tracking_numbers::track` (PCRE2) gated only by its existing candidate filter because bare valid tracking numbers from unknown senders still shortlist for LLM review.
**Rejected**: Raising or relying on `dfa_size_limit` alone, because Thompson NFA state counts and per-thread `hybrid::dfa::Cache` / `PikeVM` / `BoundedBacktracker` caches grow linearly with unrolled Unicode UTF-8 automata and Unicode `\b` quit-byte fallbacks regardless of the lazy DFA cap.
**Where**: `packages/mail-parcels/src/{couriers,arrival}.rs`; `packages/mail-judge/src/{text,notices,cues}.rs`; `core/todo/src/{lib,money,dates,detect,complete,action_link}.rs`; `core/todo/src/asks/{completion,document,candidates,votes}.rs`; `core/records/src/{rules,subscriptions/product}.rs`; `core/deliveries/src/{heuristics,tracking}.rs`; `core/updates/src/{text,template,fact,window,numbers}.rs`; `core/reading/src/{headline,extract}.rs`; `core/reader/src/signatures.rs`.
