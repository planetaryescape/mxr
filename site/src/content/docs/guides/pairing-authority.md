---
title: Inspect and revoke local pairing authority
description: Preview local pairing approvals and revoke registered credentials on the daemon host.
---

This page describes the JSON commands for scripts. To add a computer yourself, use `mxr connect` and `mxr serve approve`. To add a phone or browser, use `mxr serve link`. To remove a device, use `mxr serve devices remove`. See [Use one hosted mailbox from your other devices](/guides/remote-mailbox/).

If the local daemon is stopped, run it in a separate terminal:

```sh
env -u MXR_DAEMON_ADDR mxr daemon --foreground
```

Then inspect its pairing authority from your working terminal:

```sh
mxr serve status --format json
mxr serve pair list --format json
mxr serve devices --format json
```

Inspect the current computer's pairing authority through its local Unix socket. These commands ignore `MXR_DAEMON_ADDR` and do not start or restart a daemon. Before the first pairing request, `host_id` is `null`; inspecting status or a list does not create authority.

`hosting_available` reports whether the installed build supports serving remote clients. It does not report whether a foreground gateway is running or reachable.

Pairing and revocation authority first shipped in version 0.6.94. The [remote mailbox guide](/guides/remote-mailbox/) adds a foreground gateway and saved client connections for reading, mail workflows, browser sessions and explicitly approved replies. Use `mxr serve --foreground` to run the gateway; bare `mxr serve` shows the hosting status and does not start it.

## Approval previews the exact request

```sh
mxr serve pair approve REQUEST_ID --dry-run --format json
mxr serve pair approve REQUEST_ID --confirm --format json
```

Compare the `challenge` with the code on the requesting client before confirming. `mxr connect ADDRESS` shows the first 12 characters at a terminal; with `--format json` it prints the full challenge. The preview includes the request ID, display name, requested `capabilities`, expiry, approval state and failed-attempt count. Default requests contain `mail_read`. Add `--allow-send` for `mail_send` (drafts, portable uploads, previews and sending), `--allow-triage` for `mail_triage` (mail organization, modes, todos and sync), or `--allow-ai` for `mail_ai` (summaries, writing help and the assistant). Combine flags when a client needs several grants. The flags set the full list: an approved request replaces the client's previous grants, so include every grant it should keep. Review both the challenge and grants before approving; an existing read-only registration cannot upgrade itself. A pairing request cannot ask for `remote_admin` (device, account and host management). Add it on the host with `mxr serve devices grant CLIENT_ID --allow-admin --confirm`.

Omitting `--confirm` also previews. `--dry-run` and `--confirm` are mutually exclusive. A request expires after ten minutes; up to sixteen pending requests may exist, and five failed possession proofs lock a request. Clients create requests with `mxr connect ADDRESS`, or `mxr connect ADDRESS --confirm --format json` in a script. Approval runs over the host's local Unix socket, either from `mxr serve pair approve` on the host or from `Settings` → `Devices & passkeys` in a host owner browser or a browser with `remote_admin` and the requested grants whose gateway reaches that local socket.

Approval alone creates no registration. Claiming proves possession of the two distinct client-generated secrets, then atomically creates one registration. Retrying a successful claim returns the same active registration, including after the original response was lost. A revoked or expired registration cannot be recovered by replaying that claim.

## Revocation commits before it acknowledges

```sh
mxr serve devices remove CLIENT_ID --dry-run --format json
mxr serve devices remove CLIENT_ID --confirm --format json
mxr serve devices --format json
```

Preview the exact client ID before confirming. The committed result includes `revoked_at`. Revocation removes mail authority and clears its verifier and display name; it does not cancel accepted mail work. Repeating revocation is safe.

## A host grant adds to an existing registration

```sh
mxr serve devices grant CLIENT_ID --allow-admin --dry-run --format json
mxr serve devices grant CLIENT_ID --allow-admin --confirm --format json
```

`grant` keeps the registration's current grants and adds the ones you name: `--allow-send`, `--allow-triage`, `--allow-ai` or `--allow-admin`. It runs only on the host's local socket. A revoked or expired registration cannot get new grants.

Mail credentials last ninety days. A separate cleanup credential can only revoke its own registration. Its verifier remains after expiry and revocation so an offline client can retry cleanup when a response was lost. Cleanup credentials never authorize mail access. Browser sessions created from `mxr web`, a host access key (`mxr serve key create`), or a paired-device browser approval are children of that registration: a `mxr web` code expires after two minutes, its secure `HttpOnly` cookie lasts at most thirty days and cannot issue another child, and every browser request checks the parent registration and inherits its grants, expiring or stopping when you revoke that parent. Browser sessions created from a WebAuthn passkey or a two-minute QR ticket belong to the host owner with full mail and access authority; deleting a passkey revokes all sessions it issued, and signing out revokes the active cookie session on the host immediately.

## Restart preserves authority and portable restore clears it

A daemon restart preserves its host identity, pending approvals until their expiry, passkeys, and unexpired registrations. A portable backup excludes host authority, pending pairings, registration verifiers, host access keys, browser codes, browser session verifiers, passkeys, passkey sessions, browser approval requests, and QR sign-in tickets. Restore clears all remote authority tables and rotates the workspace recovery generation while keeping the existing paused-owner recovery protections. Pair clients and register passkeys again after restore.

Connection-status JSON, logs and activity records omit native client secrets and verifiers. `mxr web` prints a private, short-lived browser code for the connection form. The server stores only SHA-256 verifiers. The host daemon and clients must use the same IPC protocol; upgrade the binaries together. Remote transports reject incompatible protocols without restarting the foreign host.

See the [CLI reference](/reference/cli/serve/) for command arguments and the [backup and recovery guide](/guides/backup-recovery/) for restored workspace activation.
