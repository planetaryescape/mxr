---
title: Gmail setup
description: Connect a Gmail account to mxr.
---

mxr connects to Gmail through the Gmail API using OAuth.

There are two ways to sign in:

- **Use mxr's Google app.** Official release builds include mxr's own Google keys. This is the quickest way. Google shows a warning because it has not verified mxr yet.
- **Use your own Google app.** You paste your own client ID and secret. The quota and app access stay in your own Google project. If you have no keys yet, it takes a few minutes to create them.

## Sign in with mxr's Google app

1. In the web or desktop app, open **Set up your email** and enter your address. Keep **Use mxr's Google app** selected and select **Sign in with Google**.
2. When Google says it hasn't verified this app, select **Advanced**, then **Go to mxr (unsafe)**.
3. Allow access to your mail and select **Continue**. mxr saves the account and starts the first sync.

From the CLI, run `mxr accounts add gmail` and keep the bundled credential source.

## Create your own Google keys

Google's **personal** app mode makes a project and keys in one step. These apps need no verification, show no warning and keep you signed in. Only the Google account that creates the keys can use them, so sign in with the mailbox you want to connect.

1. Open [Google's personal app page](https://console.cloud.google.com/auth/overview/personal).
2. Choose **Desktop app**, accept the terms and select **Continue**.
3. Copy the **Client ID** and **Client Secret**. Google shows the secret only once.
4. Open the [Gmail API page](https://console.cloud.google.com/apis/library/gmail.googleapis.com), check that your new project is selected, and select **Enable**.

:::caution
If you skip step 4, sign-in works but mxr shows a sync error when it tries to fetch your mail.
:::

In the app, select **Use your own Google app**, paste both keys and select **Sign in with Google**.

### Share one set of keys between several accounts

A personal app works for one Google account. To connect several mailboxes with the same keys, create a standard project:

1. Create a project in [Google Cloud Console](https://console.cloud.google.com) and enable the Gmail API.
2. Configure the OAuth consent screen. Choose **Internal** for a Google Workspace organization, or **External** for other accounts.
3. Add the scope `https://www.googleapis.com/auth/gmail.modify`. mxr requests no other Gmail scope, and it covers sending.
4. For an External app, add each mailbox as a test user.
5. Create an OAuth client ID with the application type **Desktop app**, then copy the Client ID and Client Secret.

An External app in Testing mode shows a warning and signs you out every 7 days. Publish the app to stop the 7-day limit.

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

- **Bring your own credentials** of OAuth client type *TV and Limited Input devices* (see [Share one set of keys](#share-one-set-of-keys-between-several-accounts)) — this gives you a stable custom client that supports device flow.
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

Google blocked mxr's own keys for your account. [Create your own Google keys](#create-your-own-google-keys) and use those.

### "This app is blocked" (no Advanced option)

If you use a standard External project, add your address under **Test users** on the OAuth consent screen. If you use a personal app, sign in with the Google account that created it. A Google Workspace administrator can also block apps; ask them to allow mxr.

### Test passes but sync doesn't start

Make sure you saved the account after testing. In the TUI: press `t` to test, then `s` to save. The test validates credentials but doesn't persist the account until you save.

### Token expired or revoked

Re-authorize by running `mxr accounts add gmail` again, or in the TUI press `a` on the account to re-authorize.

Only a grant Google rejects (`invalid_grant`) needs this. Network, TLS, rate-limit and unreadable-response failures when mxr refreshes the token in the background retry on their own and never open a browser; see [Troubleshooting](/troubleshooting/).
