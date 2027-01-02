---
title: Keep a private mailbox host running
description: Preview and install an owned Tailscale HTTPS service, inspect connected clients, and stop hosting or the whole daemon.
---

Set up mail on the host first, and sign the host in to Tailscale. Use a computer that can stay awake and online. Update the host and the other devices in any order.

## Set up sharing

```sh
mxr serve setup
```

mxr reads the host's name from Tailscale and takes the first free HTTPS port of 443, 8443, 10443 and 18443. It listens locally on the first free port from 18741 to 18760. It shows the address and asks before it changes anything. If you already set it up, the same command checks the service and repairs it.

To choose the address or the local port yourself, or to see every path and the service file, use the options:

```sh
mxr serve setup --public-origin https://mail-host.example.ts.net:8443 \
  --listen 127.0.0.1:18750 --dry-run --format json
```

The address must use HTTPS and this computer's Tailscale DNS name. mxr checks the local daemon, recovery state, Tailscale sign-in, existing Serve mappings and the user service manager. It refuses to replace another service's mapping.

On Linux, the service needs a user systemd manager and user lingering. If lingering is off, mxr prints the one administrator command that turns it on. On macOS, the service starts when the user logs in, not before. mxr does not run the daemon as root and does not change tailnet policies.

Setup records its progress before changing the service or proxy. It waits for the authenticated gateway before publishing the HTTPS mapping, then checks HTTPS health and rejection of anonymous IPC. To add devices, see [Use one hosted mailbox from your other devices](/guides/remote-mailbox/).

## Serve a custom HTTPS origin behind your own proxy

`serve setup` publishes through Tailscale Serve and requires the node's
Tailscale DNS name. If the mailbox answers on a domain you already terminate
with Caddy, nginx or another reverse proxy, run the gateway in the foreground
and supervise it with your own service unit:

```sh
mxr serve --foreground \
  --listen 127.0.0.1:18741 \
  --public-origin https://mail.example.com
```

`mxr serve`, `mxr serve link`, `mxr serve approve` and `mxr serve devices` work
with this gateway too, and use the origin that you gave it.

Foreground mode writes no `hosting.json` and installs no supervisor. Do not
also run `serve setup` for the same host; it owns a Tailscale Serve mapping and
would refuse a non-tailnet origin.

- Proxy the whole origin to `127.0.0.1:18741` and preserve the incoming `Host`
  header exactly. The gateway rejects any other host, and `X-Forwarded-*`
  headers never establish browser trust.
- Native requests must not send `Origin`. Browser POSTs and WebSocket upgrades
  must send exactly the configured origin.
- Release binaries built with `web-ui` embed the SPA, so one proxy can serve
  `/` and `/api/*`. If you serve a separately built SPA from a static root,
  proxy `/api/*` and leave `/` on that root.
- The session cookie is `__Host-mxr-session`: `Secure`, `HttpOnly`,
  `SameSite=Strict`, `Path=/`, and no `Domain`. It is host-only to the
  configured origin and lasts at most thirty days. The proxy must not rewrite
  those attributes, and the origin needs a valid certificate.

## Sign in from any browser with a host access key

For your own phone or browser, use `mxr serve link`: there is nothing to type or store. Create an access key for a browser that you cannot reach with a link, or to limit what a browser can do:

```sh
mxr serve key create --name "Shared desk" --read-only
```

mxr shows the key once. Save it, for example in a password manager. Open your server's HTTPS URL in any browser, paste the key into the sign-in form, and select Connect. The browser keeps a 30-day `HttpOnly` session cookie. Pass `--read-only`, `--no-send`, `--no-triage`, or `--no-ai` to limit what a key can do. Pass `--allow-admin` only for a device you fully trust: it lets the key manage devices, pairings, passkeys, access keys and mail accounts, choose who answers in Ask, run semantic indexing, and redact or pause the activity log. A browser signed in with a key needs this grant to use the **Access** pages. Keys never include it by default. See [Browser sessions follow the device that signed them in](/guides/remote-mailbox/#browser-sessions-follow-the-device-that-signed-them-in).

List or revoke keys from the host:

```sh
mxr serve key list
mxr serve key revoke "Shared desk"
```

Revoking a key ends every browser session created from it within a few seconds.

## Sign in with passkeys, QR codes, or browser approval

Once you sign in to the hosted web app with a host owner session (passkey or QR code) or with a host access key or paired device that has `remote_admin` (`--allow-admin`) and all four mail grants, open `Settings` → `Devices & passkeys` (`/settings/devices`) to set up passwordless sign-in for your browsers and phones:

1. Select `Add passkey` to register Touch ID, Face ID, 1Password, or a hardware security key. Passkeys bind to the configured `--public-origin` domain (`rp_id`) and create a discoverable credential. Deleting a passkey immediately ends every browser session it created.
2. Select `Show QR code` to mint a single-use two-minute sign-in link (`https://<origin>/#mxr-ticket=<hex>`). The ticket stays in the URL fragment so it never reaches reverse-proxy logs or `Referer` headers. Point your phone camera at the code and select `Continue to mxr`.
3. On a new browser without a passkey, open the gateway's HTTPS URL and select `Approve from another device`. Compare the `XXXX-XXXX` code (valid for five minutes) with the request shown under `Pending approvals` in `Settings` → `Devices & passkeys`, then select `Approve` or `Reject`.
4. Under `Pending approvals`, you can also compare the challenge and `Approve` or `Reject` pending `mxr connect` CLI pairings, or revoke paired CLI clients under `Paired CLI and app devices`.
5. Select `Sign out` under `This browser session` to revoke the current `__Host-mxr-session` cookie server-side and clear cached mail and browser storage (`Clear-Site-Data`).

Check that the gateway advertises passkey support for your configured domain:

```sh
curl -fsS https://mail.example.com/api/v1/remote/auth/status
```

Expected response shape:

```json
{"has_passkeys":true,"passkeys_supported":true,"rp_id":"mail.example.com"}
```

Passkeys require a domain name on `--public-origin`. An HTTPS IP-literal origin returns `passkeys_supported: false` and keeps QR sign-in, in-browser approval, host access keys, and `mxr web` codes available. Management endpoints under `/api/v1/remote/access/*` require a signed-in browser cookie and same-origin `Origin`; access-key and paired-device browser sessions also need `remote_admin` (plus all four mail grants to register or rename passkeys, issue QR codes, or approve browser sign-ins). Native Bearer tokens use the scoped device API and cannot register passkeys or issue QR codes. See [Browser sessions follow the device that signed them in](/guides/remote-mailbox/#browser-sessions-follow-the-device-that-signed-them-in).

## Restart the host after an upgrade

A package upgrade replaces the `mxr` binary. The daemon and gateway that are already running keep the old build until they restart. After you upgrade the host, restart both through the service manager that runs them.

For hosting installed with `serve setup`, stop and start the recorded service:

```sh
mxr serve stop
mxr serve start
```

For a daemon and gateway under your own service units, restart each unit. On macOS with launchd, use the labels from your LaunchAgent files:

```sh
launchctl kickstart -k gui/$(id -u)/<daemon-label>
launchctl kickstart -k gui/$(id -u)/<gateway-label>
```

On Linux, run `systemctl --user restart <unit>` for each unit. launchd waits for the job's `ThrottleInterval` before it starts a job again, so the gateway can take a few seconds to come back.

If you do not restart the daemon, the next `mxr` command can do it. When a systemd user unit or a launchd job runs the daemon from the same binary as `mxr` on an older build, `mxr` restarts the unit through its service manager and waits for the new daemon. When the service runs a different binary, `mxr` keeps the daemon if its IPC protocol matches and reports an error if it does not. A systemd system unit needs root, so `mxr` prints the `sudo systemctl restart` command for it. `mxr` never starts a second daemon beside one that a service manager runs, and it does not restart the gateway.

Check the version that the host daemon runs, not only the binary on the PATH:

```sh
MXR_DAEMON_ADDR="unix://$HOME/Library/Application Support/mxr/mxr.sock" \
  mxr status --format json
```

`daemon_version` must match `mxr --version`. The socket path above is the macOS default. `MXR_DAEMON_ADDR` reaches the local daemon even when this computer has a saved remote connection selected.

## See, limit and remove devices

```sh
mxr serve devices
mxr serve devices remove "Old laptop"
mxr serve devices grant "My Mac" --allow-triage
```

The list has every computer, app, signed-in browser, passkey and access key that can use the mail. `remove` and `grant` accept a name or an id, show the effect, and ask. In a script, add `--dry-run` or `--confirm` and `--format json`; `mxr serve clients` and `clients revoke` still work.

`mxr serve devices --format json` returns only registrations. `mxr serve status --format json` adds `browser_sessions` and `presence`. A registration lasts until it expires or you remove it. Presence is a lease for one daemon run: it has each session's surface, last-seen time, lease expiry and active flag. A closed tab or an expired lease does not remove a device. A new daemon run clears presence, and clients authenticate and refresh again.

## Stop remote access while local sync continues

```sh
mxr serve stop
```

mxr says what stops and asks first. `--dry-run --format json` reports registered clients, leased sessions, accepted remote operations and scheduled sends. Execution persists stopped hosting intent, closes admission, emits a stopping notice and gives accepted remote requests a bounded drain window. It stops the owned user service and removes only its recorded HTTPS mapping. The local daemon can continue sync and scheduled work.

Resume recorded hosting explicitly:

```sh
mxr serve start
```

## Stop the provider owner before moving its workspace

```sh
mxr serve stop --all
```

`mxr daemon stop --confirm` also stops the full hosted profile. A full stop persists disabled daemon intent. Client commands cannot reverse it through autostart; use `mxr serve start` to resume hosting, or `mxr daemon` to start only the local owner.

Follow the [backup and recovery guide](/guides/backup-recovery/) after stopping the source. Restore into an empty destination profile, provision credentials there, inspect its paused recovery state, confirm that the source owner remains stopped, and activate the destination explicitly. Re-pair clients and register passkeys again; portable backups exclude remote clients, host access keys, passkeys, approval requests, QR tickets, and browser sessions. Hosting setup does not copy a mailbox or transfer ownership.

## Retry incomplete setup without replacing other services

```sh
mxr serve status --format json
tailscale serve status --json
```

To move to another address or port, run `mxr serve stop`, then `mxr serve setup --public-origin https://NAME:PORT`. Your mail and the device list stay. Each device that used the old address connects again, and passkeys work only while the host name stays the same.

After an update that moves the mxr program, run `mxr serve start`. It points the background service at the program you run.

A failed setup retains its reconciliation record at the profile's `hosting.json`. Repeat the same setup command after fixing the reported prerequisite. If a service file, HTTPS target, workspace or recovery generation changed, inspect that change before retrying. The supervisor checks recorded workspace identity before starting provider work and refuses a replaced or paused restored workspace.

If cleanup fails during stop, hosting intent remains disabled. The command attempts service stop before removing the mapping and reports any remaining cleanup. Check the reported service and proxy state before treating either as stopped. mxr never calls `tailscale serve reset` and never enables Funnel.
