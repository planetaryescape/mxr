---
title: iCloud Mail setup
description: Connect an Apple iCloud Mail account to mxr using an app-specific password.
---

Apple requires an app-specific password (not your regular Apple Account password) for third-party email apps.

## 1. Create an Apple app-specific password

1. Open [account.apple.com](https://account.apple.com) and sign in with your Apple Account.
2. Select **Sign-In and Security**, then **App-Specific Passwords**.
3. Select **Generate an app-specific password** and name it `mxr`.
4. Copy the 16-character password Apple shows.

## 2. Connect in the Mac app or web app

1. Open mxr. For your first account it opens **Set up your email**. For another account, open **Accounts** and select **Add account**.
2. Enter your iCloud email address and select **Continue**. If mxr does not recognise your address, choose **iCloud Mail**.
3. Paste your 16-character app-specific password and select **Connect**.

mxr fills in Apple's IMAP (`imap.mail.me.com:993`, short username before `@` for `@icloud.com`, `@me.com`, and `@mac.com`) and SMTP (`smtp.mail.me.com:587`, full email address) details automatically. You can adjust either username under **Server settings** if your Apple Account uses a custom domain.

## Connect from the command line

```bash
MXR_IMAP_PASSWORD="YOUR_APP_PASSWORD" MXR_SMTP_PASSWORD="YOUR_APP_PASSWORD" \
  mxr accounts add imap-smtp \
    --account-name icloud \
    --email you@icloud.com \
    --imap-host imap.mail.me.com \
    --imap-port 993 \
    --imap-username you \
    --smtp-host smtp.mail.me.com \
    --smtp-port 587 \
    --smtp-username you@icloud.com
```

For `@icloud.com`, `@me.com`, and `@mac.com` addresses, `--imap-username` is the part before `@` and `--smtp-username` is your full email address.
