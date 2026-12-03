# `mxr bug-report` output file and status line problems

**Status:** open · **Found:** review of #1101 (code moved unchanged by the CLI split) · **Severity:** important

All three are in `crates/cli/src/commands/bug_report.rs`, checked on `origin/main` at `1ab87efd6`.

## The report file can be read by other local users

`run` writes the report with `std::fs::write`, which uses default permissions. The default
path is in `std::env::temp_dir()`. On macOS that directory is per user, but `TMPDIR` can point
to a shared one, and on Linux it is usually the shared `/tmp`. With `--no-sanitize`, the report
can contain tokens.

Fix: create the file with mode `0o600`, and with `create_new` on the default path.

## Two reports can get the same default path

`default_report_path` keeps only the first 8 characters of a UUIDv7. Those characters are
timestamp bits that change about every 65.5 s. Two reports made on the same day in the same
65.5 s window get the same path, and the second overwrites the first.

Fix: keep the full UUID in the file name.

## The status line breaks `--stdout` piping

With `--stdout` and also `--output`, `--edit`, `--clipboard` or `--github`, the report goes to
stdout and the file is also written. The line "Bug report saved to …" then goes to stdout
too, after the report.

Fix: print the status line to stderr when `options.stdout` is set.
