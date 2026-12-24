---
title: Run mxr under systemd on Linux
description: Run the foreground daemon with systemd as its sole process owner.
---

Run the daemon in the foreground under a user service. The service manager owns
startup and replacement; clients use the same profile paths and set
`MXR_DAEMON_AUTOSTART=off` so an outage never creates a second daemon.

Servers often do not have the library that mxr needs to start. Install
[the D-Bus library](/getting-started/install/#linux-d-bus-library) first, even
if you set `MXR_KEYCHAIN=off`.

Create `~/.config/systemd/user/mxr.service`:

```ini
[Unit]
Description=mxr mail daemon
[Service]
Type=simple
Environment=HOME=%h
Environment=XDG_RUNTIME_DIR=%t
Environment=MXR_CONFIG_DIR=%h/.config/mxr
Environment=MXR_DATA_DIR=%h/.local/share/mxr
Environment=MXR_DAEMON_AUTOSTART=off
Environment=MXR_KEYCHAIN=off
ExecStart=%h/.local/bin/mxr daemon --foreground
Restart=on-failure
RestartSec=3
TimeoutStopSec=45
KillSignal=SIGTERM

[Install]
WantedBy=default.target
```

Enable it with `systemctl --user daemon-reload` and
`systemctl --user enable --now mxr.service`. For services that should start
before login, enable lingering with `loginctl enable-linger <user>`.

Run clients with matching identity settings:

```sh
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
export MXR_CONFIG_DIR="$HOME/.config/mxr"
export MXR_DATA_DIR="$HOME/.local/share/mxr"
export MXR_DAEMON_AUTOSTART=off
export MXR_KEYCHAIN=off
mxr status --format json
```

The service and clients must resolve to the same config, data and runtime
directories. With autostart off, a reachable compatible daemon remains usable.
If the daemon is unavailable or its build differs from the client, mxr tells you to
inspect or restart the systemd service; it does not spawn or replace the
process.

After a Linux upgrade, keep `mxr` and `mxr-runtime` together if you
installed the pair from the release archive. With autostart off, restart
the service yourself and check `daemon_version` and `daemon_build_id`.

```sh
systemctl --user restart mxr.service
mxr status --format json
```

A client without `MXR_DAEMON_AUTOSTART=off` also leaves a running service
daemon to systemd. When the service runs the same `mxr` binary on an older
build, the client runs `systemctl --user restart mxr.service` and waits for
the new daemon. If the client cannot verify the daemon’s identity and service
owner, restart the service through systemd. When the service runs a different
binary, the client keeps
the daemon if its IPC protocol matches and reports an error if it does not.
It does not start a second daemon beside the service. When the service is
stopped, such a client starts its own daemon. When systemd later starts the
service, the service daemon stops that client-started daemon and takes over.

With `MXR_KEYCHAIN=off`, IMAP/SMTP passwords must be in the active config
directory's `secrets.toml` file, protected with mode `0600`. Gmail and Outlook
OAuth store their token caches in private `0600` files in the active token
directory (default `$MXR_DATA_DIR/tokens`, or `MXR_TOKEN_DIR` when set).
`MXR_KEYCHAIN=off` keeps the Gmail files as plain text, because the encryption
key needs a secret store, and it skips Gmail's one-time keychain migration read.
Use full-disk encryption on such a host. If you copy encrypted Gmail token files
from a desktop, sign in again on the server. After a sync attempt, run
`mxr doctor --format json`; an observed missing IMAP sync credential identifies
the account and gives disk-secret or keychain remediation without printing a
secret or endpoint URL. Doctor does not aggregate SMTP send failures yet.

LLM providers are optional. A model request failure appears in the daemon's
process-local LLM status and in the affected feature's health; a later successful
request clears that feature's degraded state. Status does not probe the model,
and core mail readiness does not depend on model availability.

Linux glibc release builds built from this repository use unprefixed jemalloc with background page decay (`narenas:2,dirty_decay_ms:1000,muzzy_decay_ms:0,max_background_threads:1,tcache_max:4096`) for both Rust and bundled C (`libsqlite3`) allocations, returning unused pages to the OS within seconds after transient sync, query, or delete bursts. If you add systemd `MemoryHigh` or `MemoryMax` limits, size them for peak sync and indexing work rather than idle RSS.

The daemon handles SIGTERM through orderly shutdown. Keep the service stop
deadline finite because already-running blocking work cannot always be
cancelled. A stopped analytics backlog may need a separate rebuild; this recipe
does not promise automatic replay.
