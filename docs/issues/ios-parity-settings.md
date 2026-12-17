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

**Status:** fixed on `t3/mxr-ios-r2-gmail`

The phone now adds Gmail accounts and signs in to them again. The phone
listens on `http://127.0.0.1:<port>` itself, on a port the system gives it.
It starts the session with `redirect_port`. The daemon makes the Google
authorization URL with that redirect, a random `state` and a PKCE S256
challenge, and keeps the verifier and the client secret. The phone opens the
URL in `ASWebAuthenticationSession`. Google sends the browser back to the
phone's own listener. The phone checks `state`, then posts `code` and `state`
to `POST /api/v1/platform/auth/sessions/{id}/complete` in `authorization`.
The daemon checks the session owner, single use, the 10 minute expiry and
`state`, then exchanges the code with the verifier.

- Google rule: loopback redirects (`http://127.0.0.1:<any port>`) are allowed
  for the Desktop app client type that mxr uses. Google deprecates them only
  for the iOS, Android and Chrome app client types.
  `https://developers.google.com/identity/protocols/oauth2/native-app`
- Server paths: `crates/daemon/src/handler/auth_sessions.rs`
  (`start_gmail_code_session`, `submit_code`),
  `crates/provider-gmail/src/auth/loopback.rs`.
- Phone paths: `apps/ios/Sources/MXCore/LoopbackRedirect*.swift`,
  `apps/ios/Sources/MXFeatures/Settings/AccountSignIn.swift`,
  `GoogleSignInBrowser.swift`.
- Checked on the iOS 27 simulator: `ASWebAuthenticationSession` loaded an
  `https` page that redirected to `http://127.0.0.1:<port>/?state=…&code=…`,
  and the app's `NWListener` got the request while the sheet was open.
  `NWParameters.acceptLocalOnly` makes iOS drop loopback connections, so the
  listener binds to `127.0.0.1` with `requiredLocalEndpoint` instead. Not yet
  checked on a physical iPhone with a real Google account.

### Still open: sign-in from a paired phone

A phone paired with a `client-id:secret` key still cannot start any account
sign-in, for Gmail, Outlook or Microsoft 365. The daemon refuses
`StartAuthSession`, `GetAuthSession`, `CancelAuthSession` and
`CompleteAuthSession` with "Remote operation `…` runs only on the host",
because they are in neither `remote_read_allowed` nor a grant list
(`crates/protocol/src/remote.rs`, `crates/daemon/src/handler/remote.rs`
`grant_denial`). A host-token connection works. Allowing it is a policy
decision: a paired phone would then change the computer's account
credentials. The phone says the computer does not let a paired phone sign in,
and points to mxr on the computer or a host-token connection.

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
