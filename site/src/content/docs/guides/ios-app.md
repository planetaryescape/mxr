---
title: Use mxr on iPhone
description: Connect the native iOS app to your mxr server, enable APNs push alerts, and share mail into Compose.
---

Connect the native iOS app to your `mxr serve` gateway so you can read, search offline, compose with attachments, share files from other apps, and receive incoming-mail alerts on your phone.

## Connect your iPhone to mxr serve

First set up a private HTTPS proxy (such as Tailscale Serve) that forwards to `127.0.0.1:18741`, following the [remote mailbox guide](/guides/remote-mailbox/). `--public-origin` tells the gateway which HTTPS origin to expect; it does not bind TLS itself, so keep the gateway bound to loopback.

Start the remote gateway on the host that owns your mailbox using the exact HTTPS origin printed by your private proxy:

```bash
mxr serve --foreground --listen 127.0.0.1:18741 \
  --public-origin https://mail-host.example-tailnet.ts.net:8443 --dry-run --format json
mxr serve --foreground --listen 127.0.0.1:18741 \
  --public-origin https://mail-host.example-tailnet.ts.net:8443
```

In a second terminal on the host, create a reusable access key for your phone:

```bash
mxr serve key create --name "iPhone" --format json
```

What you get: a JSON object with the new `client_id` and `access_key` (`client_id:64-hex-secret`). Open the iOS app, enter your server's HTTPS URL, and paste the access key. If you prefer device pairing instead of an access key, request pairing from the phone, inspect the pending challenge on the host, and approve it dry-run first:

```bash
mxr serve pair list --format json
mxr serve pair approve REQUEST_ID --dry-run --format json
mxr serve pair approve REQUEST_ID --confirm --format json
```

The app saves your server URL and access key in this iPhone's keychain. They can be read after the first unlock following a restart, so background checks still run while the phone is locked. They do not move to a new phone through iCloud Keychain or a backup, so give each phone its own key or pairing. If the key cannot be saved when you first sign in or pair, the app shows the error and you stay signed out. The server can later change the saved details, for example after it recovers its mail store. If the phone cannot save that change, the app keeps you signed in and tries the save again on the next refresh. Signing out deletes the saved key from the phone.

To try the app without connecting a server, tap **Try with sample mail** on the welcome screen. The sample mail is fictional and sends no email. To leave it, tap **Boxes** → **Connect your server** → **Leave and connect**. Changes you made to the sample mail are lost.

## Open Inbox by date

Tap **Boxes** between Search and Compose, then tap **Edit**. You can also open **Inbox and Boxes** from Settings or the **More** menu on your starting Inbox.

- Turn off **Show mail modes** to open Inbox with the newest conversations first. Boxes starts with your mailboxes. Turn modes back on to restore your previous layout.
- To keep the modes in Boxes and start with the newest conversations, leave **Show mail modes** on and select **By date**. Select **By person** to return to the grouped Inbox.
- Tap **Put Inbox first** to place Inbox above People and To do. You can also drag the rows into any order. The first six appear as tiles. The last appears at the top of Mailboxes. Tap **Reset order** to restore the original order.

These settings apply to this device. They leave your mail, server rules and other devices unchanged.

## Read and reply from Inbox

In **By date**, each conversation shows the latest sender, the subject and a preview on separate lines. A dot marks unread mail. Today’s messages show the time they arrived. Pull down to sync. Tap the Inbox heading to check sync status. If new senders are waiting, you can review them in **More → Screen new senders**.

Tap the star beside a preview to save the conversation in **Boxes → Starred**. Tap it again to remove the star. These actions require permission to manage mail.

To hide message previews, turn off **Show snippet in Inbox** in Settings. Choose **Comfortable** under **Density** for a longer preview.

By default, **Needs attention** appears at the top of the home view whenever
high-stakes mail breaks through from any mode. Touch and hold a breakthrough
row and choose **Dismiss alert** to clear the alert without archiving the
email. **Your turn** follows with people waiting for a reply. Tap a name to
open the conversation. If you have several conversations with that person, tap
the subject to switch between them.

Below the mode bundles, **Needs sorting** surfaces emails with uncertain
placements so you can file them directly, and **Everything else in Inbox**
counts unread inbox mail outside the visible mode rows so nothing disappears
silently. In **Boxes** → **Updates**, post-cut arrivals sit below the digest
as tappable rows before the next cut, and in **Boxes** → **To do**, undated
tasks stay visible alongside a **Catch up** sheet for older items.

- Type below the message for a quick reply. Tap the expand button to keep writing in the full composer, change recipients or attach files.
- Close the composer to keep the reply and its uploaded files. Open the conversation to resume it.
- If you switch between **Reply** and **Reply all** on a saved draft, check who will get the message. Choose **Edit recipients** or **Keep draft recipients**.
- Tap a recipient to edit the address. **Next** moves through the visible recipient fields, the subject and the message.
- Tap a file to preview it. Touch and hold the file to share it or save it to Files.
- With modes on, tap **Move** to move one message. Touch and hold **Move** to change where mail from that sender goes.

You can [write a reply offline](#read-mail-offline). When you reconnect, mxr checks the recipients before it sends the message or uploads a file.

If mxr finds another reply with text, files or Bcc addresses, it keeps your phone’s reply separate. Check the other reply in **Drafts** before you try again.

If a save fails, open the draft again on your iPhone to keep editing your copy. If the server draft has also changed, copy any text you want to keep before you choose **More** → **Discard phone copy**. Open **Drafts** again to see the server version.

Tap a sign-in code in Inbox or Updates to copy it. The code stays on this iPhone. It leaves the clipboard after three minutes or when the code expires, whichever comes first.

**Search** opens the keyboard. When offline, mxr searches the mail saved on this iPhone. Use **Boxes** between Search and Compose to switch lists.

## Open any mailbox from Boxes

Tap **Boxes** → **Inbox** to see conversations by date.

The default layout puts these lists in **Boxes**. [Edit Boxes](#open-inbox-by-date) to change the order or hide the mode tiles.

| Section | Lists |
|---|---|
| Top tiles | People, To do, Updates, Reading, Archive, Arrivals |
| **Ask** | Ask a question about your mail |
| **Mailboxes** | Inbox, Starred, Snoozed, Reply later, Drafts, Sent, All mail, Spam, Trash, Subscriptions |
| **Categories**, **Labels**, **Saved searches** | Shown when your accounts have them |
| **More** | Owed, Focus, Promises, Deliveries, Activity, Analytics |
| **You** | Accounts, Rules, Settings |

Sent, Spam and Trash show when your account has those folders.

Some mailboxes have their own swipe:

- **Drafts**: tap a draft to open it in the composer. Swipe left and choose **Discard draft** to delete it. A draft that another device changed shows **Changed elsewhere**. A scheduled draft shows when it sends.
- **Snoozed**: swipe left to **Wake now**.
- **Reply later**: swipe left to **Done**.
- **Trash** has no swipes.

## Enable instant push notifications (APNs)

Without APNs credentials on your host, the iOS app still checks for new messages, due items, and sign-in codes in the background using `BGAppRefreshTask`. To receive instant APNs push alerts when mail arrives, set the APNs environment variables on the host running `mxr serve`:

```bash
export MXR_APNS_KEY_PATH="$HOME/.config/mxr/apns-auth-key.p8"
export MXR_APNS_KEY_ID="ABC123DEF4"
export MXR_APNS_TEAM_ID="TEAM123456"
export MXR_APNS_TOPIC="xyz.planetaryescape.Mxr"
export MXR_APNS_DEVICES_PATH="$HOME/.local/share/mxr/remote-push-devices.json"
chmod 600 "$MXR_APNS_KEY_PATH"
```

Restart your gateway service after setting those variables, then allow notifications in the iOS app. When the app registers with `POST /api/v1/remote/push/register`, the gateway writes the token to `$MXR_APNS_DEVICES_PATH` (default: `remote-push-devices.json` beside the daemon socket) with `0600` permissions. Check the stored registration on the host:

```bash
jq '.[] | {client_id, bundle_id, sandbox, updated_at}' "$MXR_APNS_DEVICES_PATH"
```

What you get: one JSON entry per registered device showing the `client_id`, `bundle_id`, `sandbox` flag, and last update timestamp. Per-device notification filters sync through `GET` and `POST /api/v1/remote/push/preferences`: new and legacy devices default to people, to-dos, and **Important mail** (high-stakes breakthroughs from any mode), while sign-in codes, updates, reading, and other mail stay off until you turn them on in **Boxes** → **Settings** → **Notifications**. The gateway dispatches APNs alerts for four daemon events and deduplicates per device and message so one email does not alert twice:

| Daemon event | Notification | Deep link |
|---|---|---|
| `ImportantBreakthrough` | `Important: <sender>` with subject and reason | `mxr://thread/<thread_id>` |
| `NewMessages` (1 message) | Sender name and subject or snippet | `mxr://thread/<thread_id>` |
| `NewMessages` (multiple) | Count and latest sender/subject | `mxr://now` |
| `MessageUnsnoozed` | Snoozed message returned | `mxr://now` |
| `ReminderTriggered` | Waiting for reply | `mxr://messages` |

:::note[Revoking or unregistering a phone]
Signing out in the iOS app calls `DELETE /api/v1/remote/push/register` for that client's device token. Revoking a client on the host with `mxr serve clients revoke CLIENT_ID --dry-run` and `--confirm` stops all future API access from that phone.
:::

## Share from other apps and attach files

The iOS app embeds `MxrShareExtension` (`xyz.planetaryescape.Mxr.ShareExtension`), which shares App Group `group.xyz.planetaryescape.Mxr` with the main app.

1. From Safari, Photos, Files, or any app with the iOS Share Sheet, choose **mxr**.
2. `MxrShareExtension` stages the shared text, links, photos, videos, PDFs, or files in the App Group container and opens the main app at `mxr://share/<id>` directly in Compose.
3. Inside Compose, tap **Attach** to add files from **Choose files**, **Photo & video library**, or **Take photo**. Each attachment uploads in three SHA-256 verified steps before the draft saves or sends.

Verify custom URL handling on a booted simulator:

```bash
xcrun simctl openurl booted "mxr://compose"
```

What you get: the app comes to the foreground and opens a new Compose sheet. The app handles these links:

| Link | Opens |
|---|---|
| `mxr://compose` | A new message |
| `mailto:name@example.com?subject=Hi&body=Text` | A new message with the address, subject and body filled in |
| `mxr://now` or `mxr://inbox` | Inbox in your chosen layout |
| `mxr://messages` | People |
| `mxr://todos` or `mxr://todo` | To do |
| `mxr://reading` | Reading |
| `mxr://search` | Search |
| `mxr://thread/<thread_id>` | One conversation |
| `mxr://share/<id>` | Compose with an item shared from another app |

Before you connect a server or open the sample mail, the app ignores these links. A shared item waits and opens in Compose after you connect.

## Choose your swipes and select many messages

To change what a swipe does, tap **Boxes** in the bottom bar, then **Settings**. Under **Triage and compose**, set the four pickers in **Swipes on mail rows** and **Swipes on person rows**: **Right, short**, **Right, long**, **Left, short** and **Left, long**.

| Rows | Where they show | Verbs | Default (right short, right long, left short, left long) |
|---|---|---|---|
| Mail rows | Inbox, Starred, All mail, Sent, Spam, labels, categories, saved searches and server search results | Mark read or unread, Star, Done here, Snooze | Mark read or unread, Star, Done here, Snooze |
| Person rows | People and the Inbox home | Mark read or unread, Pin, Done here, Reply later | Mark read or unread, Pin, Done here, Reply later |

Each verb works once per row. If you pick a verb for two slots, only the first slot (right short, right long, left short, then left long) keeps it. If a short slot is **None**, that side's long verb moves to the short swipe. Search results from the phone's offline index have no swipes.

In **Inbox by date**, tap the sender’s initials to select a conversation without opening it. Tap other rows to add them. Tap **Done** to cancel.

To select a range in a mailbox, put two fingers on the first row and drag up or down. Rows you already selected stay selected. You can also tap **More → Select**. Selection requires permission to manage mail. Drafts, Snoozed and Reply later have no selection mode.

## Read newsletters and send to Marginalia

Open **Boxes** → **Reading** to switch between **Tonight** and **Later**, filter by reading time (**Any time**, **3 min**, **5 min**, **10 min**, **15+ min**), or search by keyword or topic.

To read an issue in [Marginalia](/guides/marginalia/), open the item or touch and hold its row and choose **Send to Marginalia**. Sending keeps you in mxr and updates the button to **Open in Marginalia** while marking the row **In Marginalia**; choose **Open in Marginalia** afterward to open the article.

## Read mail offline

mxr saves a separate Inbox list for **All accounts** and each account you open. If you switch accounts offline, you see that account’s last saved list. Open it once while connected to save it.

After each refresh on Wi-Fi, mxr saves up to 50 conversations from Inbox, People and To do, in that order. It skips a conversation that is already saved and up to date. It skips this step on cellular, in Low Data Mode and on hotspots that iOS marks as expensive. You can read the saved conversations offline. Changes you make with **Done**, **Archive** or **To do** sync when you reconnect.

When you reply offline, mxr suggests addresses from the saved message. If a mailing list or support desk asks for replies at a different address in its Reply-To header, mxr suggests that address, the same as your server. A conversation saved by an older version of the app does not include Reply-To, so mxr suggests the sender. mxr saves the conversation again when you open it while connected or when a new message arrives.

Once you reconnect, tap **Send** or attach a file. If the server suggests different recipients, compare the two lists and choose **Use server list** or **Keep my list**. Your Bcc addresses stay the same. Tap **Send** again or retry the upload.

## Build and test from source

Use macOS with Xcode 26 or later and `xcodegen`. Choose a dedicated simulator because the UI tests clear the app’s saved credentials on it. Substitute the name of your simulator in the command.

```bash
cd clients/ios
xcodegen generate
xcodebuild test -project Mxr.xcodeproj -scheme Mxr \
  -destination 'platform=iOS Simulator,name=iPhone 18 Pro' \
  -jobs 5 -parallel-testing-enabled NO \
  CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM= \
  PROVISIONING_PROFILE_SPECIFIER= SWIFT_TREAT_WARNINGS_AS_ERRORS=YES
```

Add `-only-testing:MxrTests` to run just the unit tests. The UI tests use fictional mail by default. The [iOS README](https://github.com/planetaryescape/mxr/tree/main/clients/ios#run-unit-and-ui-tests) explains how to test a gateway with a separate mailbox.

## See also

- [Remote mailbox](/guides/remote-mailbox/)
- [Desktop app](/guides/desktop-app/)
- [Web app](/guides/web-app/)
- [HTTP bridge](/reference/bridge/)
- [Pairing authority](/guides/pairing-authority/)
