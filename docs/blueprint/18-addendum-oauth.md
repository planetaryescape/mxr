# mxr — Addendum: OAuth2 Flow & Bundled Client ID

> Amendment A009. This document extends 03-providers.md and 12-config.md with the OAuth2 strategy for Gmail API access.

---

## A009: OAuth2 Flow & Bundled Client ID

**Affects**: 03-providers.md, 12-config.md, 13-open-source.md

**What was missing**: The blueprint specifies Gmail API access via yup-oauth2 but does not define how OAuth credentials are distributed, how Google verification works, or how users can bring their own credentials.

---

## Gmail OAuth client source

The target is one-click sign-in with the bundled client once Google verifies
mxr. The [verification application](../contributing/google-oauth-verification.md)
tracks that work. Until then, the bundled client shows Google's warning and
Google limits it to 100 new users for the life of the project.

Users who want their own client use Google's personal app mode. It creates a
project and a Desktop client in one step, needs no verification, and works only
for the Google account that created it. Local interactive sessions use Google's
installed-app loopback redirect. Headless sessions may use the device code flow
when the configured client supports it.

### How it works

1. User runs `mxr accounts add gmail --gmail-bundled=false --gmail-client-id ...` or selects **custom** in the wizard.
2. mxr uses the configured custom client ID/Secret to initiate the OAuth2 installed-app flow via yup-oauth2. If the user explicitly chooses bundled credentials, mxr uses the compiled fallback client instead.
3. Browser opens to Google's consent screen.
4. User grants access. Token is returned to the localhost redirect.
5. mxr stores the yup-oauth2 token cache in an encrypted file under the token directory, written with mode `0600`.
6. Subsequent API calls use the cached token. yup-oauth2 handles refresh automatically through mxr's storage adapter.

### Scopes requested

- `https://www.googleapis.com/auth/gmail.modify`: read messages, send, sync drafts, manage labels, change flags, archive and trash

mxr requests no other Gmail scope. A token saved with the earlier, wider set of
scopes keeps working. SMTP sending remains a separate provider path.

---

## Google Verification Requirements

`gmail.modify` is a restricted scope. An app that offers it to the public needs
Google's verification.

- An unverified app shows a warning and accepts at most 100 new users over the
  life of the project.
- An app in Testing mode signs users out after 7 days.
- Verification needs a homepage and privacy policy on a domain we own, a reason
  for the scope, and a demo video.
- The yearly CASA security assessment applies to apps that can access Google
  data from or through a server. mxr has no server, so we ask Google for a
  waiver. Google decides.

### Release strategy

Submit the application, keep the bundled client available with a clear warning,
and offer personal app mode beside it as an equal choice. Some users want their
own keys first, so the own-keys route stays visible after approval too.

Release artifacts include bundled Gmail credentials whenever both
`GMAIL_CLIENT_ID` and `GMAIL_CLIENT_SECRET` are configured at build time. If
either value is omitted, the release falls back to BYOC-only Gmail setup.

---

## Token Storage

### Current approach

mxr wraps yup-oauth2 with `DiskTokenStorage` (`core/provider-gmail/src/auth_storage.rs`). The store is a file under the token directory, written with mode `0600` (`<data_dir>/tokens`, or `MXR_TOKEN_DIR`). It is encrypted with AES-256-GCM. The key is the item `mxr-gmail-oauth-key` in the OS secret store, with the same per-instance prefix as below. A plain file from an older build is encrypted when it loads. With no secret store, or with `MXR_KEYCHAIN=off`, the file stays plain.

Older builds kept the cache in the OS credential store (Keychain Access on macOS, Secret Service on Linux) under the service `mxr-gmail-oauth`, scoped per non-production instance by `mxr_config::gmail_oauth_keychain_service()`. When the token file does not exist, mxr reads that item once and copies it to disk. `MXR_KEYCHAIN=off` skips the read. See `docs/code-decisions/providers.md` for why the keychain holds the key and not the tokens.

The token cache contains:

- Access token (short-lived, ~1 hour)
- Refresh token (long-lived)
- Expiry timestamp
- Token type


---

## BYOC: Bring Your Own Credentials

A user can bring their own Google client. This gives them their own quota and app access. mxr still stores the tokens locally.

### Configuration

In the file printed by `mxr config path`:

```toml
[accounts.personal]
name = "Personal"
email = "user@gmail.com"

[accounts.personal.sync]
type = "gmail"
credential_source = "custom"
client_id = "YOUR_CLIENT_ID.apps.googleusercontent.com"
client_secret = "YOUR_CLIENT_SECRET"
token_ref = "gmail:personal"

[accounts.personal.send]
type = "gmail"
```

### Resolution order

1. If `accounts.<name>.sync.credential_source = "custom"`, use the configured `client_id` and `client_secret`.
2. Otherwise, use the bundled client ID and secret compiled into the binary.

### Documentation

The [Gmail setup guide](../../site/src/content/docs/getting-started/gmail-setup.md)
covers personal app mode and the standard project for several accounts.

---

## A010: Outlook OAuth2 — Device Code Flow & Bundled Client ID

**Affects**: 03-providers.md, 12-config.md

**What was missing**: The Outlook provider uses a different OAuth2 flow (device code) and a different credential distribution mechanism than Gmail. This section documents it.

---

## Bundled Outlook Client ID

mxr can ship a bundled Azure `client_id` compiled into the binary at build time using a compile-time environment variable:

```bash
OUTLOOK_CLIENT_ID=xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx cargo build --release
```

The value is embedded via `option_env!("OUTLOOK_CLIENT_ID")` in `core/provider-outlook/src/auth.rs`. If the env var is not set at compile time, the constant is `None` and users must supply their own `client_id`.

### Checking whether a bundled ID is present

At runtime, if no bundled client ID is compiled in and no `client_id` is set in config, mxr will print an error and refuse to authenticate.

### Release builds

For official releases, set `OUTLOOK_CLIENT_ID` in the CI environment:

```yaml
# GitHub Actions example
- name: Build
  env:
    OUTLOOK_CLIENT_ID: ${{ secrets.OUTLOOK_CLIENT_ID }}
  run: cargo build --release
```

---

## Azure App Registration Requirements

Unlike Google, Microsoft does not enforce a strict verified/unverified user cap for device code flow apps. However, an Azure app registration is required.

### Creating the app registration

1. Go to [portal.azure.com](https://portal.azure.com) > Azure Active Directory > App registrations > New registration.
2. Name: `mxr` (or any name).
3. Supported account types: choose based on target audience:
   - **Personal + work/school**: "Accounts in any organizational directory and personal Microsoft accounts" — use the `/common` endpoint (not recommended; personal device code was unreliable; use separate registrations).
   - **Personal only** (`outlook` variant): "Personal Microsoft accounts only" — uses `/consumers` endpoint.
   - **Work/school only** (`outlook-work` variant): "Accounts in any organizational directory only" — uses `/organizations` endpoint.
4. Redirect URI: leave blank (device code flow does not use redirects).
5. After creation, copy the **Application (client) ID** — this is the value for `OUTLOOK_CLIENT_ID`.

### API permissions

Under the app registration, add delegated permissions:
- `IMAP.AccessAsUser.All` (under Office 365 Exchange Online)
- `SMTP.Send` (under Office 365 Exchange Online)
- `offline_access` (under Microsoft Graph)

Grant admin consent if required by the tenant.

### Tenant-specific endpoints

| Variant | Endpoint | Allowed accounts |
|---|---|---|
| `outlook` (personal) | `/consumers` | `@outlook.com`, `@hotmail.com`, `@live.com` |
| `outlook-work` | `/organizations` | M365, Exchange Online work/school |

Separate app registrations (one per tenant type) are the recommended approach. A single `/common` registration can work but may behave inconsistently for personal accounts with device code flow.

---

## BYOC: Bring Your Own Client ID (Outlook)

Users can provide their own Azure `client_id` per account:

```toml
[accounts.work.sync]
provider = "outlook-work"
token_ref = "mxr/work-outlook"
client_id = "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx"
```

### Resolution order

1. If `client_id` is set in the account's sync config, use it.
2. Otherwise use the `OUTLOOK_CLIENT_ID` value compiled into the binary.
3. If neither is set, authentication fails with a clear error message.

---

## Token Storage

Outlook tokens are stored at:

```
<token_dir>/<sanitized-token-ref>.json
```

`<token_dir>` defaults to `<data_dir>/tokens` for the active runtime
identity and can be overridden with `MXR_TOKEN_DIR`. File permissions:
`0600`.

The file is encrypted like a Gmail token file. Its key is the item
`mxr-outlook-oauth-key` in the OS secret store, with the per-instance prefix. A
plain file from an older build is encrypted when it loads. With no secret
store, or with `MXR_KEYCHAIN=off`, the file stays plain.

The decrypted content has:
- `access_token` — short-lived (~1 hour)
- `refresh_token` — long-lived
- `expires_at` — Unix timestamp in seconds

Both sync (IMAP) and send (SMTP) share the same token file via the same `token_ref`. The access token is auto-refreshed when within 5 minutes of expiry.
