# A daemon that cannot use its database says it is healthy

Status: open, found 2026-12-01 on v0.6.251. The cause of that stall is fixed (sqlx 0.9.1, below). The reporting is not.

## What happened

A daemon on a 121,016-message store stopped syncing at 2026-11-30 05:18 UTC and stayed that way for 39 hours, until it was restarted. Every acquire from a pool failed with `pool timed out while waiting for an open connection` (4,615 log lines), and one Tokio worker used a whole core.

`mxr doctor` answered `"healthy": true`, with `last_successful_sync_at` 39 hours old, and `mxr status` answered `"degraded": false`. Each failed sync was logged with class `network` and retried, so nothing told the person.

## The cause of the stall

sqlx 0.9.0 returned a connection to the pool's idle queue and released its permit before it raised `num_idle`. When another task took that connection in between, the counter went below zero and wrapped. The pool's maintenance task then ran `for _ in 0..num_idle()`, which never ends and never yields.

- A sample of the thread (31 of 31, `perf_event_open`) was in `sqlx_core::pool::inner::spawn_maintenance_tasks`, with `AsyncSemaphore::try_acquire` as the leaf.
- Four tasks calling `try_acquire` on a one-connection pool for 20 s: the highest idle count was 18446744073709551615 on sqlx 0.9.0, and 1 on sqlx 0.9.1.

sqlx 0.9.1 raises the counter first and limits the loop to the pool's size. The same upgrade removed the vendored `sqlx-sqlite`: 0.9.1 allows `libsqlite3-sys` 0.39, which carries the fix for RUSTSEC-2026-0459.

## Still open

1. `doctor` and `status` should not say healthy when no enabled account has synced for many of its intervals, or when a pool acquire times out again and again.
2. A store error in a sync should not have the class `network`.
3. The rail and the status bar could then say that mail is not arriving.
