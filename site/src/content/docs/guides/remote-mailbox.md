---
title: Use one hosted mailbox from your other devices
description: Pair each client with a private HTTPS host, approve its mail permissions, and open the same mailbox in the CLI, TUI, MCP, Raycast, web or desktop app.
---

One computer, the host, keeps your mail. Your other computers, phones and browsers use that mail through a private HTTPS address on your Tailscale network. The host must stay awake, online and running mxr.

## Share the mail on the host

First set up mail on the host with the [quick start](/getting-started/quick-start/), and sign the host in to [Tailscale](https://tailscale.com/download). Then run this on the host:

```sh
mxr serve setup
```

mxr finds the host's Tailscale name and a free port, shows the address, and asks before it changes anything. When you agree, it starts a background service, opens the address and checks that it answers. Then it prints the commands for your other devices.

mxr stops with the exact fix when something is missing: Tailscale is not installed or not signed in, HTTPS certificates are off, or Linux stops background programs at logout. See [Keep a private mailbox host running](/guides/hosted-mailbox-service/) for your own domain, your own proxy, upgrades and moving the host.

Run `mxr serve` at any time to see the address, what waits for approval and which devices can use the mail.

## Add another computer

Install the same mxr version on the other computer. Then run this on it, with the address that the host shows:

```sh
mxr connect mail-host.example-tailnet.ts.net
```

Choose full mail access or read only. mxr shows a check code and waits. On the host, run:

```sh
mxr serve approve
```

Compare the two check codes. Approve only if they are the same. The other computer finishes by itself, and `mxr` opens the shared mail.

A mistyped address sends nothing: mxr checks that an mxr host answers before it asks. Ctrl-C stops the wait but keeps the request open for the rest of its ten minutes. Run `mxr connect` again to continue, or `mxr connect --cancel-pairing` to drop the request. Until the host approves, mail commands on a computer with no saved host use that computer's own mail and say so.

You can also approve in the web app, under **Pending approvals** in **Settings** → **Devices & passkeys**.

## Add a phone or a browser

On the host, run:

```sh
mxr serve link
```

Scan the code with the phone, or open the link in a browser on another device. The device must be on your Tailscale network. The link works once, for two minutes, and signs in a host owner session: full mail access and device management for up to 30 days. Do not share it.

After you sign in, add a passkey in **Settings** → **Devices & passkeys**. Next time, that device signs in with the passkey.

## See and remove devices

```sh
mxr serve devices
mxr serve devices remove "Old phone"
```

The list has every computer, app, signed-in browser, passkey and access key that can use the mail. `remove` accepts a name or an id, says what will happen, and asks. Access ends within a few seconds. Removing a passkey also signs out the browsers that signed in with it. A lost phone that first signed in with a link and then added a passkey needs two removals: its browser and its passkey.

## Use mxr from a script

At a terminal, `mxr serve` and `mxr connect` print plain text and ask before they change anything. In a script, they print JSON and never ask. Without `--confirm` they change nothing, except `mxr serve link` and `mxr serve key create`: these print a new credential at once.

```sh
mxr serve setup --dry-run --format json
mxr serve setup --confirm --format json
mxr connect mail-host.example-tailnet.ts.net --name "My Mac" --confirm --format json
mxr serve approve --format json
mxr serve approve CHECK_CODE --confirm --format json
```

Update the host and the other devices in any order. A computer with a newer mxr adapts to an older host. Apps built with an mxr SDK can differ: see [Update the host before a remote SDK app](/guides/sdks/#update-the-host-before-a-remote-sdk-app).

The first `connect` returns a `request_id` and the full `challenge`. Repeat the same command after approval to save the connection; it then reports `selection_applied: true`. With `--confirm`, `approve` accepts the check code or the request id, and refuses a name, because any device can choose any name.

Clients verify HTTPS certificates. The address must have no username, password, path, query or fragment. mxr sends credentials separately, and redirects do not carry them to another address.

`mxr daemon` and `mxr restart` manage the current computer's own daemon, even when it uses another host's mail. Run them on the host to manage the host.

## What a connected computer can do

A registration grants the supported reads across the host's mailbox accounts. Paired CLI and web clients use that grant. Paired MCP and agent clients must also satisfy the host's `[agent_surfaces.profiles.mcp]` or `[agent_surfaces.profiles.agent]` policy. Configure the matching profile on the host before connecting; use the same table name throughout the file, even if an error uses the `agents` alias. Restart the host daemon through its service manager, or `mxr restart` for a manually managed daemon, then reconnect. See [agent profiles](/reference/config/#agentsprofiles) for a narrow account allowlist. Pair only clients that should have the registration's access. Client kind is cooperative metadata: a registration holder that declares `cli` uses the registration's full grant.

A paired CLI lists the host's accounts with `mxr accounts`. Each row has the account's key, name, address and provider kinds, and its colour and tag when the host has one for it. Rows never include server settings or credentials. Add, test, reauthorize and remove accounts on the host.

`--dry-run` and `--confirm` conflict. Unset `MXR_DAEMON_ADDR` before changing a saved connection; that environment variable temporarily overrides saved selection.

## Change the access that a computer asks for

A computer that you connect with "Read only" can ask for more. Run `mxr connect` again with the flags it needs, then approve on the host:

```sh
mxr connect mail-host.example-tailnet.ts.net --allow-send --allow-triage --allow-ai
```

An upgrade keeps the old read connection selected until the approved registration and workspace handshake are saved. It then retires that installation's old registration; other clients remain connected. A pending, refused or failed upgrade leaves the old selection intact.

`mail_send` authorizes draft, preview, portable attachment, calendar response, scheduled-send and reviewed send operations. It does not grant host configuration, credentials, filesystem access, process control, recovery administration or activity history. Paired MCP and agent clients additionally need their host profile's safety policy, `allow_send` and account allowlist to permit the operation. A permissive profile cannot add `mail_send` to a read-only registration.

## Each flag maps to one grant

| Client flag | Host-approved grant | Workflows |
| --- | --- | --- |
| None | `mail_read` | Read, search, modes, todos, received attachments, mailbox status, the activity list, analytics, Wrapped and the cadence watchlist |
| `--allow-send` | `mail_send` | Drafts, portable uploads, signatures, snippets, previews, sending, scheduled sending and outcome recovery |
| `--allow-triage` | `mail_triage` | Archive, labels, snooze, mode moves, todo changes, reviewed batches, sync, delivery scans, analytics rebuilds and cadence watch changes |
| `--allow-ai` | `mail_ai` | Summaries, writing help, mail questions and the assistant |
| Host only: `mxr serve devices grant` or `mxr serve key create --allow-admin` | `remote_admin` | List and revoke other devices and access keys, approve or deny pairings and browser sign-ins, remove passkeys, create access keys, add mail accounts and sign in to them again, change, test, repair, disable and remove accounts and their addresses, choose who answers in Ask, turn on, install, switch and run semantic indexing, and redact the activity log or pause and resume its recording |

The flags set the whole grant list. An approved request replaces this installation's registration, so a request with only `--allow-send` drops `mail_triage` and `mail_ai`. Pass every grant the client should keep, and check `capabilities` in the `--dry-run` output before you confirm.

When the host refuses an operation, the error names the operation. An error that says the connection lacks a host-approved grant also names the grant and the host command that adds it to this registration, for example `mxr serve devices grant CLIENT_ID --allow-triage --confirm`. An error that says the operation runs only on the host means no grant covers it. `mxr doctor` is an example. Run it on the host computer.

### Add a grant to an existing device

On the host, name the device and the grant. mxr shows the access before and after, then asks:

```sh
mxr serve devices grant "My Mac" --allow-triage
```

`grant` adds grants and keeps the ones the registration has. Its browser sessions get the new grants on their next request. Combine `--allow-send`, `--allow-triage`, `--allow-ai` and `--allow-admin` as needed.

### Device and host management stays a host decision

`remote_admin` lets a paired phone or browser manage devices, pairings, passkeys and access keys. It also lets the device change the host's mail accounts, choose who answers in Ask, and run semantic indexing. A paired device can read semantic search status without it. No pairing request can ask for it, and no other grant includes it. Only the host adds it, with `mxr serve devices grant CLIENT_ID --allow-admin --confirm` or `mxr serve key create --allow-admin`. Give it only to a device you fully trust.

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

## Open the web or desktop app

Open the host's address in a browser, or run `mxr web` on a connected computer. If you run the gateway yourself, start it with `--public-origin`; see [your own proxy](/guides/hosted-mailbox-service/#serve-a-custom-https-origin-behind-your-own-proxy).

The proxy must preserve the original `Host` header. Requests from another browser origin are refused. Keep the TLS proxy private to your tailnet.

The proxy also needs to resolve the gateway's tailnet name. A Caddy instance in an LXC often resolves through the LAN gateway, which does not answer MagicDNS; the result is a 502 with `lookup <host>: no such host` while the gateway is healthy. Add `resolvers 100.100.100.100` to the upstream `transport http` block, or point the upstream at the tailnet IP and keep `tls_server_name` set to the Tailscale Serve name. Check the proxy's own resolver, not the host's.

You can sign in to the address in any of these ways:

- Passkey: select `Sign in with passkey` once you have added a passkey in `Settings` → `Devices & passkeys`.
- Another signed-in browser: select `Approve from another device` on the waiting browser and confirm the `XXXX-XXXX` code in `Settings` → `Devices & passkeys` (from a host owner browser or a browser with `remote_admin` and all four mail grants), or run `mxr serve approve` on the host.
- Sign-in link: run `mxr serve link` on the host, or select `Show QR code` in a signed-in browser.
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
mxr connect --status
mxr search "is:unread" --format json
mxr cat MESSAGE_ID --format json
mxr
mxr mcp serve
```

Each new client process uses the saved selection. The remote TUI opens the mailbox; search and the reader use the same host. The [Raycast extension](/guides/raycast/#use-a-remote-mxr-host) reads the same saved `client-connection.json`, verifies the remote host and workspace identity before serving mail, and enforces the same grants without running a local daemon on your Mac. A gateway that you run yourself needs `--public-origin` if you also want Raycast's **Open in mxr** action to open the hosted web app. `mxr connect --status` names the saved host and tests the connection. In JSON, `session_state` is one of:

| `session_state` | Meaning |
| --- | --- |
| `connected` | The host accepts this computer |
| `access_ended` | The host no longer accepts this computer: it was removed there, or its access ran out. Run `mxr connect` with the host's address to ask again |
| `host_not_ready` | The gateway answers, but the host's daemon does not. Run `mxr serve status` on the host |
| `unreachable` | Nothing answers at the address. The host can be off or asleep, or this computer can be offline |
| `failed` | The host answers, but its identity or version does not match the saved connection |
| `not_inspected` | `--dry-run`, `MXR_DAEMON_ADDR`, or no saved host |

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

At a terminal, a request that expires or that the host declines closes by itself. Run `mxr connect` with the address to ask again. A script keeps the old request: add `--restart-pairing` once to replace it, then repeat the command without it to finish. The mailbox in use stays until the new request is approved and checked.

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
mxr connect --local
```

Switching retires only this installation's registration. Other independently paired clients continue using the host. Local selection takes effect even when the host is offline; the result reports pending deregistration, and the client retains enough information to retry it. Later client use or `mxr connect --status` retries pending cleanup when its persisted retry time is due. An unreachable host leaves the intent pending.

Switching does not copy the host's database to this computer or move drafts between workspaces. A local mailbox still needs its own local configuration. Cancelling an unfinished pairing with `--local --confirm` also retains cleanup until the host acknowledges it.

## Revoke access and recover a changed host

On the host:

```sh
mxr serve devices
mxr serve devices remove "My Mac"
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
