# `mxr bug-report` output file and status line problems

**Status:** open · **Found:** review of #1101 (code moved unchanged by the CLI split) · **Severity:** important

All three are in `crates/cli/src/commands/bug_report.rs`, checked on `origin/main` at `1ab87efd6`.

## The report file can be read by other local users

`run` writes the report with `std::fs::write`, which uses default permissions. The default
path is in the shared temp directory. With `--no-sanitize`, the report can contain tokens.

Fix: create the file with mode `0o600`, and with `create_new` on the default path.

## Two reports can get the same default path

`default_report_path` keeps only the first 8 characters of a UUIDv7. Those characters are
timestamp bits, so two reports made on the same day within about 65 s get the same path,
and the second overwrites the first.

Fix: keep the full UUID in the file name.

## The status line breaks `--stdout` piping

With `--stdout` and also `--output`, `--edit`, `--clipboard` or `--github`, the report goes to
stdout and the file is also written. The line "Bug report saved to …" then goes to stdout
too, after the report.

Fix: print the status line to stderr when `options.stdout` is set.
