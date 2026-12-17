# The iPhone app cannot reach some account and settings features the web app has

**Status:** partly fixed · **Found:** iPhone settings parity work on `t3/mxr-ios-parity-settings`

The iPhone app now has Accounts, Add account, account details and these
settings pages: Compose and signatures, Snippets, Language model, Voice, Sound,
Marginalia, and Devices and access keys. The items below are still missing on
the phone. The server does not offer a way for the phone to do them, so the
phone shows an explanation and, where it helps, a link to the web app.

## Devices, passkeys and device approvals

**Status:** fixed on `t3/mxr-ios-r2-remote`. A new `remote_admin` capability,
granted only on the host, opens `/api/v1/remote/admin/*` to a phone key. The
phone lists devices and access keys, approves or denies pairings and browser
sign-ins, removes passkeys, creates keys and revokes other devices and keys.
The daemon checks every request: a device cannot grant `remote_admin`, cannot
give a key or pairing access it does not hold, cannot approve a browser
sign-in without all four mail grants, and cannot revoke itself there.
Registering or renaming passkeys and issuing sign-in QR codes stay in the
browser and on the host.

The original finding:

The web app lists signed-in browsers and phones, revokes them, manages passkeys
and approves new devices through `/api/v1/remote/access/*`. Those routes accept
only a browser session cookie. The phone signs in with a native bearer token, so
the server refuses them.

- Server path checked: `crates/web/src/remote_browser.rs` (`authorize`, which
  treats `/api/v1/remote/access/` as cookie-only, and `native_bearer_router`).
- The phone shows this phone's own details, a link to `/settings/devices` in
  the web app when the server hosts it, and the CLI commands to copy.

## Access keys (list, create, revoke)

**Status:** fixed on `t3/mxr-ios-r2-remote` with the same `remote_admin`
capability. The secret shows once on the phone.

The original finding:

Access keys exist only as local admin requests: `RemoteRequest::Clients`,
`AccessKeys`, `CreateAccessKey` and `RevokeClient`. `is_local_admin` marks them
as local only, and no HTTP route serves them.

- Server path checked: `crates/protocol/src/remote.rs` (`is_local_admin`),
  `crates/cli/src/commands/serve.rs` (`mxr serve clients`, `mxr serve key`).
- The phone lists the `mxr serve` commands with a copy button.

## Adding or signing in again to a Gmail account

Gmail sign-in uses the loopback redirect flow. Google sends the browser back to
`http://127.0.0.1:<port>` on the computer that runs mxr. A phone, and Safari on
the phone, cannot reach that address. The device-code flow is not an option:
Google rejects it for mxr's Desktop OAuth client with `invalid_client`.

- Server path checked: `crates/daemon/src/handler/auth_sessions.rs`
  (`start_gmail_auth_session`, flow choice), `crates/provider-gmail/src/auth.rs`
  (`AuthFlow`).
- The phone says to add or sign in to Gmail on the computer. Outlook and
  Microsoft 365 use the device-code flow and work on the phone. IMAP, iCloud
  and Fastmail use a password form and work on the phone.

## Sound previews

**Status:** fixed in c888b894c

Settings > Sound on the phone now plays each tone, and the All done tone,
before you pick it. The phone makes the tones with the same partials as the
web app (`apps/web/src/features/sound/voices.ts`), at the saved volume. The
tones use the ambient audio category, so the silent switch mutes them.

## Not applicable on the phone

- Keyboard (`/settings/keybindings`): the web key map has no meaning on a touch
  screen.
- Bridge token (`/settings/token`): it is for browser tools on the computer.
- Appearance, Reader and Notifications already exist as phone settings on this
  device.
