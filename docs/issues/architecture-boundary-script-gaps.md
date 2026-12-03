# The architecture boundary script misses some crates and dependencies

**Status:** open · **Found:** review of #1101 · **Severity:** important

`scripts/check_architecture_boundaries.sh`, checked on `origin/main` at `1ab87efd6`.

## Crates with no `ALLOW` entry are skipped

The loop runs `continue` for a package that is not in `ALLOW`. Six packages have no entry: the
root `mxr` package and the crates `mxr-client`, `mxr-mcp`, `mxr-transport`, `mxr-composer` and
`mxr-deliveries`. The
architecture doc says `mxr-transport` depends on no mxr crate, but an internal dependency
added there passes CI.

Fix: add entries for these packages, and report an unknown package as an error.

## Aliased and target-specific dependencies are not checked

The script reads the keys of `[dependencies]` only. An alias such as
`store = { package = "mxr-store" }` has a key that does not start with `mxr-`, so it is not
checked. Dependencies in `[target.*.dependencies]` are not read at all.

Fix: resolve each dependency to its `package` value, and also read the target tables.
