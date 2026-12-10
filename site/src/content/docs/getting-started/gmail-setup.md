---
title: Gmail setup
description: Connect a Gmail account to mxr.
---

mxr connects to Gmail through the Gmail API using OAuth.

**Recommended path: bring your own Google OAuth client.** Create a free Google Cloud project once (about 3 minutes) and paste its Desktop-app Client ID and Client Secret into mxr. That keeps your quota and app access under your own Google Cloud project. While your Google Cloud app stays in External Testing mode, Google shows a testing warning and expires refresh tokens after 7 days; publish the app (or choose Internal in Google Workspace) for long-lived tokens.

**Quick fallback: bundled client.** Official release builds may include mxr's bundled Google OAuth client when configured, so you can test Gmail without creating a Google Cloud project. If a build does not include bundled credentials, use your own Google OAuth client below. Because mxr does not pay for Google's annual third-party CASA audit, Google displays a **"Google hasn't verified this app"** warning when you use the bundled client. To proceed with the bundled client:

1. Click **Advanced** at the bottom-left of Google's warning screen.
2. Click **Go to mxr (unsafe)**.
3. Review the requested mail permissions and click **Continue**.

Follow the steps below to set up your own Google OAuth client.

## Create your Google Cloud project

### 1. Create the project

1. Open [Google Cloud Console](https://console.cloud.google.com).
2. Create a new project (e.g., "mxr-email").

### 2. Enable the Gmail API

:::caution
This step is required. If you skip it, mxr will show a sync error when it tries to fetch your email.
:::

1. In your new project, go to **APIs & Services > Library**.
2. Search for **Gmail API**.
3. Click **Enable**.

### 3. Configure the OAuth consent screen

1. Go to **APIs & Services > OAuth consent screen**.
2. Select **External** user type (unless you have a Google Workspace org).
3. Fill in the required fields (app name, user support email, developer contact).
4. On the **Scopes** page, add:
   - `https://www.googleapis.com/auth/gmail.readonly`
   - `https://www.googleapis.com/auth/gmail.modify`
   - `https://www.googleapis.com/auth/gmail.labels`

mxr does not request `gmail.send` as a separate scope today; Gmail API sends use the authorized Gmail client under the `gmail.modify` grant.
5. On the **Test users** page, add your own Gmail address.
6. Click **Save and Continue** through to the end.

Your app will be in "Testing" mode. This is fine — it means only the test users you added can authorize. You don't need to publish or verify the app for personal use.

### 4. Create OAuth credentials

1. Go to **APIs & Services > Credentials**.
2. Click **Create Credentials > OAuth client ID**.
3. Select **Desktop app** as the application type.
4. Copy the **Client ID** and **Client Secret**. You'll need both in the next step.

## Connect your Gmail account

### CLI setup

```bash
MXR_GMAIL_CLIENT_SECRET="YOUR_CLIENT_SECRET" \
  mxr accounts add gmail \
    --gmail-bundled=false \
    --gmail-client-id "YOUR_CLIENT_ID.apps.googleusercontent.com"
```

You can also run `mxr accounts add gmail` interactively, select **custom** for credential source, paste the Client ID and Client Secret, and complete browser authorization when it opens.

Verify the account:

```bash
mxr status
mxr sync
```

### TUI setup

1. Press `g` then `C` to open the Accounts page.
2. Press `c` to add a new account.
3. Fill in your name and email, select Gmail as the sync and send provider.
4. Select **custom** for credential source and paste your Client ID and Client Secret.
5. Press `a` to authorize (opens browser for OAuth).
6. Press `t` to test the connection.
7. Press `s` to save.

## Bundled credentials fallback

If you explicitly accept Google's unverified-app warning, you can try the bundled client in a release build:

```bash
mxr accounts add gmail
# Select "bundled" when prompted for credential source, or omit --gmail-bundled=false.
# Browser opens — Google may require Advanced > Go to mxr (unsafe).
# Complete authorization.
```

Use this for small-scale testing only. To switch later, re-run `mxr accounts add gmail` with `--gmail-bundled=false`; mxr replaces the account config after authorization succeeds.

## Archived mail and Gmail over IMAP

The Gmail API path syncs Gmail labels directly. If you connect Gmail through the generic IMAP adapter instead, mxr detects Gmail's IMAP extension and syncs canonical `[Gmail]/All Mail` / `\\All` when available. Gmail archives messages by removing `INBOX`, so syncing All Mail keeps archived messages visible in mxr search and All Mail views.

When Gmail advertises `CONDSTORE`, delta syncs check already-synced messages with windowed `CHANGEDSINCE` scans (up to 32,000 UIDs per window) so reads, stars, and archives made in Gmail update local state without splitting existing threads. Both `CHANGEDSINCE` walks and large new-mail bursts share a 500-message page budget per delta and fetch message bodies in 100-UID chunks. Moving a message to Trash or Spam in Gmail removes it from All Mail, and mxr does not delete local copies based on absence from All Mail while Trash and Spam are not synced over IMAP.

When Gmail advertises `X-GM-EXT-1` and exposes All Mail, archive, label, unlabel, move, and spam mutations update labels directly with `X-GM-LABELS` instead of copying or expunging messages in `[Gmail]/All Mail`. Local label membership updates immediately without waiting for a `HIGHESTMODSEQ` bump. Moving a message to `TRASH` through label or move mutations is rejected before any label store. Use `mxr trash` instead.

If the server does not advertise Gmail All Mail, mxr falls back to normal folder sync: folders are not Gmail labels, and archive and move operations map to provider folder operations.

For Gmail API accounts, mxr derives the `answered` flag (`is:answered`) from your sent replies using `In-Reply-To`, `References`, and thread reply matching so `is:answered` behaves the same way across Gmail API and IMAP accounts. Drafts saved on Gmail accounts also sync automatically in the background with Gmail Drafts; see [Sync drafts with Gmail and Apple Mail](/guides/linked-drafts/).

## Working over SSH or in a container

The OAuth flow opens a browser on the same machine the daemon is running on. If you're SSH'd into a server, that browser opens *on the server*, not your laptop, and the localhost callback won't reach you.

mxr auto-detects this case (no TTY / no `DISPLAY` / `SSH_CONNECTION` set) and switches to the [Limited Input Device flow (RFC 8628)](https://datatracker.ietf.org/doc/html/rfc8628): it prints a code and a `https://www.google.com/device` URL; you open that URL in any browser and paste the code. To see the prompt, run the daemon in the foreground while you add the account:

```bash
# Terminal 1: keep this running
mxr daemon --foreground

# Terminal 2:
mxr accounts add gmail --account-name personal --email you@gmail.com
```

The bundled Gmail OAuth client may be configured as a Desktop-app type, which Google does **not** allow for device flow. If you see `invalid_request: device_id` from Google, drop down to one of:

- **Bring your own credentials** of OAuth client type *TV and Limited Input devices* (see [Create your Google Cloud project](#create-your-google-cloud-project)) — this gives you a stable custom client that supports device flow.
- **IMAP + app password** — the simplest SSH-friendly path:

  ```bash
  MXR_IMAP_PASSWORD="$APP_PASSWORD" MXR_SMTP_PASSWORD="$APP_PASSWORD" \
    mxr accounts add imap-smtp --account-name personal \
      --email you@gmail.com \
      --imap-host imap.gmail.com --imap-username you@gmail.com \
      --smtp-host smtp.gmail.com --smtp-port 587 \
      --smtp-username you@gmail.com
  ```

  Generate the app password at <https://myaccount.google.com/apppasswords> (requires 2FA).

## Troubleshooting

### "Gmail API has not been used in project X" or "accessNotConfigured"

You need to enable the Gmail API. Go to **APIs & Services > Library** in Google Cloud Console, search for Gmail API, and click **Enable**.

### "Access blocked: This app's request is invalid" or "invalid_client"

Your Client ID or Client Secret is wrong. Double-check you copied them correctly. Make sure you created a **Desktop app** credential, not a Web application.

### "Access blocked: mxr has not completed the Google verification process"

This is Google's unverified-app warning, usually from the bundled fallback client. Use your own OAuth client (`--gmail-bundled=false`) for the official v1 path.

### "This app is blocked" (no Advanced option)

Your OAuth consent screen may not have your email as a test user. Go to **OAuth consent screen > Test users** and add your Gmail address.

### Test passes but sync doesn't start

Make sure you saved the account after testing. In the TUI: press `t` to test, then `s` to save. The test validates credentials but doesn't persist the account until you save.

### Token expired or revoked

Re-authorize by running `mxr accounts add gmail` again, or in the TUI press `a` on the account to re-authorize.

Only a grant Google rejects (`invalid_grant`) needs this. Network, TLS, rate-limit and unreadable-response failures when mxr refreshes the token in the background retry on their own and never open a browser; see [Troubleshooting](/troubleshooting/).
