---
title: Raycast
description: Check mail with three Raycast widgets and use ten commands to read, reply, browse calendar events and sync through a local or paired remote mxr daemon.
---

Open Raycast to see which conversations need you and which tasks are due. Use the
[widgets](#add-widgets-to-root-search) for a quick check or run a
[command](#what-each-command-shows) to read, reply, search or sync.

The extension reads mail and sends your actions through the local daemon’s HTTP bridge, or through the private HTTPS gateway selected by `mxr connect`. Raycast remembers your reading pane preference for each command. The commands keep messages, lists and sign-in codes out of Raycast’s persistent cache. Raycast saves the last card for each widget.

## What you need

- macOS, [Raycast](https://www.raycast.com/) and [mxr](/getting-started/install/).
- Either a local daemon with its HTTP bridge enabled (on by default), or a host paired with `mxr connect`.

## Use a remote mxr host

If your canonical mxr daemon runs on another computer (for example, a Linux desktop behind Tailscale Serve), pair your Mac with `mxr connect` as described in the [remote mailbox guide](/guides/remote-mailbox/).

- Raycast reads `client-connection.json` from the configured **mxr Data Directory**, `MXR_CONFIG_DIR`, or `~/Library/Application Support/mxr`. No separate URL or token preference is needed, and no local mxr daemon needs to run on your Mac.
- Default read-only pairings (`mail_read`) support Inbox, search, thread reading, modes and widgets. Actions that need extra permissions report the missing `--allow-triage`, `--allow-send` or `--allow-ai` flag.
- An unrelated local mxr daemon does not override a selected remote mailbox. Raycast uses a local bridge shortcut only when that local daemon proves it owns the saved `workspace_id` and `recovery_generation`.
- Each active command pins its target and checks the saved selection generation. If you switch connections with `mxr connect`, close and reopen the command so mail and drafts stay in their original workspace.
- Bare `mxr serve` serves Raycast API calls with paired bearer authentication. Pass `--public-origin` to `mxr serve` if you also want **Open in mxr** to open the hosted web app in your browser.
- Remote connections, overdue task highlighting, the side-by-side reply editor (`raycast/extensions#35609`), the Terminal Mail Primitive icon (`raycast/extensions#35648`), and the `mxr-sdk` client with Application Support profile pinning (`raycast/extensions#35830`) are published in the public [Raycast Store](https://www.raycast.com/bhekanik/mxr). If your installed Store extension targets only `127.0.0.1` or lacks the **Reply Editor** preference, update it from the Raycast Store.

## Install from the Raycast Store

If you already use mxr on this Mac, **Settings → Apps** in mxr has a button that
opens the store page.

1. Open [mxr in the Raycast Store](https://www.raycast.com/bhekanik/mxr) and click
   **Install Extension**.
2. Open the mxr Mac app. If you use the CLI, run `mxr status` in Terminal.
   It starts the local daemon if needed and shows the sync status.
3. Run **Inbox** in Raycast to search your mail. If you haven’t connected
   an account, [try sample mail](#try-sample-mail).

## Try sample mail

If you only have the Mac app, [install the mxr CLI](/getting-started/install/#command-line-macos-and-linux)
before running these commands in Terminal.

1. Run `mxr demo --messages 2000 --no-tui`. If you already have a demo, check
   `mxr demo status` first. Changing its size resets the sample mail.
2. In Raycast, note the current **mxr Data Directory**. Run
   `mxr demo status` and set the preference to the folder on the
   `data` line. Raycast uses its own folder even when the CLI is in demo mode.
3. Open **Inbox** and search for `from:notifications@github.com subject:failed`.
   Press **⌘D** and use the arrows to read both GitHub alerts.
4. When you finish, run `mxr demo stop` and restore the previous folder.
   If the field was blank, clear it.

## Add widgets to Root Search

In Raycast 2.16 or later, run **Manage Widgets**. Under **Add Widgets**,
pick one or more widgets and click **Done**. Open Raycast with the search bar
empty to see them.

| Widget | What it shows | When you click a row |
| --- | --- | --- |
| Mail Overview | Counts for Your Turn, tasks due soon and messages in the latest digest | Raycast opens Messages, Todos or Notices |
| Your Turn | Up to three conversations from Now, each with a message time | Now selects the conversation |
| Due Soon | When to act on up to three tasks from Now | Now selects the task |

Click a row or select the widget and press **⌘1**, **⌘2** or **⌘3**.
Selecting a row leaves unread mail unread and tasks open.

For a reply or a new sender, **Your Turn** shows when their message arrived.
If you’re waiting for a reply, it shows when you last wrote.

During the first scan, an empty widget says **Sorting mail**. As results
arrive, **Mail Overview** shows counts for some rows and **Sorting** for
the rest. A zero means mxr finished the scan and found no matches for that row.

The widgets read [Now](/guides/your-day/) across all accounts when you open
Raycast. While the cards stay visible, they check the daemon every 20 seconds.
To check again, select a widget and press **⌘K** then **Refresh**. If mail
is unavailable, start mxr, check the data folder and choose **Retry**.

[Raycast saves the last card to disk](https://developers.raycast.com/widgets/lifecycle#caching).
By default, the cards hide names, subjects and task titles. To show names
in **Your Turn** or task titles in **Due Soon**, press **⌘K**, choose
**Configure Widget** and turn on the detail you want. Raycast saves any
details you show. [See all three widgets with sample mail](https://github.com/planetaryescape/mxr/blob/main/clients/raycast/media/widgets.jpg).

## Opening Raycast syncs your mail

When you open Raycast, the daemon starts a sync for every enabled account.
You do not need a widget, and the daemon does not read your Raycast shortcut.

- The extension must be installed. The daemon looks for it every five minutes.
- The daemon starts one sync at most every ten seconds.
- An account that waits after a failed sync keeps its wait. **Sync Now** tries
  it at once.

The daemon asks macOS once a second which windows are on the screen. It uses
only the app name, the window number and the window level. macOS asks for no
permission for this, and the daemon cannot see window titles or your keys.

## What each command shows

| Command | Sections | Actions |
|---|---|---|
| Now | Needs Attention, People, Due Soon, Notices, Newsletters, Coming Up, Everything Else in Inbox | Read, Reply, Dismiss Alert, Done Here, Tick Off, Open in mxr, Sync Now |
| Inbox | Every inbox conversation, newest first | Read, Reply, Open in mxr, Sync Now |
| Copy Latest Code | No window | Copies the newest current one-time code |
| Sync Now | No window | Syncs every enabled mail account and reports the result in the HUD |
| Messages | Your Turn, Pinned, Recent, Quiet | Read, Reply, Reply All (groups), Done Here, Filter (⌘F), Open in mxr, Sync Now |
| Todos | Now, each coming week, Whenever, Later | Tick Off, Read Source Email, Open in mxr, Open Source Email in mxr, Review Completion and Read Evidence Email when evidence appears, Sync Now |
| Notices | Needs a Look, Changed, Routine, Arriving for Next Cut | Copy Code, Read, Done Here, Let Go of This Digest, Open Link, Open in mxr, Sync Now |
| Newsletters | The edition's bands, then Later | Read, Read in mxr, Open Original, Save for Later, Let Go, Sync Now |
| Records | Records | Read Source Email, Open in mxr, Copy Reference, Sync Now |
| Calendar | Calendar Invites, Detected Events | Read Source Email, Save .ics to Downloads, Copy .ics, Open Event Link, Copy Reference, Open Invites in mxr, Sync Now |

Shortcuts are Cmd plus the letter the same action has in the TUI and the
web app, so Done Here is ⌘E, Save for Later ⌘B, Mark as Unread ⌘⇧U and Let
Go of This Digest ⌘⇧E. Raycast's own keys stay where Raycast has one: ⌘Z
undoes, ⌘⇧C copies, ⌘. pins, Reply All is ⌘⇧R because ⌘A selects the
search text, and Sync Now is ⌘⇧S. `mxr keys --client web` lists the letters. ⌘D shows the reading
pane, which only Raycast has. Every action is also in the ⌘K action panel.

Each row shows who it is from as initials, in a colour picked from them.
mxr draws the initials on your Mac, so no sender's name or address goes to
any other service.

Rows also carry what needs your eye: Overdue on a person past your usual
reply pace, overdue tasks sorted first with a red alarm icon and red due-date tag
across Now, Todos and the Due Soon widget, a ring on a Newsletters item you have started, and an icon for each
kind of record.

## Read beside the list

⌘D shows the reading pane in Inbox, Messages, Notices and Newsletters. It puts
the newest message of the selected conversation beside the list, with who it
is from, who it went to, when it arrived and which account it is in. Press ⌘D
again to hide it. Each command remembers whether its pane is open.

The pane marks nothing read, so you can look through mail and leave it unread.
It loads only the selected conversation, and Raycast keeps no copy of it. An
Notices line with no email behind it, such as a parcel tracker, shows only
its summary.

Rows show when mail arrived: the time today, "Yesterday 14:32", the weekday
within a week, then the date. The tooltip has the full date.

In Todos, the received date sits beside the task's timing label. If mxr sees
the source email leave your inbox, the row also shows when mxr saw it.
Use **Tick Off** to close a task you finished.

If a later email offers proof of completion, the row says **Completion evidence**.
Choose **Review Completion** to read the quote. Choose **Complete** if the
quote matches the task. Use **Undo** on the confirmation toast to reopen it.

The Inbox loads a page at a time as you scroll.

A list asks the daemon for mail when you open it and every 20 seconds
while it stays open. If the first request fails, **Try Again** reloads
the list after you start mxr. The Inbox pauses refreshes once you
scroll past its first page, since reloading starts it from the top again.
When a list looks out of date, run Sync Now (⌘⇧S or in the ⌘K action panel).
You can also run the standalone Sync Now command from Raycast without opening a
list. Raycast asks the daemon to sync every enabled account. The view where you
ran Sync Now reloads, with its reading pane, as accounts finish. Other open views
pick up the new mail on their next 20-second refresh, except an Inbox scrolled
past its first page, which waits until you reopen it or run Sync Now there. The
standalone command does not reload any view. If a sync takes longer than 30
seconds, the daemon finishes it in the background.

The daemon keeps ready-made views of what you read recently, so those reads
are usually instant. Any change to stored mail, your own actions included,
makes the next read build afresh, and a view built while a sync was still
writing is replaced as soon as that write finishes, so a list never misses
mail the daemon has stored. A view more than a minute old is also built
afresh. The daemon renews active views before that expiry. Rebuild time
depends on the view and the mailbox. An open list keeps showing its
current results during a refresh.
See [mode-response caching](/guides/observability/#why-a-second-mxr-now-is-instant).
Reads never count as a Newsletters visit or mark Notices seen.

## Read a conversation

Read (Enter on most rows) opens the conversation in Raycast, newest message
first, with who it is from and to and when it arrived. A side panel names the
account, the conversation's labels and folders, and each attachment with its
size. Long quoted history and
signatures fold the way they do in the web reader. HTML-only mail is shown as
text, with images left out, so opening it never loads a sender's tracking
pixel. As in the web app, the conversation is marked read once it has been
open a moment; Mark as Unread (⌘⇧U) puts it back. Reply (⌘R), Reply All
(⌘⇧R), Open in mxr (⌘O), and Sync Now (⌘⇧S) work from the reader too.

## Copy a one-time code

Give **Copy Latest Code** a hotkey in Raycast's settings. Press it, then
paste the code into the sign-in page. Raycast shows the sender and adds the
host if it differs from the sender name. The notification can read
"Copied code from Google (accounts.google.com)". Raycast excludes the code
from its own clipboard history.

Raycast refreshes your enabled mail accounts. If the newest current code
is from the last 30 seconds, Raycast can copy it as soon as its account
finishes syncing. Raycast waits up to 30 seconds. If the refresh takes
longer, run the command again while mxr finishes syncing.

mxr finds codes by the same rules as `mxr code`. See
[Notices](/guides/notices/#copy-a-one-time-code) for what counts. In Notices,
a row with a code shows it and offers Copy Code first. When you read a
sign-in email, you can use Copy Code while the code still works.
Keep mxr up to date so this command can refresh mail before reading codes.

## Search and filter by account

Every list command has an account filter in the search bar; press ⌘P to open it.
Each command remembers its choice, and All Accounts is the default. While a
list covers every account, each row carries a coloured tag with the account's
short name (its key in the config, such as `work`); the tooltip has the
address.

Typing in a mode command does two things. It narrows that mode's own rows,
and below them, under All Mail, it lists every conversation in the mailbox
that mxr's search finds, in the chosen account. In the Inbox command, typing
replaces the inbox with those results. Search runs through the daemon's
index with the same query language as `mxr search`, so `from:`, `to:`,
`subject:`, `is:unread`, `has:attachment`, `after:` and quoted phrases all
work; see [Search](/guides/search/). `from:` takes a whole address
(`from:support@example.com`), not part of one; plain words match
sender names.

## Every change is previewed

Done Here, Tick Off, Let Go and Save for Later each ask the daemon for a dry
run first and show what it says will change, for example "Would change 1
to-do (ticked off). Nothing changed yet." Nothing happens until you confirm.
Changes the daemon can undo get an Undo button (⌘Z) on the toast that
follows. Anything the daemon could not change is listed, in the dialog and
on the toast, instead of being reported as done.

## Reply

Press **⌘R** to reply or **⌘⇧R** to reply to everyone in a conversation.
By default, replies open in a side-by-side Mac window. If your installed
extension does not show a **Reply Editor** preference, update **mxr** in the
Raycast Store to get it.

The side-by-side editor opens in a resizable Mac window. Write on the left.
Check the recipients, sending address, subject and original message on the
right. Select text and press **⌘B** for bold or **⌘I** for italic.

Press **Esc** to keep your text in the Raycast form. Press **⌘⇧E** or choose
**Write Side by Side** in **⌘K** to reopen the window. To start in the form
every time, set **Reply Editor** to **Raycast Form** in the extension preferences.

In the form, press **⌘D** to preview your reply. Press **⌘D** again to keep
writing. If the original is missing, choose **Reload Original Message** in
**⌘K**. Viewing the original leaves it unread and keeps it out of the reply.

### Check a suggested draft

Choose **Draft for Me** in **⌘K** and pick a model. Raycast sends your text
and the choice of Reply or Reply All to mxr’s writing help.
It opens a proof showing additions in bold, removals
struck through and unanswered details in inline code. The metadata says which
model ran, whether it used your writing history, which voice samples it used,
which of your sentences changed and what details remain open. Each Voice
example link opens the cited email in the daemon's web app. The Voice samples count
includes only examples that fit the prompt, and reads None when none were used. Your form text
stays as written until you accept. Accept replaces only that text region and
keeps a signature or forwarded message below it; Retry (⌘R) repeats the same
text and action, **Try Again with Another Model** retries with another
catalogue model,
Revise with Note applies a note to the shown proof, and
Escape keeps your text. Gaps block sending and cannot be overridden. If the
form changes while a proof is being prepared, that proof cannot be accepted.

### Send or keep the reply

Press **⌘↩** in either editor to send. The mxr daemon checks the reply before sending it.

- If the check finds no issues, Raycast schedules the reply for 10 seconds
  from now. The daemon checks for scheduled replies once a minute, so the
  reply can go out later. You can close Raycast while you wait. Choose
  **Undo Send** in the notification to keep the reply as a draft. Once the
  daemon starts sending, you can no longer undo it.
- Warnings are listed before the reply is scheduled.
- A reply the check would block is only sent if you choose Send Anyway. That
  send goes immediately, because a scheduled send is checked again when it
  fires and cannot carry the override, so there is no undo for it.

If you edit the reply while it is being checked, nothing is sent; send again
to check what is on screen. Leaving the form without sending throws the draft
away. Open in mxr (⌘O) on the form saves what you have written as an mxr draft
and opens it in the web composer.

## Open in mxr

Open in mxr opens the web app at the same place: a conversation, a person, a to-do, a Newsletters item or a mode. For a local daemon, the page signs itself in from the loopback bridge, so the link carries no token. For a paired remote host, Open in mxr opens the selected HTTPS origin (which needs `mxr serve --public-origin` and a browser session from `mxr web`).

## Settings

Leave **mxr Data Directory** blank to use `MXR_CONFIG_DIR` when set, or `~/Library/Application Support/mxr`. An empty preference stays on `~/Library/Application Support/mxr`. It does not fall back to `~/.config/mxr` or guess port `42829` when `bridge-port` is missing, and reports that mxr is not running instead. For a custom profile, choose the folder that holds `client-connection.json` or `bridge-port`.

If a saved remote connection is invalid, revoked, expired, unreachable or points at a changed workspace, the command stops with an actionable error instead of falling back to a local daemon. If you change **mxr Data Directory** while a command is opening or running, waiting requests stop and ask you to reopen the command. For an unpaired custom folder with no valid `bridge-port` file, the command stops and asks you to check the folder. If the local token file is missing or out of date, the extension asks the local daemon for a fresh token.

## Install from source

To work on the extension, use Node.js 24 and follow the
[development guide](https://github.com/planetaryescape/mxr/blob/main/clients/raycast/DEVELOPMENT.md)
to install the dependencies. Run `npm run dev` in `clients/raycast` to import
the commands and widgets into Raycast. They stay in Raycast after you stop
the development server.

## See also

- [Remote mailbox](/guides/remote-mailbox/) for pairing a Mac with a hosted mxr daemon over private HTTPS
- [Keybindings](/reference/keybindings/) for the shared shortcut definition across TUI, web, and Raycast
- [Search](/guides/search/) for the query syntax supported in Inbox and mode commands
- [Notices](/guides/notices/#copy-a-one-time-code) for one-time code detection rules
- [Compose](/guides/compose/) for Draft for Me proofs and scheduled-send safety checks
- [Observability](/guides/observability/#why-a-second-mxr-now-is-instant) for how mode-response caching refreshes after sync
