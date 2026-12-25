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

- **View** includes Command palette (⌘K), Show or hide the assistant (⌘.),
  Keyboard help and Enter Full Screen.
- **Go** includes Go to Now, Todos, Go to Inbox, Go to Trash, Rules,
  Settings and Diagnostics.
- **Message** includes Reply, Reply all, Forward, Archive, Not now…, Move to…, Move
  to label…, Star or unstar, Mark read, Mark unread and Move to Trash.

The menus come from the same key definition as the web app and the TUI, and
a command does exactly what its key does. It acts on what is open or lit, asks
for the same confirmation, and says so when it has nothing to act on there.
Only the palette and the assistant have menu shortcuts. The single keys (`e`,
`r`, `g i`) work in the window as they do in a browser, and the Edit menu keeps
⌘Z, ⌘A and the other text shortcuts for typing.

To give a menu command a shortcut of your own, open **System Settings →
Keyboard → Keyboard Shortcuts → App Shortcuts**, add one for mxr, and type the
command's title exactly as the menu shows it, such as `Archive` or
`Go to Inbox`. Each title is the action's name in the key definition, so it
stays the same when you change the action's keys.

## New message from anywhere

Press Control+Option+Command+M in any app. mxr comes forward and opens a new
message over whatever you were looking at, so closing it with Esc puts you
back where you were.

To pick another key, set `MXR_DESKTOP_SHORTCUT` before launching, for
example `MXR_DESKTOP_SHORTCUT=super+shift+m`. If the combination is taken by
another app, the window still works without it.

## Automatic updates

At startup, mxr checks `latest.json` on GitHub Releases. It downloads and
installs signed updates in the background. Select **Restart mxr** to use
the new version, or quit with `⌘Q` and reopen the app later. Closing the
window only hides it.

To check manually, select **mxr → Check for Updates…**. If an update is
available, mxr installs it and restarts immediately.

If you installed via Homebrew, you can also update with `brew upgrade --cask mxr-desktop`.

## When mxr cannot start

If mxr cannot find the mail engine, select **Download mxr** to reinstall the app.
If the engine fails to start or takes longer than 15 seconds, select **Try again**.
If it still fails, select **Get help** to open the [troubleshooting guide](/troubleshooting/).
If the daemon stops after the window opens, the [offline banner](/guides/web-app/#when-mxr-is-unavailable)
shows how to restart it.

## Links, attachments and safety

The window only shows the web app it got from `mxr web` and its own down
page. Links to other sites open in your default browser. Attachments you
download save to your Downloads folder, and an existing file is never
overwritten. The app grants no Tauri commands to any page, so the web app and
the mail it renders can't call into the shell.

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
