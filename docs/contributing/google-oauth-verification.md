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

Record in English and upload it to YouTube as unlisted. Set the consent screen
language to English.

Use a Google account that has never given mxr access. For an account that has,
Google skips the "not verified" warning and shows "mxr already has some access"
without the permission text. The video must show both. A test mailbox with no
private mail is best. Your own mailbox works only if it has never used mxr. In
that case, follow [Record with your own mailbox](#record-with-your-own-mailbox)
too.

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
5. Run `bash scripts/record-google-video.sh --delete`. It lists the test copy's
   folders and its Keychain item. Read the list, then run the command it prints
   to delete them. Delete the attachment that mxr saved in Downloads.
6. If the mailbox is only for tests, also remove mxr's access in its
   [Google connections](https://myaccount.google.com/connections). Do not do this
   for a mailbox you use in mxr. It signs out every mxr on every computer.

The test copy encrypts its Gmail sign-in with its own Keychain item,
`mxr-video-gmail-oauth-key`. It does not use the item of your own mxr. It
downloads about 5,200 of the newest emails, then waits a day before it downloads
more. No setting makes that number smaller.

Send the demo emails below before you sign in, so that they are in the first 200
emails that mxr downloads. Open Gmail for the same mailbox in a second browser
tab.

### Prepare the browser and the recording

- Use a browser that shows full addresses, so that the client ID is readable. In
  Chrome, right-click the address bar and select **Always show full URLs**. Dia
  hides the full address.
- Make a new browser profile with no extensions, and sign in only to the Google
  account for the video. Google's account chooser lists every account in the
  profile, and a password manager can open over the page.
- mxr opens Google in your default browser. To use another browser, select **Copy
  sign-in link** in mxr and paste the link there.
- To record with `screencapture`, set a fixed length in seconds, for example
  `screencapture -V 600 ~/Desktop/mxr-google-video.mov`. If you use `-v` and stop
  it with an interrupt signal (SIGINT), it discards the file.

### Demo emails

Send these from the mailbox to itself. Every subject has the word `mxrdemo`, so
one search finds these emails and nothing else. Search Gmail for `mxrdemo` first
and check that it finds no email.

| Subject | Text | Attachment |
|---|---|---|
| `mxrdemo 1 Picnic plan` | `The picnic is on Saturday at noon. The list is attached.` | `mxrdemo-picnic-list.txt` with `Bread, cheese, apples, water` |
| `mxrdemo 2 Archive this one` | `This demo email is for the archive step.` | None |
| `mxrdemo 3 Trash this one` | `This demo email is for the trash step.` | None |

The fourth email is written in mxr during the video. Its subject is
`mxrdemo 4 Written in mxr` and its text is `I wrote this email in mxr.`

### Record with your own mailbox

A mail list shows senders and subjects before you open an email. Show mxr and
Gmail only through a search for `mxrdemo`. Where the table in [What to
show](#what-to-show) names a Gmail page, open the matching link below.

Before you record:

- Turn on Do Not Disturb. Hide the bookmarks bar and close all other tabs.
- Collapse the Gmail menu. The open menu shows your label names.
- Open Gmail only through the links below. Its own Inbox, Sent, Drafts and Trash
  pages list your real mail. Do not type in Gmail's search box, because it
  suggests contacts and old searches.
- Make the mxr window narrower than 1280 points. The sidebar then shows no label
  names.

| To show | Open |
|---|---|
| The demo emails | `https://mail.google.com/mail/#search/subject%3Amxrdemo` |
| The draft | `https://mail.google.com/mail/#search/in%3Adrafts+subject%3Amxrdemo` |
| The sent email | `https://mail.google.com/mail/#search/in%3Asent+subject%3Amxrdemo` |
| The email in the trash | `https://mail.google.com/mail/#search/in%3Atrash+subject%3Amxrdemo` |

In mxr:

- On the first sync page, do not select **Open Now**. Select **Manage accounts**.
- Press `/`, paste `subject:mxrdemo` and press **Cmd+Enter**. Open an email from
  that results page. **Enter** alone, or a click on a quick result, opens the
  email beside your real inbox.
- Do not open the label picker. It lists every label in the account. A star and
  an archive step show the same permission.
- Paste the full address in **To**. If you type it, mxr suggests contacts.
- Do not open the Drafts page or the Downloads folder.

Change only the `mxrdemo` emails. Do not empty the trash.

If something private appears, record that step again. If that is not possible, cut
or blur that moment. Do not cut the Google sign-in and permission pages, except to
hide private data.

### What to show

Keep the whole browser window in view. Read the words in the second column aloud
or add them as captions.

| Show | Say |
|---|---|
| Open <https://mxr.sh/>, then select the privacy policy link. | "This is mxr, an open-source email client. It keeps your mail on your own computer." |
| Open mxr and enter the mailbox address. Stop on the page that explains how mxr uses the mail. | "I enter my address. mxr explains what it will do with my mail before I sign in." |
| Select **Sign in with Google**, or **Copy sign-in link** for another browser. Show the full address bar so that the client ID is readable. | "Sign-in happens in my browser, on Google's own page." |
| Google warns that it has not verified the app. Select **Advanced**, then **Go to mxr (unsafe)**. | "Google shows this warning until it approves mxr." |
| Show the app name and the requested permission, then allow access. | "mxr asks for one permission: read, compose and send email. This is gmail.modify." |
| Show the first sync page and its list of other mxr apps. Do not install one. Select **Manage accounts**. | "mxr is ready. Other mxr apps are optional, and mxr installs nothing until I choose it." |
| Search for `subject:mxrdemo`. Open the picnic email, then select **Open** beside its attachment. The Mac app saves the file in Downloads. | "mxr downloads my mail to this computer so that I can read and search it." |
| Star the picnic email and archive the second one. In a test mailbox, also apply a label. Show each change in Gmail. | "I organize mail in mxr, and Gmail shows the same change." |
| Write the fourth email. Press `i` before you type the text. Wait until **Unsaved changes** goes away, then show the draft in Gmail. Go back to mxr and send it. Stay on that page for the 10-second countdown, then show the email in Sent. | "I can write drafts and send mail. This needs the same permission." |
| Move the third email to trash and show it in Gmail's trash. | "mxr can move mail to trash. It cannot delete mail permanently." |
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
