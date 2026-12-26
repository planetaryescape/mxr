---
title: Outlook and Microsoft 365 setup
description: Connect a Microsoft 365 work account or personal Outlook.com account to mxr.
---

mxr supports both Microsoft 365 work or school accounts and personal Microsoft accounts (`@outlook.com`, `@hotmail.com`, `@live.com`).

## Connect in the Mac app or web app

1. Open mxr. For your first account it opens **Set up your email**. For another account, open **Accounts** and select **Add account**.
2. Enter your email address and select **Continue**. If mxr does not recognise your address, choose **Microsoft 365** for a work or school mailbox, or **Outlook.com** for a personal account.
3. mxr shows a code. Select **Copy code and open** to copy it and open Microsoft's page.
4. Paste the code on that page and sign in to your account.
5. Return to mxr. It saves the account when Microsoft approves access.

Your mail starts syncing in the background right away.

## Connect from the command line

For a Microsoft 365 work or school account:

```bash
mxr accounts add outlook-work
```

For a personal Outlook.com, Hotmail, or Live account:

```bash
mxr accounts add outlook
```

Follow the printed code and URL in your browser to finish sign-in.

## Work accounts and IT admin approval

Some organisations restrict third-party apps from connecting to Microsoft 365 over IMAP and SMTP. If Microsoft says your organisation requires admin approval or blocks IMAP access, your IT administrator must allow the app or enable authenticated IMAP and SMTP for your mailbox.

If your organisation supplies its own Azure app registration, pass its Application (client) ID in config (`client_id` under `[accounts.<name>.sync]` and `[accounts.<name>.send]`). See the [config reference](/reference/config/#accounts).
