# Two copies of mxr restart each other's daemon

Status: open

If a Mac has the Mac app and a separate `mxr` command, each one restarts the
daemon that the other one started. This happens even when both copies are the
same version.

A client restarts the daemon when its build ID differs from its own.
`daemon_build_id_for` in `sdks/rust/src/connection.rs` builds that ID from the
version, the path, the file size and the modified time. Two installed copies
have different paths, so their IDs never match.

`mxr` skips the restart when a system service runs the daemon from another
binary. See `keep_service_daemon_on_other_binary` in `core/cli/src/server.rs`.
The Mac app does not use such a service.

## Reproduce it

Checked on 24 December 2026 with the published 0.6.393 files for Apple silicon.

1. Make an empty test folder. Set `HOME`, `MXR_CONFIG_DIR`, `MXR_DATA_DIR` and
   `MXR_SOCKET_PATH` to paths inside it. Set `MXR_INSTANCE` to a test name and
   `MXR_KEYCHAIN=off`. Set an unused `port` under `[bridge]` in `config.toml`.
2. Run `mxr-engine web --session-json --no-open` from `mxr.app/Contents/MacOS`.
   The Mac app runs this command when it opens.
3. Run `mxr status` from the command-line download.
4. Repeat steps 2 and 3.

| Command | Result |
| --- | --- |
| App engine, first run | Starts the daemon |
| Command-line `mxr` | Restarts the daemon |
| App engine | Restarts the daemon |
| Command-line `mxr` | Restarts the daemon |
| Command-line `mxr` again | Keeps the daemon |
| App engine | Restarts the daemon |
| Symlink to the app engine | Keeps the daemon |

Each restart prints `Restarting daemon to match the current binary...`.

The test had no mail account. It did not measure what a restart does to an open
app window, a sync or a send.

## Who it affects

- A person who has the Mac app and also installs `mxr` with Homebrew or
  `install.sh`.
- A person who has the Mac app, Homebrew's `mxr` and Email To-Dos. Email To-Dos
  uses Homebrew's copy first.

Setup does not offer the command-line tool to Mac app users for this reason.

## Done when

- Two copies of the same version can share one daemon.
- An upgrade still replaces a daemon that runs the old version.
- A developer build still replaces a daemon that runs an older build.
