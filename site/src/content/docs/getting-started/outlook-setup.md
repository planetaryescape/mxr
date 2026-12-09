---
title: Outlook and Microsoft 365 setup
description: Connect a Microsoft 365 work account or personal Outlook.com account to mxr.
---

mxr supports both Microsoft 365 work or school accounts and personal Microsoft accounts (`@outlook.com`, `@hotmail.com`, `@live.com`).

## Connect in the Mac app or web app

1. Open mxr. If this is your first account, mxr opens the Welcome wizard. Otherwise, open **Accounts** and select **Add account**.
2. Choose **Microsoft 365** for a work or school mailbox, or **Outlook.com** for a personal account.
3. Enter your email address and select **Continue**.
4. Select **Copy code**, then select **Open Microsoft 365 sign-in** (or **Open Outlook.com sign-in**).
5. Paste the code on Microsoft's verification page and sign in to your account.
6. Return to mxr. Once the status says access is approved, select **Complete**.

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
