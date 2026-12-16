# Daemon (outside the handlers)

Paths are relative to `crates/daemon/`; a path that starts with `crates/` is relative to the repository root.

### The CLI is its own crate, so a daemon edit does not recompile it
**Chosen**: The command line lives in `mxr-cli` (`crates/cli`): the clap surface, every command, output, the IPC client facade, `--local-read`, `init_tracing` and the client half of daemon lifecycle (autostart, restart, recovery). `mxr-cli` never depends on the `mxr` package. The commands that need the daemon library in-process (foreground and `--stdio` daemons, the bug report body, doctor without a daemon, log purge cutoffs, backups, offline account repair, the `[llm.fallback]` check, API key cleaning) call it through the `DaemonHost` trait in `mxr-cli`, which the `mxr` binary implements in `src/cli_host.rs`. Code both sides need moved down: the daemon's socket, pid and identity files and `process_probe` to `mxr-client`, the text-log namespace to `mxr-config`, `terminal_text` to `mxr-core`, `classify_health`, `DoctorFindingInputs` and the shared operation names and caps to `mxr-protocol`, and the bug report body to `src/bug_report.rs`. Before the split a one-line daemon edit rebuilt about 40k lines of CLI with the rest of the library.
**Rejected**: The `mxr` library depending on `mxr-cli` for the pieces it shared with the CLI. A CLI edit would then rebuild the daemon library, and the daemon would carry CLI code again. A global host the CLI looks up instead of a passed `&dyn DaemonHost`: it hides which commands reach into the daemon and fails at run time, not compile time.
**Where**: `crates/cli/src/host.rs`, `DaemonHost`; `src/cli_host.rs`, `LibraryHost`; `src/main.rs`; `crates/client/src/daemon_process.rs`.

### A dedicated runtime lock plus Tantivy's idle lock keep daemons exclusive across versions
**Chosen**: `AppState::new` acquires `.mxr-daemon.lock` (mode `0600`, symlink-rejected) before touching the socket file, and `SearchIndex` holds Tantivy's `INDEX_WRITER_LOCK` (`.tantivy-writer.lock`) continuously — via a zero-memory `DirectoryLock` while idle and via the 1-thread 15 MiB `IndexWriter` while writing — releasing the writer after 30 s idle (`ReloadPolicy::Manual`). Holding both locks guarantees that old daemons (which only check `.tantivy-writer.lock`) and new daemons cannot coexist against the same profile, even while the writer is idle. `doctor` probes `.mxr-daemon.lock` and `.tantivy-writer.lock` directly without opening a `SearchIndex`.
**Rejected**: Holding a permanent 50 MiB Tantivy `IndexWriter` solely as the process lock, dropping `.tantivy-writer.lock` while idle (allowed cross-version `--stdio` overlap), or removing a "stale" socket first.
**Where**: `crates/store/src/workspace_lease.rs`, `acquire_daemon_lock`, `is_daemon_locked`; `src/state.rs`, `AppState::new`; `crates/search/src/index.rs`, `crates/search/src/service.rs`; `crates/cli/src/commands/doctor.rs`, `probe_index_lock`.

### The daemon finds out that Raycast opened from the macOS window list
**Chosen**: When the mxr extension is installed, the daemon reads the list of on-screen windows once a second. A Raycast window above the normal level that was not there at the last look counts as an opening, and it wakes the sync loop of each account that is not backing off. At most one opening counts every ten seconds. The comparison uses window numbers, because a Raycast Notes window can float for hours. Raycast tells extensions nothing when it opens, so the extension cannot do this for a person who has no widget. The window list gives the app name, number and level without Screen Recording permission (checked on macOS 27.0.1 with Raycast 2.16.2).
**Rejected**: A sync from a widget, because a person without a widget gets nothing. A Raycast background command, because it runs on a timer and is off after a Store install. Sharing the Raycast shortcut, because the shortcut can change and Raycast can open in other ways. `NSWorkspace` activation notices, because the daemon has no AppKit event loop.
**Where**: `src/loops/raycast.rs`, `raycast_loop`; `src/loops/raycast/windows.rs`.

### Every post-bind exit runs one ordered teardown, and the socket is unlinked last
**Chosen**: The serving body runs in a guarded scope and teardown always follows. Order: stop accepting first (so new clients get connection-refused, not a hang), drain connections and tasks, send traces, then release each transport. `UdsListener::cleanup` removes the socket file only if it is still ours, and the pid file cleanup stays daemon-level for the same reason.
**Rejected**: Unlinking the socket early, or unconditionally. A successor spawned during the drain window may already have re-bound the path, and deleting it leaves a live, syncing daemon that no client can reach.
**Where**: `src/server.rs`, `run_daemon_with_overrides` (teardown block).

### Process handlers install after startup checks and binds succeed
**Chosen**: Stop handlers are polled by the accept loop, with no detached task, after all binds work. A partial bind cleans up the earlier listeners' sockets before failing. Only the lock holder initialises tracing, so a refused second start never opens an exporter. Initialisation is serialised with desired-state writes so a stop committed during a multi-minute start wins.
**Rejected**: Detached signal tasks (they can outlive an embedded daemon invocation).
**Where**: `src/server.rs`, `run_daemon_with_overrides`.

### Startup repairs what the previous daemon's death left behind, off the startup path
**Chosen**: At boot the daemon clears `sync_in_progress`, ends assistant turns and bulk jobs that died with the old process (bulk jobs keep the counts they had), retries owed deletion cleanups on a timer, and marks scheduled sends whose outcome was never recorded as `interrupted` after surfacing each so the user can check. Syncing itself starts in the background loops with no blocking initial sync.
**Rejected**: A blocking initial sync, and leaving stale rows (a bulk job "running" forever, a silent lost send).
**Where**: `src/server.rs`, `run_daemon_with_overrides`, `run_startup_maintenance`.

### Startup index maintenance repairs only the lexical index, and marks success after the rebuild
**Chosen**: The Tantivy index rebuilds from SQLite. The marker for reader-text changes is written only after a completed rebuild, so an interrupted rebuild runs again next start. Semantic chunks stay an optional layer outside this path. If sync fills a gap before maintenance runs, nothing is rebuilt. During the rebuild window searches are held off stale or short indexes, and the hold ends when the rebuild is done or finds nothing to do. Indexing never runs `render.html_command`, because a rebuild would spawn it once per HTML message.
**Rejected**: Writing the marker when the index opens, and semantic repair on the mandatory path.
**Where**: `src/server.rs`, `run_startup_maintenance`; `src/state.rs`, `AppState::new`; `src/reindex.rs`, `reindex_in_batches`.

### Reindex answers from SQLite while the index is wiped and refilled
**Chosen**: A guard marks the index incomplete for the whole rebuild; only a complete rebuild clears it. A rebuild that fails part way drops the guard unfinished, so search keeps answering from SQLite. The change sequence is taken before a page is read, so a live update that lands after that point is resolved by the worker, and a delete applied during an overlapping rebuild still wins.
**Rejected**: Letting search read the partially built index.
**Where**: `src/reindex.rs`, `reindex_in_batches`.

### The CLI never kills or unlinks on a pid it cannot still prove is the daemon
**Chosen**: Daemon identity is checked twice (verification, then a re-check just before SIGTERM, and again before SIGKILL after the graceful-exit wait), because the pid may be recycled in each window. A record that names another pid or profile rejects the pid file outright. With no record (an older daemon) the check falls back to argv. A `ps` that will not answer is "no evidence", not a rejection, in both phases. Same-second start times (`lstart` has one-second resolution) fall back on the rest of the evidence. A scan-sourced pid was identified by profile alone, so the profile must hold again: an unreadable environment rejects.
**Rejected**: Treating silence as rejection (it stranded live daemons: pid file cleared, successor spawned, successor dies on the index lock). Using the argv `daemon` subcommand check alone (a neighbouring profile's daemon passes it). Restarting one of two live daemons for a profile (it just picks a side).
**Where**: `crates/cli/src/server.rs`, `still_the_same_process`, `pid_file_verdict`, `live_daemon_pid`, `fallback_live_daemon_pid_without_pid_file`, `recover_broken_running_daemon`; `crates/client/src/process_probe.rs`.

### The pre-signal re-check does not weigh the `--instance` name
**Chosen**: Verification may reject on the instance heuristic because a rejection falls through to the `ps` scan, which can adopt the daemon by canonical executable and environment. The re-check cannot: its "no" goes straight to clearing the pid file and unlinking the socket of a daemon never signalled. `--instance` is a marker the daemon discards, so it is not worth that.
**Rejected**: One shared check for both phases (it made them disagree and one transient `ps` failure stranded a live daemon).
**Where**: `crates/cli/src/server.rs`, `still_the_same_process` and its tests.

### Recovery re-probes before it blames a losing successor
**Chosen**: If another client's replacement binds the socket first, the successor spawned here loses the index lock and exits fast. Before reporting failure, recovery re-probes, because losing that race proves the replacement is alive. A late recovery must not unlink the files a live replacement wrote. A daemon answering on our socket is never restarted, whichever pid the earlier scan found. Someone else's replacement is judged by the same live-socket check as every other path.
**Rejected**: Reporting the successor's exit as a failure (it sends the user to debug a daemon that is running).
**Where**: `crates/cli/src/server.rs`, `recover_broken_running_daemon`.

### Restart and maintenance shutdown wait for the old process, not only its socket
**Chosen**: The old pid is captured before shutdown clears the pid file. The wait has two phases: socket gone (the daemon unlinks it at the very end of shutdown), then process gone for up to drain 5s plus runtime tasks 5s. Spawning the successor inside that window loses a race against the old daemon's cleanup. `reset --hard` relies on the daemon being fully gone before it mutates shared state.
**Rejected**: Treating socket-gone as done (it caused the `reset_cli` flake).
**Where**: `crates/cli/src/server.rs`, `restart_daemon_process`, `shutdown_daemon_for_maintenance`.

### A daemon that a service manager runs is restarted through that manager
**Chosen**: before a client restarts or recovers a daemon, it asks who runs it. On Linux the daemon is a systemd service when `SYSTEMD_EXEC_PID` in its environment equals its own pid; its cgroup names the unit. When the client cannot read the daemon's environment (another user's process), it asks systemd for the unit's `MainPID` instead. The client restarts a user unit with `systemctl --user restart <unit>`; a system unit needs root, so the client fails with the `sudo` command. On macOS `launchctl list` maps the pid to a job label, and the client runs `launchctl kickstart -k <domain>/<label>`. Before it sends the restart, it verifies the recorded profile, process start time and service owner. If the PID file contradicts the daemon identity, the client stops before sending a shutdown request. It waits for a daemon with a new pid and checks that its build matches. This applies only to a running daemon that the service manager owns: when the service is stopped, a client without `MXR_DAEMON_AUTOSTART=off` starts its own daemon as before. "Same binary" means the service's command (`argv[0]`) and the client's executable resolve to the same file. If the service's command resolves to a different binary than the client, a restart would bring back the same build: the client keeps that daemon when the IPC protocol matches, and fails with an explanation when it does not.
**Rejected**: stopping the service's daemon and spawning one from the client. The service manager then starts its own copy, finds the socket taken, and fails in a loop. Relying on `MXR_DAEMON_AUTOSTART=off` alone (every shell, script and agent has to set it). `INVOCATION_ID` as the signal (shells started from systemd units inherit it). Comparing the running daemon's executable (`/proc/<pid>/exe`, or the path in its build id) with the client's: after a Homebrew upgrade it still points at the old Cellar path, so the check would never restart. The service's command is the `bin/mxr` symlink, which resolves to the new build.
**Where**: `crates/cli/src/service_manager.rs`; `crates/cli/src/server.rs`, `restart_daemon_process`, `recover_broken_running_daemon`, `ensure_current_daemon_matches_binary`.

### A service daemon takes over from a client-started daemon
**Chosen**: when a daemon that a service manager owns starts, it looks for this profile's running daemon. If that daemon has `MXR_DAEMON_CLIENT_AUTOSTART` in its environment, the service daemon sends it SIGTERM, waits up to 15 seconds, sends SIGKILL if the process is unchanged, and starts as usual once that process has exited. If it has not exited 2 seconds after SIGKILL, startup fails. The other daemon must be proven ours first: the profile's identity record has to name its pid, its start time and this profile. This closes the gap where a client starts a daemon while the service is stopped or waiting out `RestartSec`, and the service then fails in a loop on the socket and the search-index lock. It also covers clients from older builds, which still spawn a daemon in that gap.
**Rejected**: a client that starts the service instead of spawning its own daemon. The client does not know the unit name or label while no daemon runs, and older clients would keep the gap open. Taking over from a daemon started by hand (`mxr daemon --foreground`): that is a deliberate choice, so the service still fails until the user stops it. Taking over when the other daemon's environment cannot be read.
**Where**: `crates/cli/src/server/service_takeover.rs`, `take_over_from_client_daemon`; called from `crates/cli/src/lib.rs` before the `daemon` command starts the daemon.

### Autostart waits past the normal window while the child lives
**Chosen**: A dead child fails fast with the log tail. A live one keeps getting time, because startup after an upgrade runs migrations, WAL recovery or an index rebuild before the socket binds. Autostarted daemons detach so SIGHUP from a shell does not stop them.
**Rejected**: Declaring failure at the window, which tempts the user or a wrapper into a second daemon against a half-migrated store.
**Where**: `crates/cli/src/server.rs`, `spawn_daemon_process`.

### Local lifecycle management applies only to local daemon targets
**Chosen**: Autostart, stale-socket probes and pid-file recovery run only for the default local socket. `tcp://` and `cmd://` values in `MXR_DAEMON_ADDR` and saved paired remotes own their reachability, so the daemon's own bind falls back to the default socket path and the TUI never probes the local socket for them. A degraded status answered by a live ping is enough to launch the TUI. Destructive `reset` probes the same socket the daemon binds, and fails on a malformed `MXR_DAEMON_ADDR`.
**Rejected**: Probing the bare per-instance path (reset could call a live daemon stopped and delete its state). Spawning or ping-blocking on remote targets.
**Where**: `crates/cli/src/server.rs`, `ensure_daemon_running`, `ensure_daemon_supports_tui`; `crates/cli/src/commands/reset.rs`, `discover_reset_context`; `crates/cli/src/commands/doctor.rs`.

### Account repair talks only to a local daemon, otherwise writes disk directly
**Chosen**: `repair_account` probes only the local unix socket. A running local daemon is the secrets store's single writer, and doing the write there also reloads its cached credential. With no local daemon, the in-process disk-first write runs.
**Rejected**: Going through the `MXR_DAEMON_ADDR` connector (a `tcp://` value would ship local credentials to a remote daemon, a `cmd://` value would spawn a process).
**Where**: `crates/cli/src/commands/accounts.rs`, `repair_account`; test in `tests/integration/accounts_repair_cli.rs`.

### Credentials resolve lazily and disk-first, and a bad one degrades one account
**Chosen**: IMAP and SMTP secrets resolve at connect, sync or send time, never at construction. A bad or unreadable secret makes that account unhealthy, and boot continues. Disk is read first. A keychain hit mirrors to disk and an empty keychain value counts as absent. `MXR_KEYCHAIN=off` makes disk the only source and a miss final.
**Rejected**: An eager keychain read at boot (it bricked the whole daemon over one account). Mirroring an empty secret to disk.
**Where**: `src/provider_credentials.rs`, `imap_config_with_credentials`, `disk_first_password_with`; `src/state.rs`, `create_providers_from_config`.

### Sync passes: one claim per account, a detached pass keeps its entry, a pass wakes its loop
**Chosen**: A handed-off claim keeps its entry (and generation) while the detached pass runs, so an older claim's cleanup cannot clear `sync_in_progress` on a live sync. The generation is stamped under the claim lock. A pass nobody finalised (panic or shutdown) clears the flag best-effort, with the startup reconciler as the fallback. A caller that was waiting is told its sync outlived the wait but stays alive and is not flagged as an error. A blocking caller reports the detach itself so the reaper does not emit a second terminal event. The reaper joins the aborted task before releasing the provider guard, because `abort` only lands at an await point. A finished pass wakes the sync loop with `notify_one` so the account does not wait a full interval at `sync_in_progress`. The last error stays until a pass succeeds.
**Rejected**: Dropping the entry on handoff; releasing the guard on abort without the join (two syncs write at once).
**Where**: `src/state.rs`, `claim_background_sync`, `Drop`; `src/loops.rs`, `begin_sync_pass`, `reap_detached_sync`, `finalize_sync_pass`, `run_sync_pass`.

### An account stays busy while a backfill has more pages or a background sync is queued
**Chosen**: Status reads busy for a batch with `has_more` and for an acked background sync still waiting on the provider lock. Both events `SyncError` and `OperationFailed` are always sent, since a client may watch only one. Every failure records when the next try happens.
**Rejected**: Reporting idle at the end of one pass (`mxr demo` and `mxr sync --wait` stop short).
**Where**: `src/loops.rs`, `finalize_sync_pass`, `sync_loop_for_account`.

### Whole-table repairs run once per backfill, on the backfill's last page, not per page
**Chosen**: The analytics repair and the contacts handover happen on the edge where the backfill ends, outside the "page carried messages" branch, because providers end a backfill with an empty final page (Gmail after a `nextPageToken`, IMAP when the last UID chunk is all deleted). Contacts collect into a deferred set per account. Post-sync work for deleted mail also runs outside `count > 0`. Idle ticks that sync and owe nothing do not rescan.
**Rejected**: Per-page repairs (a query storm), and gating on upserts (it left deleted mail's semantic data, attachments and contacts behind).
**Where**: `src/loops.rs`, `finalize_sync_pass`.

### The post-sync fan-out runs on a detached task and starts no automatic summaries
**Chosen**: Semantic ingest, contacts, relationship profile, rules and analytics run off the sync loop. Each worker has a bounded channel. Summaries are generated only when the user opens a thread. The envelope slice for notifications is taken before the query and sorted newest first.
**Rejected**: Inline fan-out (10+ minutes between "Gmail has new mail" and "mxr shows it") and automatic summary backfill (unbounded tasks saturated the runtime on a 100k-message backfill).
**Where**: `src/loops.rs`, `finalize_sync_pass`, `post_sync_classification`.

### The IDLE watcher snapshots the reload generation before it reads the provider
**Chosen**: `idle_loop_for_account` marks the reload receiver first, then reads the provider, then re-fetches if a reload landed in between. `reload_accounts_from_disk` swaps the provider and then bumps the generation, so a bump seen after marking happens-after the swap. A test seam injects a reload into the read window.
**Rejected**: Marking after the read (a concurrent reload could install a fresh provider while the watcher opens on the stale one and never notices, the stale-credential bug the loop exists to fix). The sync loop re-fetches each cycle and tolerates at most one stale cycle.
**Where**: `src/loops.rs`, `idle_loop_for_account`, `sync_loop_for_account`; `src/state.rs`, provider reload.

### Scheduled sends clear `send_at` and record an attempt marker in one transaction before sending
**Chosen**: At-most-once. A crashed attempt cannot re-fire, and a crash mid-send leaves an unresolved marker that startup reports. The claim is held from claim to outcome so edits wait. A failed send keeps the draft because the error carries a single-use override token and the resend command. Timers fail closed: a reminder never fires on a pass whose reply check failed.
**Rejected**: Clearing after the send (a retry could send twice).
**Where**: `src/loops.rs`, `process_due_scheduled_sends`, `process_due_timers_with_gap`; `src/server.rs`, startup maintenance.

### Rule fan-out yields between messages and gives each execution its own mutation id
**Chosen**: A yield between messages keeps the single writer connection free for sync, snooze wake and activity writes. A per-execution `mutation_id` lets a re-run (for example after a restart mid-batch) dedupe inside the 24h window.
**Rejected**: One batch holding the writer; one id per rule.
**Where**: `src/loops.rs`, `apply_rules_to_messages`.

### Background loops subscribe to shutdown before they spawn and drain in RuntimeTasks
**Chosen**: A receiver created inside a task can miss a shutdown sent before the first run, so loops subscribe first and register in `RuntimeTasks` so orderly shutdown drains them cleanly. The four 60 s maintenance loops (`snooze_loop`, `auto_reminders_loop`, `scheduled_sends_loop`, `reply_pair_reconciler_loop`) stagger their initial offsets (15 s, 30 s, 45 s, 60 s) so they do not wake up simultaneously and keep multiple idle SQLite reader connections alive. Mutation dedup rows expire at 24 h and prune hourly together with the undo log, `PRAGMA optimize`, and `PRAGMA shrink_memory`.
**Rejected**: Leaving long-running loops unregistered (harder to test and leak tasks during embedded shutdown) or waking every 60 s loop on the same second.
**Where**: `src/loops.rs`, `spawn_history_prune_loop`, maintenance loops; `src/llm_background.rs`, `spawn`; `src/server.rs`; `src/state.rs`, `RuntimeTasks`.

### Bounded allocator, runtime threads, and idle eviction keep steady-state RAM small
**Chosen**: Linux glibc builds use unprefixed jemalloc (`tikv-jemallocator` with `background_threads` and `unprefixed_malloc_on_supported_platforms`) configured via `.cargo/config.toml` (`narenas:2,dirty_decay_ms:1000,muzzy_decay_ms:0,max_background_threads:1,tcache_max:4096`), routing both Rust and bundled C (`libsqlite3-sys`, OpenSSL, ONNX Runtime) allocations through jemalloc with 1 s dirty-page decay (`dirty_decay_ms:1000`) and a 4 KiB per-allocation thread-cache ceiling (`tcache_max:4096`) without needing external `MALLOC_*` overrides. HTML helper subprocesses set `MALLOC_CONF` and `_RJEM_MALLOC_CONF` with `narenas:1,background_thread:false,dirty_decay_ms:0,muzzy_decay_ms:0,tcache_max:4096`. Release builds use `opt-level = "s"` with `strip = "symbols"`, `lto = "thin"`, `codegen-units = 1`, and `opt-level = 3` on hot crates (`libsqlite3-sys`, `sqlx-sqlite`, `tantivy`, `regex-automata`, `mail-parser`, `hnsw_rs`, `serde_json`), keeping `panic = "unwind"`, while `crates/semantic/build.rs` links static `clang_rt.osx` on macOS when `local` is enabled so CoreML `@available` checks resolve `___isPlatformVersionAtLeast` under thin LTO. Tokio caps release worker threads at 2..=4 (`max_blocking_threads(16)`), `mxr-provider-imap` runs on Tokio without `async-std`, `mxr-semantic` creates Rayon lazily (inline when disabled) and evicts idle models and HNSW indexes after 300 s, `mxr-html-worker` reaps idle helpers after 60 s, `HistoryCache` shares `Arc<[Summary]>` with deduplicated sender names and 90 s idle eviction, `AUTHORED_CACHE` caps at 256 entries / 1 MiB and evicts after 90 s idle, `ModeCache` caps at 8 entries, parks on `Notify` when idle, and only proactively rebuilds views read in the last 30 s, and workspace static `Regex` / `RegexSet` builders cap their lazy DFA cache at 16 KiB (`dfa_size_limit(16 * 1024)`) instead of the 2 MiB per-regex per-thread default.
**Rejected**: Prefixed `_rjem_` jemalloc alone (left bundled SQLite on glibc `ptmalloc2`, retaining 35–690 MiB in glibc arenas), `opt-level = "z"` (only saved 0.6 MiB `RssFile` while regressing mail-view latency 18–30%), `unsafe` `mallopt`/`malloc_trim` calls (workspace sets `unsafe_code = "deny"`), `panic = "abort"` (`html-worker` and IPC handlers rely on `catch_unwind`), and speculative 50 s `ModeCache` rebuilds when nothing changed.
**Where**: `.cargo/config.toml`; `Cargo.toml`; `src/main.rs`; `crates/cli/src/server.rs`; `crates/cli/src/commands/serve/supervisor.rs`; `crates/provider-imap/src/transport.rs`; `crates/semantic/src/cpu.rs`, `lib.rs`; `crates/html-worker/src/supervisor.rs`; `src/handler/messages/history.rs`; `src/handler/mode_cache.rs`.

### The local neural mode classifier unloads after 120 s idle and disables tokenizer Rayon threads
**Chosen**: `neural_mode` resolves its model path and manifest once in `SPEC`, keeps the process-wide `ort::Environment` in `ORT_ENV` so sessions can reload after eviction, and caches the loaded `Tokenizer` + `ort::Session` behind an `Arc` inside `NeuralModeCache` with a separate `LOAD_GATE` so concurrent cold loads do not double-allocate and `evict_idle()` never blocks on model load or inference. Load failures back off exponentially from 60 s up to 30 min instead of disabling the classifier permanently, so transient reload errors recover while disabled or missing models stay zero-cost in `SPEC`. `handler::evict_idle_caches` calls `neural_mode::evict_idle()` every 60 s from `snooze_loop` and when `mode_cache` empties, dropping the session and tokenizer outside the cache lock after 120 s idle. Before loading the tokenizer, `neural_mode` disables `tokenizers` parallelism when `TOKENIZERS_PARALLELISM` is unset so `Encoding::truncate` does not spawn Rayon's process-global thread pool (one permanent thread per CPU core that outlives the tokenizer). Sessions use `GraphOptimizationLevel::Level1`, `with_intra_threads` capped at 2, `with_inter_threads(1)`, sequential execution, `with_memory_pattern(false)` for variable-length email sequences, and intra/inter-op spinning disabled. Tokenizer loads before the session so jemalloc reuses the tokenizer's transient parse pages during ONNX protobuf load (~260 MiB lower `VmHWM` than loading the session first). On the real 1.23 GB fp32 classifier, idle eviction plus jemalloc's 1 s dirty decay returns ~1.24 GiB (`RssAnon` 1.26 GiB -> 17.2 MiB) and drops threads back to baseline (3 -> 2 vs 17 -> 14 before) with identical logits and classes across five test samples.
**Rejected**: Holding the 1.2 GiB `ort::Session` in a process-lifetime `OnceLock` (pinned 1.37 GiB private memory and 25 threads on an idle daemon), creating a fresh `ort::Environment` per load (`ort` rejects a second `ort::init().build()` per process), leaving `tokenizers` parallelism enabled (spawned 12 permanent idle Rayon threads on a 12-core host), and loading the session before the tokenizer (raised `VmHWM` from 2.00 GiB to 2.25–2.54 GiB).
**Where**: `src/handler/neural_mode.rs`, `NeuralModeCache`, `runtime::load_model`, `runtime::evict_idle`; `src/handler/mod.rs`, `evict_idle_caches`.

### Deleting mail records an owed cleanup and runs the fan-out off the delete path
**Chosen**: The delete commits first. Vector forget is bounded because sync waits on the same lock, and a timed-out forget is not retried: vectors go at the next index rebuild. A reused id arriving through another path does not clear the owed cleanup.
**Rejected**: Holding the lock across the batch, which stalls sync mid-write.
**Where**: `src/message_deletion.rs`; `src/server.rs`, startup retry.

### Demo seeding is judged by the store's own count and the account's progress, not one reading
**Chosen**: The wait keeps the last usable reading as its fingerprint. A failed poll feeds that reading back, so every non-advancing shape (all failing, alternating, two failure modes) hits the same stall clock. A daemon error stops the wait, a transport failure reconnects, a degraded snapshot waits without reconnecting. Failure is checked before completion, because a failed pass clears `sync_in_progress` and `last_synced_count` keeps the last good page. The stored message count is the finish line when the sync lands inside the same second as the startup sync. Account progress inside a page counts as movement.
**Rejected**: Trusting `sync_in_progress` after a transport error, resetting the clock on failures, using `last_synced_count` across reruns.
**Where**: `crates/cli/src/commands/demo.rs`, `wait_for_demo_sync`, `wait_for_seeded_count`, `sync_demo_account`.

### `mxr sync --wait` compares errors against a baseline taken before the trigger
**Chosen**: The daemon acks at once, so a failed sync leaves an idle account with an error that looks like an old one. The pre-trigger error is the baseline. `None` means no reading, never an empty baseline, which would make every old error look new. Polling continues through stalled or degraded status reads, and the progress line prints only when the text changes.
**Rejected**: Judging failure by `last_error` alone.
**Where**: `crates/cli/src/commands/sync_cmd.rs`, `run`.

### The demo runs beside the real profile and leaves a marker before the slow prewarms
**Chosen**: Demo config moves default bridge ports. The sticky marker lives outside the demo data dir and is written before prewarms, so a Ctrl-C during a long prewarm still leaves a usable demo. The semantic reindex runs on its own connection with `force: false`, watched by counters, and a rejection is reported at once.
**Rejected**: Marker after prewarm; blocking on a half-hour reindex call.
**Where**: `crates/cli/src/commands/demo.rs`, `run`, `ensure_demo_config`, `prewarm_demo_runtime`, `await_semantic_prewarm`.

### Long-running CLI requests use the no-deadline path
**Chosen**: Deliveries backfill, draft eval, doctor and semantic rebuilds, and compose assist call `request_with_events`, which has no timeout, because each can run for minutes and exceeds the 120s cap (#179). Progress goes to stderr so stdout stays clean. An older daemon rejects the new request instead of replaying mail.
**Rejected**: The default IPC timeout.
**Where**: `crates/cli/src/commands/deliveries.rs`, `draft.rs`, `doctor.rs`, `semantic.rs`, `compose_assist.rs`.

### `mxr daemon` byte pipe: every exit path terminates the process explicitly
**Chosen**: Upstream (stdin to socket) and downstream (socket to stdout) run separately. Downstream is the lifetime anchor and its errors are not normalised; upstream socket errors after the daemon left are. When the daemon closes, the result returns without waiting on upstream, whose stdin read is parked in an uncancellable blocking read. After piping starts there is no `?`, because a normal return would hang runtime shutdown.
**Rejected**: A single joined pump (hangs on the stdin read).
**Where**: `crates/cli/src/commands/daemon.rs`, `run`, `pump_upstream`.

### Concurrent writers: the CLI holds the config lock from read to write
**Chosen**: The running daemon also saves config, so the CLI holds the file lock across read and write. In-process writers come first, then the file lock, always in that order. A fallback `mxr` cannot use is left out so the rest of `[llm]` (including turning AI off) still applies, and `mxr llm status` explains.
**Rejected**: Last-writer-wins; failing the whole change over one unusable fallback.
**Where**: `crates/cli/src/commands/config.rs`, `run`, `apply_llm_change_to_running_daemon`; `src/state.rs`, config update and `sync_llm_from_disk`.

### Wire-protocol framing: separate halves, queued events first, canned replies for what cannot be framed
**Chosen**: `serve_client_connection` uses framed read and write halves, not `Framed::split()`, because `SplitSink` defers `encode` to the next flush and would put encode failures back on the flush path. Events queued before a response go out before it (this arm outranks the event arm), so a CLI that stops at the response sees them. An unframeable response (usually past the codec cap) gets an error reply, not a hang-up. An event too big for a frame is dropped and the client resyncs, since dropping the connection also loses the in-flight response. The first frame a lagged client sees is the resync signal.
**Rejected**: `Framed::split()`; closing the connection on an oversized frame.
**Where**: `src/serve.rs`, `serve_client_connection`, `send_frame`.

### Token gate sends inline; requests route to a bulk or hot lane
**Chosen**: Pre-auth frames go inline on the sink so `Authenticated` always precedes any event. The gate arm runs only while unauthenticated. A declared identity is fixed after authentication. Slow work (LLM, downloads, rebuilds) uses a bounded bulk pool and everything else the hot pool, so a burst of LLM calls cannot starve fast commands.
**Rejected**: Spawning the gate reply; one shared pool.
**Where**: `src/serve.rs`, `serve_client_connection`; `src/serve/ipc_conformance.rs`.

### Bridge: loopback only, stable port, no managed bridge when the port is taken
**Chosen**: Daemon-hosted serving is loopback-only until remote bridge TLS, token distribution and Host/CORS policy are a validated product decision. If the preferred port is busy the daemon runs without its managed bridge and `mxr web` reports the conflict with process-owner diagnostics. A cached port that stops answering is cleared and the configured port is checked next. The web sign-in code is never printed in a URL.
**Rejected**: Binding non-loopback; picking a random port (the local URL must stay stable); printing the coded URL.
**Where**: `src/bridge.rs`, `spawn_bridge_loop`; `src/server.rs`; `crates/cli/src/commands/web.rs`.

### Activity recording keeps counts and ids, never content
**Chosen**: The mapper records kind and counts for compose, ids and counts for reading and highlights, and nothing for records (amounts, references, account numbers) until the catalog has an ids-and-counts shape. Previews are not activities. No wildcard arm, so a new `Request` variant breaks the daemon unit tests until it is logged or skipped on purpose. Pause drops entries silently. The cache evicts the lowest `ts`.
**Rejected**: Logging bodies, notes, quotes; a wildcard arm.
**Where**: `src/activity/mapper.rs`, `map_request`; `src/activity/mod.rs`, `worker_loop`; `src/activity/privacy.rs`.

### Logging never captures secrets, and logging setup cannot block config recovery
**Chosen**: async-imap and tungstenite are filtered out of both log sinks at TRACE because they log LOGIN passwords, message bodies and paired credentials. Tracing init does not load config strictly, so `mxr config` can open bad TOML. The logger's config read does not use `load_config` (its missing-file DEBUG event would re-enter the writer). Errors from parsing the LLM keys file never name its contents. Log reads do not initialise or rotate the files they read, and a purge does not hold the archive lock across a database wait.
**Rejected**: Default dependency log levels; recursive config loading in the writer.
**Where**: `crates/cli/src/lib.rs`, `safe_dependency_log`, `init_tracing`; `crates/config/src/logging.rs`; `crates/cli/src/commands/logs.rs`; `src/llm_keys.rs`.

### Config-driven providers: setup first, then the address registry; every restart owes reconciliation
**Chosen**: The registry is built after provider setup inserts configured accounts, so the first sync sees primaries. It starts empty (direction reads Unknown). Repair debt lives in memory, so a restart marks every stored account as owing a reconciliation on its next pass. Config-only accounts get the colour and tag insertion will store, in key order, with configured tags reserved. A pass that cannot get a current address set classifies Unknown.
**Rejected**: Classifying from a stale address set; trusting in-memory debt across restarts.
**Where**: `src/state.rs`, `AppState::new`, `create_providers_from_config`, `reload_accounts_from_disk`; `src/loops.rs`, `run_sync_pass`; `src/account_identity.rs`.

### Status degrades honestly: no readings print unknown, not zero
**Chosen**: A degraded snapshot prints "unknown" where the daemon sent filler zeros, empties `sync_statuses` so the health class cannot read healthy, but still reports the version fields read without the database. A count with `total` falls back to the sample size for older daemons that never send `total`.
**Rejected**: Printing filler values with a contradicting note.
**Where**: `crates/cli/src/commands/status.rs`, `render_status`; `crates/protocol/src/types.rs`, `classify_health`; `crates/cli/src/commands/events.rs`, `render_event`.

### Mutations and compose: what the CLI refuses and what it only warns about
**Chosen**: An HTML body never opens `$EDITOR` (round-tripping it through markdown destroys the markup). An unresolved reference is a warning. `--draft` is computed locally as "not sending" instead of relying on clap's conflict. Draft files go to the 0700 scratch dir with 0600 perms. Selection de-duplicates threads keeping the newest message and over-fetches as a margin, capped. If `--first` and `--limit` both arrive, `--first` wins. Non-interactive confirmation refuses rather than guesses. Reply, forward and send previews carry a token so the daemon refuses a send if anything changed. Web sign-in codes stay out of URLs.
**Rejected**: Opening the editor on HTML; world-readable temp files; unbounded over-fetch.
**Where**: `crates/cli/src/commands/mutations/compose.rs`, `crates/cli/src/commands/selection.rs`, `crates/cli/src/commands/messages.rs`, `crates/cli/src/commands/labels.rs`.

### CLI parsing: duration units are peeled by character
**Chosen**: `parse_duration_ms` and `parse_duration_secs` take the last character, not the last byte, so a multibyte trailing character fails to match instead of panicking at `split_at`. Units are ASCII.
**Rejected**: Byte slicing.
**Where**: `crates/cli/src/commands/activity.rs`, `parse_duration_ms`; `crates/cli/src/commands/history.rs`, `parse_duration_secs`.

### Remote hosting stop and setup survive crashes
**Chosen**: Setup persists the old receipt and the new intent before replacing a service file, so a crash on either side of the rename reconciles without adopting unrelated contents. A tagged daemon exiting during its own drain counts as a successful stop even if the final reply is lost. A hosting-only stop leaves local provider work running (launchd kills children in a stopped job's group). The daemon's socket and index lock stay the ownership arbiter.
**Rejected**: Replacing the file first; requiring the final Shutdown reply.
**Where**: `crates/cli/src/commands/serve/hosting.rs`, `setup`, `stop`; `crates/cli/src/commands/serve/runner.rs`.

### Test hygiene that encodes a decision
**Chosen**: The activity invariants test scans from `CARGO_MANIFEST_DIR` (the workspace root, since the `mxr` package manifest is the root `Cargo.toml`) and skips build output, `node_modules` and dot-directories, because `.claude/worktrees/` holds full checkouts that would count another branch's edits. Demo CLI tests use a uniquely named binary so a developer's real demo daemon is never adopted. The reset test waits for the process to exit, not the socket.
**Rejected**: `../..` from the manifest dir, and the stock `mxr` binary name.
**Where**: `tests/integration/activity_invariants.rs`, `workspace_root`, `walk`; `tests/integration/demo_cli.rs`; `tests/integration/cli_journey.rs`.

### Periodic jobs skip work when their inputs did not change
**Chosen**: Each periodic job checks a cheap input marker before it runs its heavy query. The assessment reconciler reads `assessment_inputs.revision` and skips the dirty-thread scan for an account while the revision equals the one read before that account's last clean pass. Every trigger that marks a thread dirty also bumps that revision. The Wrapped warmer checks the mail view sequence. Label counts track changes to `messages` and `message_labels`, plus label inserts and deletes. Updating a label changes the view sequence only. Otherwise writing the derived counts would trigger another recount. A cursor or to-do update cannot change those counts. These jobs read their sequence before the query while holding the writer connection. The reply-pair reconciler uses the same view sequence, because a waiting reply can link only after a commit. The five-minute contacts loop skips its refresh when no address is queued. A sync pass checks that label links exist with `EXISTS`, not with a count. The feed catches local flag changes even when a provider without CONDSTORE never reports them back. The warmer renews the cached entry, so it does not expire, and moves its window end to now. It recomputes when stored mail is dated after the cached window end and no later than now, because a future-dated message comes due without any new write. A contacts refresh rewrites only rows whose aggregate changed, so `refreshed_at` stays the briefing version and an idle refresh commits nothing.
**Rejected**: Keeping fixed-interval full scans. On a mailbox with 121k messages, these jobs held reader connections for 1–10 s each, many times a minute, and starved status and interactive reads. Recording the marker after a run was also rejected, because a change that lands during the run would be missed. Recounting labels only when the batch changed mail was rejected too, because it leaves local flag changes uncounted.
**Where**: `src/handler/assessments.rs`, `reconciler_loop`; `../sync/src/engine.rs`, `recount_labels_if_changed`; `../store/src/change_feed.rs`, `ChangeFeed::watch`; `../store/src/pool.rs`, `label_inputs_landed`; `src/loops.rs`, `reconcile_changed_reply_pairs`, `refresh_queued_contacts`, `warm_default_wrapped`, `renew_unchanged_wrapped`; `src/state.rs`, `wrapped_cache_renew`; `../store/src/contacts.rs`, `refresh_contacts`.

### Assessment pages limit how much mail the daemon holds at once
**Chosen**: When the configuration, change sequence and input revision stay the same, the reconciler backs off from two seconds to one minute. After a clean pass, a change in another account can advance the global revision. Before scanning threads again, the daemon checks for dirty threads or newer sender revisions in this account. An index on account and revision lets SQLite skip older senders. Startup and configuration changes still require a full pass. It reads up to 100 dirty threads per page and aims for at most 1 MiB of body text. A synthetic 31 KiB message with many short sentences produced a 435 KiB assessment. The page holds those results until the revision check. A larger thread gets its own page so the whole thread keeps one revision check. Each assessment batch reads up to four messages and their predecessors. The projection queue returns message IDs and revision checks without copying full assessments.
**Rejected**: A fixed two-second interval repeats checks on idle accounts. A global revision alone makes every account scan its full history when one receives mail. A thread count alone lets a few large bodies fill memory. A 256 KiB budget slowed long-message repair by repeating the setup for each page. Splitting a thread across pages would require a revision check across pages. Loading every body in a long thread at once would defeat the page budget. Copying full assessments for replay wastes memory because the queue only needs IDs, input fingerprints, context tokens and revisions.
**Where**: `src/handler/assessments.rs`, `reconciler_loop`; `../store/src/assessments.rs`, `assessment_changes_since`, `dirty_assessment_threads`, `../store/migrations/124_assessment_sender_revision.sql`; `src/handler/ask_assessments.rs`, `prepare`; `../store/src/asks_projection.rs`, `pending_asks_projections`.

### After a clean pass, the reconciler finds dirty threads from the senders that changed
**Chosen**: An account with a settled revision starts the dirty-thread query from two small sets: threads marked dirty, and threads with mail from a sender whose revision is above the settled revision. The query then applies the same dirty test as the full scan, so both return the same pages. Every trigger that writes a thread or sender revision advances the global revision first, so a change after the settled read always has a higher revision. On an account with 112k messages, the pass after one new message read 0.1 MB, down from 579 MB. The join compares `lower(m.from_email)` with `+s.email`. Without the `+`, the text affinity of `s.email` stops SQLite from using the sender expression index, and it reads every message of the account.
**Rejected**: The full scan after every message. It computes the effective revision of every thread in the account to find the few that changed. Using the sender-driven query with no settled revision was also rejected: startup, a configuration change and a failed pass have no revision that a clean pass confirmed.
**Where**: `src/handler/assessments.rs`, `reconciler_loop`, `reconcile_dirty_page_at`; `../store/src/assessments.rs`, `dirty_assessment_threads_since`.

### New mail re-assesses a sender's threads only when the classifier's sender facts change
**Chosen**: Each row of `assessment_sender_inputs` holds a digest of the sender facts that `desk_signals` reads, and the revision at which those facts were seen. Before the reconciler scans dirty threads, it recomputes the digest for up to 200 unsettled senders and writes the previous revision back when the digest matches, so `assessment_effective_thread_inputs` stops reporting every thread from that sender as changed and only the arriving thread is assessed. A sender whose facts changed keeps its new revision. The digest covers `wrote_to` from the contact row, `templated` from the subject history that `attach_histories` adds for senders the account never wrote to, and whether the address is one the account wrote to through its aliases. A sender whose address appears in more than one case spelling stays unsettled, because `sender_histories` then attaches a different history, and a digest without the spelling would leave a stale `templated` answer. Digests are read before the settle lock and written under it, and the update only applies to the revision that was read, so mail that arrives during a settle leaves the sender unsettled. A materialisation holds the same lock while it reads revisions and writes answers, so a settle cannot roll a revision back mid-assessment. The migration sets each sender's facts revision to its current revision without advancing it, so the first pass after an upgrade records the digests without reassessing anything.
**Rejected**: Advancing a sender's revision only when its facts change inside a trigger. The facts need queries the daemon makes, such as the subject history and the written-to addresses. Keeping the assessed revision outside the large assessment row writes one small row per unchanged answer but still assesses every thread from the sender, and storing less in an assessment shrinks the row without reducing the fan-out. Settling a sender whose address is spelt two ways would need the digest to know which spelling supplied the attached history.
**Where**: `src/handler/assessments.rs`, `settle_senders`, `settle_thread_senders`, `settle_account_senders`, `materialize_threads_at`, `reconciler_loop`; `src/handler/sender_context.rs`, `sender_fact_digests`; `../store/src/assessments.rs`, `settle_assessment_senders`, `unsettled_assessment_senders`, `unsettled_thread_senders`, `sender_spellings`; `../store/migrations/127_assessment_sender_facts.sql`; `src/state.rs`, `sender_facts_gate`.

### Reply reconciliation starts with the pending queue
**Chosen**: `CROSS JOIN` fixes SQLite’s join order so an empty `reply_pair_pending` queue requires no message lookups.
**Rejected**: With an ordinary `JOIN`, SQLite can scan the reply index first and check every reply against an empty queue on each idle pass.
**Where**: `../store/src/reply_pairs.rs`, `RESOLVABLE_REPLIES_SQL`, `reconcile_starts_with_the_pending_queue_even_without_statistics`.

### Semantic backend migration runs on active sync cycles without waiting for idle
**Chosen**: When semantic search is enabled, `sync_loop_for_account` checks `state.semantic.needs_backend_migration()` after each successful sync pass and spawns `backfill_active_limited(200)` immediately when a backend upgrade is pending, without waiting for zero new messages or 30 idle minutes. Migration-triggered backfill does not itself reset `last_message_sync_at` (a pass that synced new messages still updates it before the migration check), keeping normal idle tracking accurate.
**Rejected**: Gating backend migration on the 30-minute idle window, which starves busy mailboxes and leaves semantic search falling back to lexical ranking indefinitely after a `fastembed` upgrade.
**Where**: `crates/daemon/src/loops.rs`, `sync_loop_for_account`.

### Updates, delete fan-out, relationship reads and semantic delete rebuilds stay bounded
**Chosen**: `Store::assessment_facets_for_messages`, `ask_freshness_for_messages` and `asks_for_messages` chunk IDs by `SQLITE_BIND_CHUNK` inside one read transaction and stream rows instead of buffering one `fetch_all` vector. `Store::mode_candidates`, `place_candidates`, `recent_from_senders`, `update_fact_inputs`, `recent_contact_messages` and `recent_user_voice_messages` stream rows one at a time. Direction previews count changes. Applying them keeps at most 512 changed IDs at a time in one transaction. Background writing profiles share the database permit with contact refreshes because each holds a reader for the full pass. They skip text processing below 20 eligible messages and retain IDs and metrics so the daemon can choose examples without holding up to 500 original and cleaned bodies. `update_fact_inputs` returns both `text_plain` and `text_html`, because senders often put a sign-in code in only one of them (D201). `facts_for` checks `update_body_message_ids` before loading stale bodies in batches of four. Each batch reads bodies and arrival times in one SQLite statement. Separate reads could see a new body with an old header date and cache the wrong expiry. Groups of 64 share a cache write. Sync computes facts for arrivals. The first Updates request fills gaps and reads history in groups of 100 senders. This can slow the first request after an upgrade, but avoids loading the entire inbox on every restart. `AccountKinds::load` materialises pending threads per chunk and reloads facets only for those pending threads. `drain_pending_forgets_coalesced` uses `ForgetDrainGate` on `AppState` so concurrent delete fan-outs coalesce into one active runner plus at most one follow-up pass, probes direct paths for up to 64 IDs before falling back to `read_dir`, and takes `lock_message_cleanup` per message only for IDs with directories on disk before one batched `existing_message_ids` check for semantic forgetting. `generate_relationship_summary` checks LLM configuration, attempt backoff, metadata-only `summary_due` and `contact_has_live_arrival` before loading message bodies, and contact/voice SQL queries cap `text_plain` at 32,768 characters and `text_html` at 65,536 characters. `SemanticEngine` coalesces delete-only HNSW rebuilds under a fixed 30-second ceiling from the first delete while immediate search filtering stays in place via `chunks_by_id`.
**Rejected**: Unbatched `fetch_all` across tens of thousands of inbox rows, double-loading bodiless message bodies, scanning every inbox on the first To do tick, running overlapping `read_dir` walks on every single-message move, loading 40 full message bodies before checking whether a summary is due or enabled, and launching back-to-back full HNSW graph copies during move bursts.
**Where**: `crates/store/src/analytics.rs`, `crates/relationship/src/service.rs`, `crates/relationship/src/stylometry.rs`, `crates/daemon/src/loops.rs`, `crates/store/src/asks.rs`; `crates/store/src/places.rs`; `crates/store/src/updates.rs`; `crates/store/src/contact_style.rs`; `crates/store/src/user_voice_profile.rs`; `crates/daemon/src/handler/updates.rs`; `crates/daemon/src/handler/places.rs`; `crates/daemon/src/message_deletion.rs`; `crates/daemon/src/state.rs`; `crates/relationship/src/summary.rs`; `crates/relationship/src/commitments.rs`; `crates/semantic/src/lib.rs`.

### Smaller choices worth a line
- `request_timeout` resolves once; `mxr demo` sets its env before any request goes out. Where: `crates/cli/src/ipc_client.rs`. A clean close from the daemon stays retryable rather than claiming a version mismatch.
- Shell hooks never fetch remote data to build a payload; a stale cache pointer or a directory is ignored. Where: `src/loops.rs`, `shell_hook_payload`.
- `looks_like_email` is deliberately loose (one `@`, a dot in the domain) to tell a message id from a sender, not to validate RFC 5322. Where: `crates/cli/src/commands/mutations/mod.rs`.
- Sync progress totals add the remaining count to what is stored, and reset on restart because the account re-pages from scratch. Where: `src/loops.rs`, `src/state.rs`.
- `hostile_filenames_stay_inside_target_dir` pins that a CLI attachment copy cannot escape `--dir`. Where: `crates/cli/src/commands/mutations/attachments.rs`.
