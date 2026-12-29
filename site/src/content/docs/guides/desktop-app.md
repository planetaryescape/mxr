---
title: Desktop app
description: A macOS window for your selected local or paired remote mailbox, with a global new-message shortcut.
---

The Mac app opens the [web app](/guides/web-app/) in its own window.
Press `Control+Option+Command+M` from any app to start a message.
The download includes the mail engine and sound player. You can use it
without Homebrew or a separate CLI install.

To try mxr with sample mail before you sign in, use the
[browser demo](/guides/web-app/#demo-mode-in-the-web-app) with the CLI.

## Install on macOS

<div class="mxr-download-card">
  <p class="mxr-download-card-title">Download mxr for Mac</p>
  <p class="mxr-download-card-sub">Open the .dmg, drag mxr.app into Applications, and sign in to your mailbox.</p>
  <div class="mxr-download-actions">
    <a class="mxr-download-btn-primary" href="https://github.com/planetaryescape/mxr/releases/latest/download/mxr-desktop-aarch64.dmg">Download for Apple silicon</a>
    <a class="mxr-download-btn-secondary" href="https://github.com/planetaryescape/mxr/releases/latest/download/mxr-desktop-x86_64.dmg">Download for Intel Mac</a>
  </div>
  <p class="mxr-download-meta">macOS 13 (Ventura) or later · Signed &amp; notarised · Automatic in-place updates</p>
</div>

You can also install the app with Homebrew.

```bash
brew install --cask planetaryescape/mxr/mxr-desktop
```

## Connect a mailbox

If you already use mxr on this Mac, the app opens your selected mailbox.
If you have no accounts, mxr opens **Set up your email**.

1. Enter your email address and select **Continue**. mxr finds your provider. If it cannot, choose the provider yourself.
2. For Gmail, select **Sign in with Google** and allow access in your browser. [Google shows a warning first](/getting-started/gmail-setup/#sign-in-with-mxrs-google-app).
   For Microsoft 365 or Outlook.com, select **Copy code and open**, then paste the code in your browser.
   For other mail, enter your password and select **Connect**. iCloud Mail, Fastmail and some others need an app password.
3. On **First sync**, select **Open Now** to read mail while mxr syncs. To add another mailbox, select **Manage accounts** and then **Add account**.

## Add more mxr apps

The **First sync** page also lists other mxr apps that this Mac can run. You
do not need them, and mxr installs nothing until you choose it. To see the
list again, open **Settings → Apps**. The list names the computer that gets
the app, which is always the one that runs mxr.

| App | Shown on | What the button does |
| --- | --- | --- |
| [Email To-Dos](/guides/email-todos-app/) | Macs with Apple silicon | mxr downloads the latest release from GitHub, checks it and installs it in Applications |
| [mxr for Raycast](/guides/raycast/) | Macs that have Raycast | Opens the Raycast Store, where you select **Install Extension** |

An app that you already have shows **Installed**. If an install fails, the
list says why and what to do next.

## Find mail and check sync

Press `/` to search across synced mail. Try `is:unread`, then press
`⌘Enter` for the full results. To open the inbox by default, go to
**Settings → Appearance → Home** and choose **Inbox**.

Press `⌘K` and choose **Sync now** to fetch mail from all enabled accounts
that support sync. The **sync** button in the status bar does the same thing.
[Check the last arrivals and sync status](/guides/web-app/#check-for-new-mail)
if a message is missing.

## How the window opens

On launch the app runs `mxr web --session-json --no-open`. For a local
workspace, it starts or reuses the web bridge. For a saved remote connection,
it opens that host over HTTPS and exchanges a single-use code for a browser
session. Its launch page exchanges the code even if a previous session is
still open. The code travels in a form POST, never the launch address. Closing the
window hides it. Select the Dock icon to bring it back. Press `⌘Q` to quit.
Opening a second copy brings the first window forward. The app remembers
the window size and position.

## A paired remote mailbox opens in the same window

Select the host with `mxr connect` and complete host approval before opening
the desktop app. It uses that saved connection and the permissions approved
for it. Upgrade the CLI and desktop app together. Older CLI versions do not
support the session launch handshake.

The host must serve its web app at its configured HTTPS origin. The desktop
app does not start a second local mailbox when the host is unavailable.
Revoking the parent registration also revokes its browser access. To change
workspaces, change the saved connection and quit and reopen the desktop app.
Open tabs and retained drafts stay attached to their original workspace.

## The menu bar

- **mxr** has Settings… (⌘,) and Check for Updates….
- **File** has New Message (⌘N), Sync now and Close Window (⌘W).
- **Edit** has the text commands, Search mail and Filter this list.
- **View** has Command palette (⌘K), Show or hide the assistant (⌘.), Reader
  View, Formatted View, Full-width reader and Toggle Full Screen.
- **Go** has every place and tool, such as Go to Now, Todos and Rules.
- **Message** has Reply, Reply all, Forward, Done, Snooze…, Add to Todos,
  Archive, the move, star, read, unsubscribe and spam commands, Move to Trash
  and Undo last action.
- **Help** has Keyboard help and mxr Documentation.

The menus come from the same key definition as the web app and the TUI. A
command acts on what is open or lit, asks for the same confirmation as its key,
and says so when it has nothing to act on.

On macOS 14 or later, each command shows its key beside its title. `e` means
press `e`. `g i` means press `g`, then `i`. If you change a key in
`keys.toml`, the menu shows the new one the next time the app opens. These
single keys work in the mail window, not while you type. While you type, ⌘Z,
⌘A and the other text shortcuts change the text. When you are not in a text
field, ⌘Z takes back your last mail change, as `u` does.

To give a menu command a shortcut of your own, open **System Settings →
Keyboard → Keyboard Shortcuts → App Shortcuts**, add one for mxr, and type the
command's title exactly as the menu shows it, such as `Archive` or
`Go to Inbox`. The title stays the same when you change the action's keys.

## The Dock badge

The badge on the Dock icon counts the people who are waiting for you and the
to-dos that are due now, for all accounts. It is the same number as **Now** in
the sidebar. There is no badge when nothing needs you. The app refreshes the
count every minute, when the window takes focus, and after changes in the web
app, so it stays current while the window is closed.

## The title bar

The window has no separate title bar. Drag the top of the window to move it,
and double-click there to zoom or minimise, as set in **System Settings →
Desktop & Dock**. If a remote host runs an older mxr web app, the window shows
the standard title bar instead.

## Text size

**View → Zoom In** (⌘+) and **Zoom Out** (⌘−) change text, icons and rows
together, from 80% to 200%. **Actual Size** (⌘0) goes back to 100%. The app
keeps the size when you open it again.

## New message from anywhere

Press Control+Option+Command+M in any app. mxr comes forward and opens a new
message over whatever you were looking at, so closing it with Esc puts you
back where you were.

You can pick another shortcut in **Settings → Keyboard**, beside **New message from any app**. Use at least two of Control,
Option, Shift and Command. mxr keeps your choice when you quit. If another app
already has the shortcut, mxr says so and keeps the old one.

You can also set `MXR_DESKTOP_SHORTCUT` before launching, for example
`MXR_DESKTOP_SHORTCUT=super+shift+m`. A shortcut that you pick in the app wins.

## Automatic updates

At startup, mxr checks `latest.json` on GitHub Releases. It downloads and
installs signed updates in the background. To check at any time, select
**mxr → Check for Updates…**.

mxr never restarts on its own. When an update is installed, select **Restart
now** to use it, or **Later** to keep working. If you have a draft open, mxr
saves it before the restart. If it cannot save the draft, it does not restart.
To see the choice again after **Later**, select **Check for Updates…**. You can
also quit with `⌘Q` and reopen the app. Closing the window only hides it.

After the restart, mxr says which version is running.

If you installed via Homebrew, you can also update with `brew upgrade --cask mxr-desktop`.

## When mxr cannot start

If mxr cannot find the mail engine, select **Download mxr** to reinstall the app.
If the engine fails to start or takes longer than 15 seconds, select **Try again**.
If it still fails, select **Get help** to open the [troubleshooting guide](/troubleshooting/).
If mxr stops after the window opens, a strip above the page says so. Select
**Start mxr**. The page stays where it is, and text you typed stays too. If mxr
does not start, the strip says what to do next. For a paired remote mailbox,
start mxr on its host instead. See [what still works while mxr is stopped](/guides/web-app/#when-mxr-is-unavailable).

## Links, attachments and safety

The window only shows the web app it got from `mxr web` and its own down
page. Links to other sites open in your default browser. Attachments you
download save to your Downloads folder, and an existing file is never
overwritten. When you download several attachments together, one toast
summarises the group (for example `3 attachments downloaded`, naming up to two
files and how many more finished). The app grants no Tauri commands to any
page. The web app can ask the shell for a few fixed things, such as moving the
window, changing the new-message shortcut, refreshing the Dock badge, or
starting mxr. The mail it shows cannot.

## Still works in a browser

`mxr web` opens the selected local or remote app in a browser. Local mail
uses `http://mxr.localhost:42829` by default. A paired remote connection uses its host
origin and prompts for the single-use code printed by the CLI. The app is
installable as a PWA if you prefer that to the desktop app.

## Build the Mac app from source

From the repository root, run the following commands.

```bash
cd clients/desktop
npm ci --ignore-scripts
npx tauri build --bundles app
```

To choose the engine, set `MXR_BIN` to the absolute path of an executable
`mxr` binary before launch. Otherwise, the app looks for the bundled
`mxr-engine`, then for `mxr` on `PATH`, in `/opt/homebrew/bin`,
`/usr/local/bin`, `~/.cargo/bin` and `~/.local/bin`, in that order.

Public releases require Developer ID signing, Apple notarisation, stapling
and Gatekeeper approval. Manual test runs of `desktop.yml` can produce
unsigned or unnotarised builds. Check the workflow summary before you use one.

Each release includes versioned and stable disk images for both Mac
architectures, such as `mxr-desktop-<version>-aarch64.dmg` and
`mxr-desktop-aarch64.dmg`. For Intel, replace `aarch64` with `x86_64`.
The updater uses `latest.json`, the `.app.tar.gz` archives and their `.sig` files.
