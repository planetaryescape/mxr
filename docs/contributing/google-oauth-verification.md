# Google verification for the bundled Gmail client

Status: draft, not submitted. Only the owner of the Google Cloud project can
submit it. Google's rules are in its [verification requirements][req],
[user data policy][policy] and [Workspace developer policy][workspace].

[req]: https://support.google.com/cloud/answer/13464321
[policy]: https://developers.google.com/terms/api-services-user-data-policy
[workspace]: https://developers.google.com/workspace/workspace-api-user-data-developer-policy

Approval removes the "Google hasn't verified this app" warning and the limit
of 100 new users.

## Token storage follows the policy on a desktop

The Workspace policy, updated on 3 September 2026, says that apps must keep
OAuth access and refresh tokens "encrypted at rest". mxr encrypts Gmail token
files and keeps the key in the macOS Keychain or the Linux Secret Service. See
[the decision on token files](../code-decisions/providers.md).

One case stays plain text: a computer with no secret store, or a user who sets
`MXR_KEYCHAIN=off`. This is mostly servers. The answer below says so.

The same policy requires protection against prompt injection. mxr treats mail as
untrusted input and asks before the assistant changes anything. Be ready to show
that.

## Before you submit

1. Release the version that requests only `gmail.modify` and encrypts the saved
   tokens. The video and the consent screen must show the same scope.
2. Deploy the site so that <https://mxr.sh/privacy/> lists that one scope.
3. Keep `mxr.sh` verified in [Search Console](https://search.google.com/search-console/about).
   The project owner's Google account verified it on 24 December 2026 with a
   `google-site-verification` TXT record on `mxr.sh` in Cloudflare. Do not
   delete that record.
4. In the Cloud project that owns the bundled client, open **Google Auth
   Platform** and set these values:

   | Field | Value |
   |---|---|
   | App name | mxr |
   | Homepage | `https://mxr.sh/` |
   | Privacy policy | `https://mxr.sh/privacy/` |
   | Terms | `https://mxr.sh/terms/` |
   | Authorized domain | `mxr.sh` |
   | Audience | External, In production |
   | Scope | `https://www.googleapis.com/auth/gmail.modify` only |
   | Contacts | An inbox someone reads. Google sends questions there. |

5. Check that the client type is **Desktop app**.
6. Check the user count on the Audience page. Until approval, the limit is 100
   new users.

## Text for the form

### What the app does

> mxr is an open-source email client for macOS and Linux. It syncs the user's
> mailbox to their own computer. The user reads, searches, writes, sends and
> organizes mail in a web, desktop or terminal interface that runs on that
> computer.

### Application type

Email client. The Workspace policy lists "built-in and web email clients that
allow users to compose, send, read, and process email" as an approved use.

### Why mxr needs `gmail.modify`

> mxr is a full email client. It uses gmail.modify for these features:
>
> - Read: sync messages, threads and attachments, and follow mailbox history,
>   so that the user can read and search mail offline.
> - Organize: archive, star, mark read or unread, move to trash or spam, and
>   create, rename, delete and apply labels. The changes appear in Gmail.
> - Write: create, update and send drafts, and send messages and replies.
>
> A narrower scope does not work. gmail.readonly cannot change or send mail.
> gmail.metadata cannot read message bodies. gmail.labels cannot apply a label
> to a message. gmail.compose and gmail.send cannot archive, label or change
> read state. gmail.modify covers all of these features, so mxr requests no
> other Gmail scope. mxr does not need permanent deletion, so it does not
> request https://mail.google.com/.

### Where Google data goes

> mxr has no server. The app runs on the user's computer and calls the Gmail API
> directly. Messages, the search index and OAuth tokens stay in the user's own
> files. mxr encrypts the OAuth tokens and keeps the key in the operating system's
> secret store. On a server without a secret store, file permissions protect them.
> The developer cannot access any user's mail or tokens. mxr collects no telemetry.
> Two optional features can send mail text elsewhere. Both are off until the user
> sets them up: an AI model on another computer that the user chooses, and iPhone
> alerts through Apple's push service, which need the user's own Apple push key. The source code is public at
> https://github.com/planetaryescape/mxr.

### Security assessment

> mxr does not access Google user data from or through a third-party server. We
> ask Google to confirm that the annual security assessment does not apply.

Google decides this. The Workspace policy names CASA for every restricted scope,
while the help pages limit the assessment to apps that use a server. If Google asks for the assessment, stop and compare the
price with the value of one-click sign-in before you agree.

## Answers to likely questions

**Does mxr send mail to an AI service?** Only when the user configures a model
on another machine. The user chooses the provider and supplies a key if that provider needs one. mxr then
sends the text that the feature needs to that provider. The developer receives
nothing and trains no model. Features that read across the mailbox need a
second setting, `llm.allow_cloud_relationship_data`.

**Do phone alerts share mail with Apple?** Only when the user adds their own Apple
push key. An alert can then contain the sender, the subject or a short preview,
and a sign-in code if the user turns on code alerts. A code can also appear in
another alert when the sender puts it in the subject or preview. The developer
receives nothing. The iPhone app registers with Apple for a device token when the
user allows notifications, but that carries no mail. Without the push key, the phone checks the user's own host.

**Can other devices read the mail?** A user can choose to serve their own copy of
mxr to their own devices. They run that host and approve each device. The
developer runs no relay.

**Can other programs read the mail?** The user can connect local tools through
the command line, HTTP or MCP on their own computer.

**Is the client secret confidential?** Google's Desktop clients cannot keep a
secret. mxr uses the loopback redirect in the user's browser.

## Demo video

Record in English and upload it to YouTube as unlisted. Use a test mailbox with
no private mail. Set the consent screen language to English.

Record with mxr 0.6.397 or later. That version has the full setup, from the
email address to the list of other mxr apps.

### Open a separate copy of mxr

Your own mxr must not appear in the video. This script opens the installed Mac
app with separate settings, mail and port:

1. Update mxr, then quit it with **Cmd+Q**.
2. Run `bash scripts/record-google-video.sh` from the repository root.
3. Record the video.
4. Quit mxr with **Cmd+Q**. The script then stops the test copy's background
   engine. Open mxr as usual, and your own mail is there again.
5. After Google approves the app, move `~/mxr-video-test` to the Trash and
   remove mxr's access in the test account's
   [Google connections](https://myaccount.google.com/connections).

The test copy saves its Gmail sign-in as plain text because it does not use your
Keychain. Use it only for the test mailbox.

Before you record, send the test mailbox one message with an attachment. Open
Gmail for the same mailbox in a second browser tab.

### What to show

Keep the whole browser window in view. Read the words in the second column aloud
or add them as captions.

| Show | Say |
|---|---|
| Open <https://mxr.sh/>, then select the privacy policy link. | "This is mxr, an open-source email client. It keeps your mail on your own computer." |
| Open mxr and enter the test address. Stop on the page that explains how mxr uses the mail. | "I enter my address. mxr explains what it will do with my mail before I sign in." |
| Select **Sign in with Google**. Show the full address bar so that the client ID is readable. | "Sign-in happens in my browser, on Google's own page." |
| Google warns that it has not verified the app. Select **Advanced**, then **Go to mxr (unsafe)**. | "Google shows this warning until it approves mxr." |
| Show the app name and the requested permission, then allow access. | "mxr asks for one permission: read, compose and send email. This is gmail.modify." |
| Show the first sync page and its list of other mxr apps. Do not install one. | "mxr is ready. Other mxr apps are optional, and mxr installs nothing until I choose it." |
| Open a message, then an attachment. | "mxr downloads my mail to this computer so that I can read and search it." |
| Archive a message, star one and apply a label. Show each change in Gmail. | "I organize mail in mxr, and Gmail shows the same change." |
| Write a draft and show it in Gmail. Send it and show it in Sent. | "I can write drafts and send mail. This needs the same permission." |
| Move a message to trash and show it in Gmail's trash. | "mxr can move mail to trash. It cannot delete mail permanently." |
| Open **Settings → Language model** and show that no hosted model is set. | "Nothing goes to an AI service unless I set one up." |

## After approval

- Test the bundled sign-in with an account that has never used mxr. Check that
  no warning appears.
- Remove the warning text from the setup page and the Gmail guide. Keep "use your
  own Google client" as an equal choice.
- Do not add a Gmail scope without a new verification.

## Still open

- Will Google confirm that the security assessment does not apply?
- Does the Google button in the setup page need Google's own button design? Its
  [branding rules](https://about.google/brand-resource-center/guidance/apis/)
  decide this.
