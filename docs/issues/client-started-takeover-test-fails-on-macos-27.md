# `only_a_client_started_process_counts_as_client_started` fails on macOS 27

**Status:** open · **Found:** review of #1101 · **Severity:** nice-to-have

## What happens

The test in `crates/cli/src/server/service_takeover.rs` starts `sleep` from `PATH` (`/bin/sleep` on macOS) as a stand-in
daemon, with and without the client-started environment variable. It then reads that
variable back through `ps -E`.

On Darwin 27.0.0, `ps -E` shows no environment for `/bin/sleep`, so the test fails. It
passes in CI on Linux. The real `mxr` daemon is not affected, because `ps -E` shows the
environment of other programs.

## Smallest fix

Use a stand-in that `ps -E` can read on macOS, such as a copy of a non-platform binary or a
test helper binary, in place of `sleep`.
