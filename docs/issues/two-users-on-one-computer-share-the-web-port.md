# Two people on one computer cannot both open mxr's window

Status: open

If two people are signed in to the same computer and both run mxr, only the
first one can open the web app or the Mac app window. The second person's
engine runs, and the command line works.

Each engine serves the web app on `127.0.0.1:42829`. All user accounts on a
computer share its loopback ports, so the second engine cannot use that port.
It logs "HTTP bridge disabled because its port is unavailable" (`core/daemon/src/server.rs`)
and continues without the web app.

The Mac app opens its window with `mxr web --session-json --no-open`
(`clients/desktop/src-tauri/src/mxr_cli.rs`). That command tries the same port
and fails. It does not open the first person's mail, because it checks the
bridge token.

## Reproduce it

Checked on 26 December 2026 with the published 0.6.397 Linux download and two
user accounts in a container. The Mac app window was not tested. On a Mac, two
engines in one user account had the same port conflict.

1. As the first user, run `mxr web --session-json --no-open`. It prints a URL.
2. As the second user, run the same command.

The second command ends with exit code 1:

```text
Error: mxr web bridge exited before it became ready
Error: failed to bind 127.0.0.1:42829: Address already in use (os error 98)
```

## Until it is fixed

The second person sets a free port in their `config.toml`, then runs
`mxr restart`:

```toml
[bridge]
port = 42917
```

In the same test, the second user could then open the web app.

## Done when

- Both people can open the web app and the Mac app window without a settings
  change.
- Each person keeps the same address after a restart, because the browser saves
  settings for each address.
- Neither person's app can open the other person's mail.
