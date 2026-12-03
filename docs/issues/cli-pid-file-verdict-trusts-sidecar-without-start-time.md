# The PID file check trusts the identity record when `ps` gives no start time

**Status:** open · **Found:** review of #1101 (code moved unchanged by the CLI split) · **Severity:** important

## What happens

`pid_file_verdict` in `crates/cli/src/server.rs` compares the recorded start time with the
start time `ps` reports for the PID. When `ps` gives no start time, it returns `true` and
trusts the identity record. The check before the signal then accepts any `mxr daemon`
command line and does not check its profile again. If the PID was reused by a daemon of
another profile, that daemon can get SIGTERM.

Checked on `origin/main` at `1ab87efd6`: the `None => true` arm in `pid_file_verdict`.

## Smallest fix

When the start time is missing, do not signal the process unless its profile is verified
some other way. Add a test for the missing-start-time case.
