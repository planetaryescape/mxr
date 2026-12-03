# Maintenance shutdown waits the full 12 s for a daemon that has already exited

**Status:** open · **Found:** review of #1101 (code moved unchanged by the CLI split) · **Severity:** nice-to-have

## What happens

`shutdown_daemon_for_maintenance` in `crates/cli/src/server.rs` waits up to 12 s for the old
daemon PID with `process_is_alive`. That probe reports a zombie as alive. If the daemon
exited but is not yet reaped, the loop runs the full 12 s.

`wait_for_process_exit` in the same file already uses `process_has_exited`, which treats a
zombie as exited. The review placed this in `restart_daemon_process`. On `origin/main` at
`1ab87efd6`, that function uses `wait_for_process_exit`; the zombie wait is in
`shutdown_daemon_for_maintenance`.

## Smallest fix

Replace the loop with `wait_for_process_exit(pid, Duration::from_secs(12))`.
