# The engine can keep running for a minute or more after it stops

Status: open

If you quit mxr while it indexes mail for search by meaning, the engine can
stay alive after it logs `daemon shutdown drain completed`. It uses about two
processor cores until the current batch ends. Nothing on screen shows this.
`mxr restart` waits 12 seconds for the old process
(`DAEMON_EXIT_DRAIN_TIMEOUT` in `core/cli/src/server.rs`) and then fails with
"is still shutting down".

It was first seen on a Mac with 0.6.398. That engine was still running more
than 80 seconds after the stop request, and was then killed.

## The process waits for work that it cannot cancel

The embedding model runs in `tokio::task::spawn_blocking`
(`embed_texts` in `core/semantic/src/lib.rs`). One call takes up to 512 pieces
of text and cannot be interrupted. `shutdown_runtime_tasks` in
`core/daemon/src/state.rs` stops waiting after 5 seconds and aborts the
`semantic_worker` task, but the model call continues.

`main` in `core/daemon/src/runtime/mod.rs` then drops the tokio runtime. That
drop waits, with no time limit, for each blocking call that has started.
Stack samples taken after the drain show the main thread waiting and two
worker threads computing.

## Reproduce it

Checked on 27 December 2026 on Linux, with an isolated profile and the fake
provider.

1. Seed 3,000 fake messages with semantic search on. Give each one a body of
   about 2,200 words. The usual short demo messages end too quickly.
2. Start `mxr daemon --foreground`, then run `mxr semantic reindex --force`.
3. After about 10 seconds, send SIGTERM to the engine.

| Engine | Other load on the computer | Drain ended | Process ended |
| --- | --- | --- | --- |
| Without a fix | Light | 10.0 s | 35.3 s |
| Without a fix | A release build | 10.1 s | 76.8 s |
| Without a fix | Heavy | 10.0 s | 72.9 s |
| With the trial fix, 3 runs | Heavy | 10.1 s | 11.2 to 11.6 s |

Times start at the stop request. The first 5 seconds are the wait for open
connections, because the reindex command was still connected.

## A time limit on the last wait fixes it

The trial fix keeps the runtime in a variable, runs `block_on`, and then calls
`runtime.shutdown_timeout` with a limit of 1 second. It changes one file. The
three runs ended with exit code 0, the engine started again after each one, and
SQLite's `integrity_check` returned `ok`.

Before it ships:

- Add a test in which a blocking call outlasts the limit and the process still
  ends.
- Repeat the stop test on macOS. The model library's exit code can behave
  differently there.
- Check the other blocking calls that the limit can cut off. They include the
  search index commit, the attachment cache and saved Outlook sign-ins. A
  forced kill can already cut them off today.

A smaller batch per model call would also shorten the drain itself. That is a
separate change, because it can make indexing slower.

[Supervised shutdown](supervised-shutdown-followups.md) records the related
limits for engines that a system service runs.
