---
title: Use one hosted mailbox from your other devices
description: Pair each client with a private HTTPS host, approve its mail permissions, and open the same mailbox in the CLI, TUI, MCP, Raycast, web or desktop app.
---

One computer runs the daemon and owns its mail providers, database and search index. Other computers pair with it through private HTTPS and request host approval for the mail workflows they need. The host must stay awake, online and running mxr.

Default pairings support reading, search and portable attachment downloads. Add host-approved grants for sending, mail organization, AI features and device management. Browser sessions opened from `mxr web`, a host access key, or a paired-device approval inherit that registration's grants. Browser sessions opened with a host passkey or QR code are host owner sessions with full mail and access management. Host configuration, credentials, executable rules, process control, recovery administration, activity export and activity pruning stay on the host.

## Run the daemon and gateway on the host

Configure the host's mail account through the normal [quick start](/getting-started/quick-start/). Keep the daemon running in one terminal:

```sh
env -u MXR_DAEMON_ADDR mxr daemon --foreground
```

In a second terminal, preview the gateway address and then start it:

```sh
mxr serve --foreground --listen 127.0.0.1:18741 --dry-run --format json
mxr serve --foreground --listen 127.0.0.1:18741
```

The gateway binds only to loopback and uses this computer's local daemon. A saved remote selection does not change which daemon it serves. Keep both terminals open. Use the same mxr version on host and clients; the host daemon must report the same IPC protocol version as the client (`protocol_version` in `mxr status --format json`). Upgrade the host and clients together; old pairings retain read-only authority.

`mxr daemon` and `mxr restart` manage the current computer's local daemon even when a saved remote connection is selected. Run host lifecycle commands on the host computer.

## Forward private HTTPS to the gateway

Connect the host and clients to the same Tailscale network. With MagicDNS and HTTPS certificates enabled, run Tailscale Serve in another host terminal:

```sh
tailscale serve --https=8443 http://127.0.0.1:18741
```

Use the HTTPS origin printed by Serve, such as `https://mail-host.example-tailnet.ts.net:8443`. Choose an unused HTTPS port if the host already serves something else. Leave the foreground command running during use. Tailscale supplies the TLS certificate; mxr still requires each client to pair. See [Tailscale Serve's command reference](https://tailscale.com/docs/reference/tailscale-cli/serve/) for its HTTPS configuration and how to stop a specific forwarding rule.

Clients verify HTTPS certificates. The connection URL must be an HTTPS origin, with no username, password, path, query or fragment. Credentials are sent separately; redirects do not carry them to another origin.

## Pair each client with local host approval

On the client, preview the change:

```sh
mxr connect https://mail-host.example-tailnet.ts.net:8443 --name "My Mac" --dry-run --format json
```

Start pairing:

```sh
mxr connect https://mail-host.example-tailnet.ts.net:8443 --name "My Mac" --confirm --format json
```

The result includes a request ID and a full challenge. The connection is not selected yet. On the host, list requests and preview the matching request:

```sh
mxr serve pair list --format json
mxr serve pair approve REQUEST_ID --dry-run --format json
```

Compare the complete challenge on both computers. If they match, approve on the host terminal (or under `Pending approvals` in `Settings` → `Devices & passkeys` from a host owner browser or a browser with `remote_admin` and the requested grants):

```sh
mxr serve pair approve REQUEST_ID --confirm --format json
```

Repeat the client's confirmed `mxr connect` command to claim the registration and save the connection. It reports `selection_applied: true` after verifying the host identity, workspace and protocol. Repeating it again reuses that registration. Pair another client from its own installation; give it a distinct name so the host's list is useful.

A registration grants the supported reads across the host's mailbox accounts. Paired CLI and web clients use that grant. Paired MCP and agent clients must also satisfy the host's `[agent_surfaces.profiles.mcp]` or `[agent_surfaces.profiles.agent]` policy. Configure the matching profile on the host before connecting; use the same table name throughout the file, even if an error uses the `agents` alias. Restart the host daemon through its service manager, or `mxr restart` for a manually managed daemon, then reconnect. See [agent profiles](/reference/config/#agentsprofiles) for a narrow account allowlist. Pair only clients that should have the registration's access. Client kind is cooperative metadata: a registration holder that declares `cli` uses the registration's full grant.

A paired CLI lists the host's accounts with `mxr accounts`. Each row has the account's key, name, address and provider kinds, and its colour and tag when the host has one for it. Rows never include server settings or credentials. Add, test, reauthorize and remove accounts on the host.

Omitting `--confirm` previews without contacting the host or creating credentials. `--dry-run` and `--confirm` conflict. Unset `MXR_DAEMON_ADDR` before changing a saved connection; that environment variable temporarily overrides saved selection.

## Request host approval before sending

Preview the send grant on the client, then start the request:

```sh
mxr connect https://mail-host.example-tailnet.ts.net:8443 --allow-send --dry-run --format json
mxr connect https://mail-host.example-tailnet.ts.net:8443 --allow-send --confirm --format json
```

The result lists `mail_read` and `mail_send`. On the host, compare the full challenge and requested grants, then preview and approve the request as in the pairing steps. Repeat the client's confirmed command with `--allow-send` to claim it. An upgrade keeps the old read connection selected until the approved registration and workspace handshake are saved. It then retires that installation's old registration; other clients remain connected. A pending, refused or failed upgrade leaves the old selection intact.

`mail_send` authorizes draft, preview, portable attachment, calendar response, scheduled-send and reviewed send operations. It does not grant host configuration, credentials, filesystem access, process control, recovery administration or activity history. Paired MCP and agent clients additionally need their host profile's safety policy, `allow_send` and account allowlist to permit the operation. A permissive profile cannot add `mail_send` to a read-only registration.

## Approve mail organization and AI features

Request the grants your client needs, then compare and approve the full challenge on the host:

```sh
mxr connect https://mail-host.example-tailnet.ts.net:8443 \
  --allow-send --allow-triage --allow-ai --dry-run --format json
mxr connect https://mail-host.example-tailnet.ts.net:8443 \
  --allow-send --allow-triage --allow-ai --confirm --format json
```

| Client flag | Host-approved grant | Workflows |
| --- | --- | --- |
| None | `mail_read` | Read, search, modes, todos, received attachments, mailbox status, the activity list, analytics, Wrapped and the cadence watchlist |
| `--allow-send` | `mail_send` | Drafts, portable uploads, signatures, snippets, previews, sending, scheduled sending and outcome recovery |
| `--allow-triage` | `mail_triage` | Archive, labels, snooze, mode moves, todo changes, reviewed batches, sync, delivery scans, analytics rebuilds and cadence watch changes |
| `--allow-ai` | `mail_ai` | Summaries, writing help, mail questions and the assistant |
| Host only: `mxr serve clients grant` or `mxr serve key create --allow-admin` | `remote_admin` | List and revoke other devices and access keys, approve or deny pairings and browser sign-ins, remove passkeys, create access keys, add mail accounts and sign in to them again, change, test, repair, disable and remove accounts and their addresses, choose who answers in Ask, turn on, install, switch and run semantic indexing, and redact the activity log or pause and resume its recording |

The flags set the whole grant list. An approved request replaces this installation's registration, so a request with only `--allow-send` drops `mail_triage` and `mail_ai`. Pass every grant the client should keep, and check `capabilities` in the `--dry-run` output before you confirm.

When the host refuses an operation, the error names the operation. An error that says the connection lacks a host-approved grant also names the grant and the host command that adds it to this registration, for example `mxr serve clients grant CLIENT_ID --allow-triage --confirm`. An error that says the operation runs only on the host means no grant covers it. `mxr doctor` is an example. Run it on the host computer.

### Add a grant to an existing device

Preview, then confirm, on the host:

```sh
mxr serve clients grant CLIENT_ID --allow-triage --dry-run --format json
mxr serve clients grant CLIENT_ID --allow-triage --confirm --format json
```

`grant` adds grants and keeps the ones the registration has. Its browser sessions get the new grants on their next request. Combine `--allow-send`, `--allow-triage`, `--allow-ai` and `--allow-admin` as needed.

### Device and host management stays a host decision

`remote_admin` lets a paired phone or browser manage devices, pairings, passkeys and access keys. It also lets the device change the host's mail accounts, choose who answers in Ask, and run semantic indexing. A paired device can read semantic search status without it. No pairing request can ask for it, and no other grant includes it. Only the host adds it, with `mxr serve clients grant CLIENT_ID --allow-admin --confirm` or `mxr serve key create --allow-admin`. Give it only to a device you fully trust.

A device with `remote_admin` still cannot:

- create a key or approve a pairing with a grant that the device does not have itself;
- give `remote_admin` to anything;
- approve a browser sign-in unless it has `mail_read`, `mail_send`, `mail_triage` and `mail_ai`;
- revoke itself through device management (sign out on that device instead);
- read, poll, finish or cancel an account sign-in that another device started;
- add grants, register or rename passkeys, issue sign-in QR codes, or stop hosting through the device API;
- give a stored mail password or token to a new server. To change an account's server, port, username or security settings, enter the password again. A device cannot point an account at credentials that another account stores, and an account that is new to the host must sign in again before it uses a stored sign-in token.

A device without it gets `403` with the `remote_grant_required` code and the host command to run.

A client reads `remote_admin` only from IPC protocol 39. Over HTTP, a client names its protocol in the `x-mxr-protocol` request header. The host leaves `remote_admin` out of grant lists, readiness and pairing replies for a client that names an older protocol or sends no header. The grant stays on the host. The mxr CLI, iPhone app and web app send the header.

Host error text that reaches a device with `remote_admin` keeps its reason. The host replaces local file paths with `<host path>` and credential names with `<secret ref>`.

### Browser sessions follow the device that signed them in

A browser that signs in with an access key, or that a paired device approves, acts as that key or device. Its pages under **Access** need `remote_admin` on that key or device, and they have the same limits as the device API. Without `remote_admin`, every Access page returns `403` with the `remote_grant_required` code and the host command to run.

Such a browser can register or rename passkeys and issue sign-in QR codes only when its key or device has `remote_admin`, `mail_read`, `mail_send`, `mail_triage` and `mail_ai`. A passkey or QR sign-in belongs to the host owner. It stays after you revoke the key or device that created it, so remove passkeys you do not recognise under **Access**.

A browser that signs in with a passkey or a QR code is the host owner's browser. It manages access without a device grant.

`mxr status` and `mxr sync --status` work from a paired client. The host leaves out its process id, build id and recovery status, and it replaces sync error text with a generic message. Run `mxr status` on the host computer for those details.

`mxr --local-read <command>` works from a paired client. The host enforces the limit for that connection, whatever grants the pairing has. See [Local-read mode](/guides/for-agents/#local-read-mode).

The host records completed mail actions from paired clients in its local `mxr activity` log. Paired clients can list and count that log with `mail_read`. Redacting rows and pausing or resuming recording need `remote_admin`. The log always keeps a remote pause, resume or redaction, with the device that made it, and a paired device cannot redact those entries. Export and pruning stay on the host.

The grants are independent. AI access follows the host's configured models and privacy policy; it does not grant sending or mail changes. Applying writing help to a stored draft also needs `mail_send`. Assistant tools check the originating registration and its grants for every operation, including after a turn starts. Assistant history belongs to that paired installation: its browser sessions share the history, while local host conversations and other installations remain separate. Re-pairing creates a new registration and does not adopt the previous registration's conversations. Continue a remote conversation from its paired client; the host refuses to resume it with local tool privileges.

Model availability reflects the host. Remote status omits its endpoint addresses, environment-variable names and credential locations. Without `mail_ai`, the client reports AI as disabled. Configure models and keys on the host.

Use the same preview and confirmation flows as you do locally. For example, preview a mode move before committing it:

```sh
mxr reclassify MESSAGE_ID newsletters --dry-run --format json
mxr reclassify MESSAGE_ID newsletters --format json
```

## Save, preview and send a plain-text reply

Write the reply in your local `$EDITOR`, save it and review the exact saved revision:

```sh
mxr reply MESSAGE_ID --draft --attach ./report.pdf --format json
mxr send DRAFT_ID --dry-run --format json
```

The preview contains the draft, effective sender, attachment lengths and SHA-256 hashes, `expected_workspace`, `send_identity` and deterministic safety results. A preview writes no host draft, upload, safety audit or override token. `requires_save: true` means edited text or attachment declarations still need saving; preview the saved draft again before sending.

Send with the account, revision, operation ID and workspace from that review:

```sh
mxr send DRAFT_ID --account ACCOUNT_ID --expected-revision REVIEWED_REVISION \
  --operation-id ORIGINAL_OPERATION_ID \
  --expected-workspace '<OWNER_JSON_FROM_PREVIEW>' --format json
mxr send-outcome ORIGINAL_OPERATION_ID --account ACCOUNT_ID \
  --expected-workspace '<OWNER_JSON_FROM_PREVIEW>' --format json
```

Keep the original identity after a disconnect or host restart. An `accepted` outcome means the provider accepted the send; retrying that operation with the retained account returns the accepted result even after the draft was removed. `unknown` remains uncertain: query it and do not resend under a new operation ID. `not_accepted` requires a fresh review before a new attempt.

Outgoing attachment paths are read on the client and uploaded as bounded bytes. The host opens only managed resources. Reading, previewing and sending legacy drafts with host paths or inline path-backed assets are refused remotely, and remote draft lists omit them; recreate them with portable uploads. Received attachments download to the client:

```sh
mxr attachments download MESSAGE_ID --dir ./downloads --format json
```

In the TUI, open a message, press `r`, edit locally, review **Draft Ready**, and press `s` to confirm sending. Opening mail still does not implicitly mark it read remotely. MCP provides `mxr_prepare_reply`, `mxr_save_draft`, the draft attachment tools, `mxr_draft_preview`, `mxr_send_draft` and `mxr_send_outcome` for the same journey; see the [MCP reference](/reference/mcp/).

## Open the hosted web or desktop app

On the host, restart the foreground gateway with the exact HTTPS origin printed by Tailscale Serve:

```sh
mxr serve --foreground --listen 127.0.0.1:18741 \
  --public-origin https://mail-host.example-tailnet.ts.net:8443 --dry-run --format json
mxr serve --foreground --listen 127.0.0.1:18741 \
  --public-origin https://mail-host.example-tailnet.ts.net:8443
```

The proxy must preserve the original `Host` header. Requests from another browser origin are refused. Keep the TLS proxy private to your tailnet.

The proxy also needs to resolve the gateway's tailnet name. A Caddy instance in an LXC often resolves through the LAN gateway, which does not answer MagicDNS; the result is a 502 with `lookup <host>: no such host` while the gateway is healthy. Add `resolvers 100.100.100.100` to the upstream `transport http` block, or point the upstream at the tailnet IP and keep `tls_server_name` set to the Tailscale Serve name. Check the proxy's own resolver, not the host's.

Open the configured HTTPS origin in a browser to sign in with any of four methods:

- Passkey: select `Sign in with passkey` once you have added a passkey in `Settings` → `Devices & passkeys`.
- Another signed-in browser: select `Approve from another device` on the waiting browser and confirm the `XXXX-XXXX` code in `Settings` → `Devices & passkeys` (from a host owner browser or a browser with `remote_admin` and all four mail grants), or scan a two-minute QR code from `Show QR code`.
- Host access key: expand `Use an access key or CLI code` and paste a reusable key created on the host with `mxr serve key create`.
- Paired CLI code: run `mxr web` on a paired computer, open `/api/v1/remote/browser-launch`, and paste the two-minute 64-character single-use code:

```sh
mxr web
```

See [Sign in from any browser with a host access key](/guides/hosted-mailbox-service/#sign-in-from-any-browser-with-a-host-access-key) and [Sign in with passkeys, QR codes, or browser approval](/guides/hosted-mailbox-service/#sign-in-with-passkeys-qr-codes-or-browser-approval) for setup. Every browser sign-in issues a host-only, `HttpOnly` `__Host-mxr-session` cookie lasting up to thirty days. Neither `mxr web` codes nor QR tickets are sent in query strings.

Launch the [desktop app](/guides/desktop-app/) on the paired computer to use the same selected host. It exchanges its single-use code at the selected HTTPS origin automatically. External links still open in your normal browser.

Browser sessions follow the same mail grants and workspace checks as terminal clients. Inline images and received attachments travel as bounded bytes; compose attachments use portable uploads. Signing out in `Settings` → `Devices & passkeys` revokes the cookie session server-side immediately. Switching or revoking a paired installation denies browser sessions created from it, and deleting a passkey ends every browser session created by that passkey. Other independently paired clients keep their access.

## The CLI, TUI, MCP and Raycast use the saved connection

```sh
mxr connect --status --format json
mxr search "is:unread" --format json
mxr cat MESSAGE_ID --format json
mxr
mxr mcp serve
```

Each new client process uses the saved selection. The remote TUI opens the mailbox; search and the reader use the same host. The [Raycast extension](/guides/raycast/#use-a-remote-mxr-host) reads the same saved `client-connection.json`, verifies the remote host and workspace identity before serving mail, and enforces the same grants without running a local daemon on your Mac. Pass `--public-origin` to `mxr serve` if you also want Raycast's **Open in mxr** action to open the hosted web app. Connection status reports the selected target and pending deregistration count. It does not claim a live session: `session_state` is `not_inspected`.

The client never starts a local daemon as a fallback when the selected remote is unavailable. Restore host or network access and retry. If another process changes selection while a client is open, close and reopen that client before continuing. Keep private work with its original workspace.

A paired host waits up to 110 seconds for each request. When the host does not answer in time, the client gets the error code `remote_request_timeout` with a message that starts "The request timed out". The request can still finish on the host. Before you repeat a change, read the item again to see whether the change happened. For a send, inspect its operation instead:

```sh
mxr thread THREAD_ID --format json
mxr send-outcome ORIGINAL_OPERATION_ID --account ACCOUNT_ID \
  --expected-workspace '<OWNER_JSON_FROM_PREVIEW>' --format json
```

## A host paired with its own gateway reads its own socket

The host computer can keep a saved selection of its own gateway, for example so that `mxr web` can issue browser codes. Its CLI, TUI and MCP clients then use the host daemon's local socket instead of going out through HTTPS and back. The client uses the socket only when all of these are true:

- the saved registration recorded a host identity
- a daemon answers on the socket within 2 seconds
- that daemon reports the same IPC protocol as the client
- that daemon's archive has the saved workspace and recovery generation

In every other case the client uses the saved HTTPS connection, as before. The check never starts a local daemon. A restored copy of the archive on another computer has a new recovery generation, so it never matches. A client keeps the route that its first connection chose. `mxr web` always asks the paired gateway for browser codes.

On the host's own socket, the pairing's grants do not limit the client. Any process that can open the socket already has full access to that mailbox. `mxr --local-read` still applies, because the daemon enforces it on the socket connection too.

```sh
mxr connect --status --format json
mxr --local-read status --format json
```

## Recover a pending pairing without switching mailboxes

Inspect the current target and pending request first:

```sh
mxr connect --status --dry-run --format json
mxr connect --cancel-pairing --dry-run --format json
mxr connect --cancel-pairing --confirm --format json
```

`--cancel-pairing` retires only the unfinished request. It preserves the selected registration and retains cleanup intent if the host cannot acknowledge cancellation.

For an expired challenge, request a fresh one with the same intended grants:

```sh
mxr connect https://mail-host.example-tailnet.ts.net:8443 \
  --allow-send --allow-triage --allow-ai --restart-pairing --dry-run --format json
mxr connect https://mail-host.example-tailnet.ts.net:8443 \
  --allow-send --allow-triage --allow-ai --restart-pairing --confirm --format json
```

Compare and approve the new challenge on the host, then repeat the ordinary confirmed connection command with the same grants, **without** `--restart-pairing`, to claim it. Repeating the restart flag would retire that challenge and request another one. The previous selected mailbox stays selected until the new registration is approved, claimed and verified.

## Forget cleanup only when local retries should stop

Connection status reports `pending_deregistration_count` and `cleanup_retry_at` (Unix seconds). Failed cleanup attempts share a persisted delay across client processes, starting at thirty seconds and doubling up to one hour. Retiring another registration or pending pairing makes cleanup due again.

If an old host has been permanently removed or restored and can no longer acknowledge its former credentials, inspect the exact local intents before forgetting them:

```sh
mxr connect --forget-cleanup --dry-run --format json
mxr connect --forget-cleanup --confirm --format json
```

Forgetting preserves the selected connection and drops only the matching local retry intents captured by that invocation. It does not verify revocation on the old host. Revoke there separately if it is reachable. An invalid legacy pending request can first be retired with `--cancel-pairing`, then its cleanup intent can be forgotten; forgetting itself needs no network connection.

## Switch one client back to its local daemon

```sh
mxr connect --local --dry-run --format json
mxr connect --local --confirm --format json
mxr connect --status --format json
```

Switching retires only this installation's registration. Other independently paired clients continue using the host. Local selection takes effect even when the host is offline; the result reports pending deregistration, and the client retains enough information to retry it. Later client use or `mxr connect --status` retries pending cleanup when its persisted retry time is due. An unreachable host leaves the intent pending.

Switching does not copy the host's database to this computer or move drafts between workspaces. A local mailbox still needs its own local configuration. Cancelling an unfinished pairing with `--local --confirm` also retains cleanup until the host acknowledges it.

## Revoke access and recover a changed host

On the host:

```sh
mxr serve clients --format json
mxr serve clients revoke CLIENT_ID --dry-run --format json
mxr serve clients revoke CLIENT_ID --confirm --format json
```

The next operation on an already-open remote connection checks the current registration and rejects a revoked credential. Work admitted before revocation may finish. Revocation does not cancel previously accepted work.

Client credentials are stored in an owner-only local file using mxr's existing plaintext credential policy. Do not copy that file to make another client; pair the new installation independently. The host keeps verifiers rather than the client secrets. Logs and connection-status output omit native credentials. `mxr web` deliberately prints a short-lived browser code for the connection form; treat that code as private until it is consumed or expires.

A restored host workspace invalidates prior registrations. A changed host, workspace or protocol fails verification before a new saved selection is applied. Preserve the old client state and private work while investigating; switch away explicitly and pair again when the intended host is ready. See [pairing authority](/guides/pairing-authority/) and [backup recovery](/guides/backup-recovery/).

## Deliver instant APNs push alerts to iPhone

The remote gateway also serves `POST /api/v1/remote/push/register`, `DELETE /api/v1/remote/push/register`, and `GET`/`POST /api/v1/remote/push/preferences` for paired native iOS clients using their bearer token (defaulting new and legacy devices to people, to-dos, and important mail). Configure `MXR_APNS_KEY_PATH`, `MXR_APNS_KEY_ID`, `MXR_APNS_TEAM_ID`, and `MXR_APNS_DEVICES_PATH` (plus optional `MXR_APNS_TOPIC`) on the gateway host. When `MXR_APNS_DEVICES_PATH` is unset, the gateway stores `remote-push-devices.json` beside the daemon socket. Set the same `MXR_APNS_DEVICES_PATH` for the gateway and when inspecting active registrations:

```bash
jq 'length' "$MXR_APNS_DEVICES_PATH"
```

What you get: the count of registered iOS device tokens stored on disk. See the [iOS app guide](/guides/ios-app/) for the full setup and event-to-deep-link mapping.
