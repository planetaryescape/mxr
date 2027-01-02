---
title: Web app
description: Open mxr in a browser, try sample mail, check sync and connect to a paired mailbox.
---

The web app shares a mailbox with the CLI and TUI. For example, run a
search in the terminal, then open the same conversation in a browser.
Each client keeps its own permissions. The [Mac app](/guides/desktop-app/)
uses the same interface.

## Quick start

After you [install the CLI](/getting-started/install/#command-line-macos-and-linux),
run one command.

```bash
mxr web
```

For a local mailbox, mxr starts the daemon if needed. It starts or reuses
the web bridge, opens your default browser and returns control to the terminal.
The default address is `http://mxr.localhost:42829`. On the same computer,
mxr normally signs you in automatically.

If you have no accounts, follow [Connect a mailbox](/guides/desktop-app/#connect-a-mailbox).
To try sample mail first, use the demo below. If you selected a paired
mailbox, follow [Open a paired mailbox](#open-a-paired-mailbox).

Run `mxr web --print-url` or `mxr web --no-open` to print the address without
opening a browser. Run `mxr web stop` to stop the detached local bridge.

## Demo mode in the web app

Start with 2,000 sample messages across two accounts. If the demo is already active, skip the first command. Changing the message count resets the demo data.

```bash
mxr demo --messages 2000 --no-tui
mxr web --auto-port
```

Look for **DEMO** at the top of the sidebar, or of the page on a phone. Press `/` and type `is:unread`.
Press `⌘Enter` on Mac or `Ctrl+Enter` on Linux for all results.
To run the same search from the terminal, use
`mxr search "is:unread" --format json --limit 10`.

The demo has its own data and bridge. If another bridge already uses the
default port, `--auto-port` lets mxr choose a free one. Other `mxr` commands
also use the demo until you stop it.

When you finish, close the demo tab. Stop its bridge before you leave
demo mode.

```bash
mxr web stop
mxr demo stop
```

Run `mxr web` again to open your normal mailbox.

## Check for new mail

Press `⌘K` on Mac or `Ctrl+K` on Linux and choose **Sync now**. On a wide
screen, you can also select **sync** in the status bar. Both actions request
mail from every enabled account that supports sync, even when the current
view shows only one account.

Select the time beside the status dot to open **Last arrivals**.
This shows recent mail and sync status. If an account needs your permission
again, select **Sign in again**. For details, open **Tools → Accounts** and
select the account. **Last good sync** tells you when it last succeeded.

## Read opened mail offline

Open the app and the conversations you want while connected. Its service worker
saves the app shell, visited mail lists, and opened conversations on that device.
When the mail host is unreachable, saved reads stay available; items that were
not saved explain that they need a connection. The app shows an offline banner
and refreshes when the host returns.

The private cache holds up to 200 read responses for up to 30 days, subject to
browser storage. It excludes authentication, account configuration, drafts,
attachments, and writes. Send and other mutations fail while offline; they are
not queued for replay. Sign-out, token replacement, workspace changes, and
rejected authentication clear saved mail. Each daemon protocol uses a separate
cache, and an app update waits for you to accept it rather than reloading an
open composer.

A reverse proxy that returns 403 when Tailscale is disconnected must add
`X-Mxr-Tailnet-Required: 1` to that network-gate response. The worker then uses
saved reads and the offline shell. Unmarked 401/403 responses are mailbox
authority decisions and clear saved mail.

Press `?` in the web app to open the view's shortcuts; type to filter the
list. The dialog links to the [account setup guide](/guides/accounts/).
Open **Settings > About** to check your version. It also says where your mail
is kept, and links to **Diagnostics**, which says in one line whether mxr is
healthy.

## Install mxr as an app, and keep extensions out of its keys

### Install it

Chrome, Edge and Brave offer to install the web app when it is open. While
the browser can install it, the status bar shows **install app** and the
command palette has **Install as app**. Installed, mxr opens in its own
window. Hide the offer with its **×**; it stays hidden after that. Firefox
and Safari do not fire the install event, so the offer does not show there.

### Stop extensions reading mxr's keys

Extensions that run on every page can take mxr's single keys (`j`, `k`,
`g`, `/`) before the app sees them. Give mxr's address its own rules.

- **Chrome:** Open the extension's **Details** from **Manage extensions**.
  Under **Permissions**, either set site access to **When you select the
  extension**, or remove `mxr.localhost` from **Allowed sites** with
  **More** → **Remove**. Chrome's own help uses these names.
- **Firefox:** Open the extension from **Add-ons and themes** → **Extensions**
  and turn off its access to data on websites. Mozilla's docs do not show
  a per-site setting for this, so check your version's options for one.
- **Safari:** Open **Safari Settings** → **Extensions**, choose the
  extension, and set `mxr.localhost` to **Deny** under its websites.

Keyboard-shortcut extensions such as [Vimium](https://github.com/philc/vimium)
clash with single-key shortcuts. In Vimium, add an excluded URL rule with
the pattern `*mxr.localhost*`. Vimium patterns are JavaScript regular
expressions, and `*` matches any run of characters. Leave the excluded keys
empty to turn Vimium off on that address. Vimium's options page and its
toolbar popup both edit these rules.

## Browser notifications

If your browser supports notifications, open **Settings → Notifications**.
Switch on **Notify me about new mail** and grant permission when the browser asks.
**Notify me about** has three choices. **People and to-dos** is mail from a
person, mail that became a to-do, and your VIPs. **VIPs only** is the people in
your list. **All new mail** is every email. To add a VIP, enter an address, or a
domain such as `@example.com`. Keep the app open to receive notifications.

## How auto-authentication works

The bridge exposes `GET /api/v1/auth/local-token`, which returns the
bridge bearer token only to callers whose TCP peer is a loopback
IP owned by the same OS user (verified via `/proc/net/tcp{,6}` on Linux
and `lsof` on macOS, failing closed when peer ownership cannot be confirmed),
and whose browser `Origin` or `Sec-Fetch-Site` header is same-origin or listed
in `[bridge].cors_allowlist`. Cross-port localhost browser requests receive
`404` with no `Access-Control-Allow-Origin` header, so other local web apps
cannot claim the bridge token. On first load the app calls that endpoint,
stores the token in `localStorage`, and proceeds. If the token in
`localStorage` becomes stale the app repeats the handshake automatically.

The endpoint returns `404` (not 401) when:

- `[bridge].auto_local_token = false` in the file printed by `mxr config path`,
- the browser `Origin` or `Sec-Fetch-Site` is not same-origin and not in `[bridge].cors_allowlist`,
- the caller is not on the same machine (non-loopback peer), or
- the listener address is unknown, the loopback peer belongs to a different OS user, or peer ownership cannot be verified on this platform (fail-closed).

To disable the same-machine handshake (strict bearer auth even on
loopback, useful on multi-user machines), set:

```toml
[bridge]
auto_local_token = false
```

In that mode the app asks for an access key at **Settings > Connection**
(`/settings/token`). Run this on the computer that runs mxr, then paste the
key it prints:

```bash
mxr web key
```

If you started `mxr web` with `MXR_WEB_BRIDGE_TOKEN`, paste that value instead.

Anyone who has the key can open your mail. The browser saves it, so you enter
it once for each browser.

## Port behavior

The bridge uses port **42829** for the stable local URL. On `EADDRINUSE`
it fails by default and prints best-effort process details for the
listener using that port. Pass `--auto-port` to try the next free port
(up to 32 attempts). The actual bound port is written
to `<config_dir>/bridge-port` for the active runtime identity so:

- The Vite dev proxy (`clients/web/`) reads it to know where to send `/api`.
- Scripts can read it instead of hardcoding `42829`.
- `mxr web --print-url` prints the URL with the port it actually bound.

Detached `mxr web` also records `<data_dir>/web.pid`,
`<data_dir>/web.port`, and `<data_dir>/web.host` so later `mxr web`
runs reopen the same process and `mxr web stop` can terminate it.

Port conflicts fail fast unless you pass `mxr web --auto-port`.

## Open a paired mailbox

Follow [Use one hosted mailbox from your other devices](/guides/remote-mailbox/) to set up your HTTPS gateway. Open the gateway URL in a browser to sign in with a passkey, approve the browser from an already signed-in device, scan a QR code from `Settings` → `Devices & passkeys` (`/settings/devices`), or paste a host access key (`mxr serve key create`) or a two-minute `mxr web` code.

Typed times follow the browser, not the server. The web app sends its
time zone with every time it resolves, so "tomorrow 9am" typed in London
means 09:00 in London even when the daemon runs on a UTC server. The
snooze and send-later presets use the browser's zone too. The CLI and TUI
run on the daemon's machine and use its local zone.

## Development against a running daemon

The React app connects to the daemon through an HTTP and WebSocket bridge.
Build `mxr` with `--features web-ui` to embed the app in the binary.
To work on the frontend separately, run this command in `clients/web/`.

```bash
npm run dev
```

Vite serves the app at `http://localhost:5173`, proxying `/api/*` and
the WebSocket to the bridge. It discovers the bridge port via the active
runtime identity's `<config_dir>/bridge-port`. By default a dev Vite
server looks at `mxr-dev`; set `MXR_INSTANCE=mxr` only when you
intentionally want it to talk to the installed runtime.

Start the daemon first. If the profile has no `bridge-port` file, `npm run dev`
stops with an error.

Set `MXR_BRIDGE_URL=http://127.0.0.1:9000` to override.

## The page header

Every page opens with the same header: a title, one line saying what the
page is for, and at most one main button on the right. Anything else the page
can do is in the **⋯** menu next to it, and a page with sections (Newsletters'
Edition and Later, Screener's Waiting and Decided) shows
them as tabs under the title. The header keeps the same height from page to
page at a given width, so moving between pages never shifts what is under it.
Filters and pickers, such as the Screener's account picker, sit at the top of
the page's content instead.

On a wide screen, **Settings** shows its sections (Appearance, Reading,
Keyboard and the rest) in a list on the left and the one you chose on the right.
On a phone, **More > Settings** opens the list, and each section opens
on its own page with a **Settings** link back to it. **Find a setting** at the
top finds any setting by its name or by another word for it, such as "dark
mode" or "undo send": press `g f` to get to it, `↓` to move in the matches and
`Enter` to open one. **Keyboard** lists
every key, changes an action's keys for the web app and the TUI together, and
turns single-character shortcuts off
([how](/reference/keybindings/#customization)).

## Now and the rail

The web app opens on [Now](/guides/now/): high-stakes **Needs attention**
alerts from any mode, the few things that need you from each mode, and an
**Everything else in Inbox** count when unread inbox mail sits outside those
views. Acting on a row does it in that row's own mode, and `e` is done here:
other modes keep the conversation, and the toast says whether the email was
archived. Dismissing an alert clears it without archiving the email. To answer
everyone you owe in one sitting, use [Focus & reply](/guides/focus-and-reply/).
[Work through your day](/guides/your-day/) puts them in order.

To open on the inbox instead, set **Settings > Appearance > Home** to
**Inbox**. The arrival-order inbox shows everything.

In **Settings > Appearance > Contrast**, **Match my device** follows your
OS contrast preference and is selected initially. Choose **Default** for
standard contrast regardless of that preference, or **Increased** for stronger
text and control borders. mxr remembers this choice in this browser,
separately from your mail account.

The sidebar is the rail, set dimmer than the page so the page stays the
brightest thing on screen. It lists Now, Messages, Todos, Notices, Newsletters,
Records, then Inbox, each with its `g` key. Newsletters is the
[edition](/guides/newsletters/), with no count on the rail. Only Now carries a
badge (people whose turn it is and things to act on); Todos and Messages show
a quiet count, and the Screener shows how many senders wait while any do.

Below Inbox are four groups, each folded until you open it:

- **Mail**: Starred, Sent, Drafts, Snoozed, Reply later, All Mail, Spam, Trash.
- **Views**: Waiting on, Owed replies, Screener, Subscriptions, Calendar,
  Deliveries.
- **Tools**: Search, Analytics, Rules, Accounts, Activity, Jobs, Diagnostics,
  Settings.
- **Labels**: your labels, each with a small square in its colour. With no account chosen and more than one account enabled, each label also carries its account's chip, and a name that two accounts share is listed once for each.

From the keyboard (`h` from the list), `j` and `k` stop on each group's
heading too: `Enter` there opens or folds the group, and `{` and `}` jump
between headings.

Saved searches and categories follow when you have any. The rail keeps these
items when the daemon is unreachable: they stay in place and the page shows
the offline banner. Collapse the rail with the arrows at its foot and it shows
only the modes and Inbox, each with its key in a tooltip; the **More places**
button there opens the same list as the phone's More sheet. Unread mail still
shows as bold rows, but no list carries an unread badge.

Notices (`g u`) is the briefing: the latest digest in Needs a look,
Changed and Routine, one line per source, with what arrived since the cut
available to expand below it. Active importance breakthroughs bypass the cut
straight into Needs a look. `E` lets go of the digest after a preview, `e` lets go of one
source, `t` makes a to-do from a line, `P` tunes the source, `L` opens the
line's link and `o` the email. **Let go of all** sits in the page header at
every width; on a phone the sections stack under it. See
[Read Notices as a briefing](/guides/notices/).

Rows stay quiet until you are on them. On every list (Now, Messages, Todos,
Notices, Newsletters, Records and the Inbox) one row is lit, with a soft blue
background. The first row is lit when a page
opens, and a lit row opens nothing. `j` and `k` move it at once, a click moves
it with a short fade. The lit row's keys ("r reply", "e done") take the
place of its marks on the same line, and its time stays after them, so no row
changes height as the lamp moves, and pointing at a row shows its keys
without lighting it. The
status bar names the page's three to five main verbs with their keys, and the
whole key list is one `?` away; whatever doesn't fit drops off the end a whole
verb at a time, and the reason shortens with an ellipsis first (hover it for
the full text). Touch layouts show no key chips. Why the lit row is there shows in the status
bar: "4m ago · Here because: Maya wrote to you 22h ago". On a phone, which
has no status bar, the reason is on the person's page. Unread rows have
bold, brighter text; read rows are lighter and a little grey. A to-do's due date turns amber on the day it is due and after.

The address bar keeps what you have selected: the row in Todos, Notices,
Newsletters and Now, Notices' open peek, Records' filter, question, record and
subscription, the person and topic in Messages, the conversation on screen in
Focus & reply, and Issue or Article in the Newsletters reader. Copy the URL to
send someone straight to it, or reload without losing your place. Moving the
cursor replaces the address rather than adding to the back button's history.
A link to an email Messages doesn't hold opens it in All Mail.

The reader header shows the other modes holding a conversation inline beside its labels ("Also in Todos: sign by Mon 5 Oct"), so mode details never push the messages down after the conversation opens. A row on Now or Messages shows a glyph per other mode instead, and a first-time person's row carries a `new` mark: light it, press `X`, then `M`, `U`, `R` or `D` (Messages, Notices, Newsletters, Block) to say where their mail belongs.

On a phone the sidebar gives way to five tabs at the bottom: Now, Messages,
Todos, Newsletters and More. **More** opens a sheet with Notices, Records, Inbox
and the Mail, Views, Tools and Labels groups, so Settings, the Screener,
Drafts, Snoozed and every label are a tap away. The lit tab always matches the
page: Notices, Records, the Inbox, a conversation in a label and every tool
page light More. Escape or any tap on a link closes the sheet. Search is the
button at the top of the page; there is no second one.

## Records

**Records** (`g e`) opens on its ledger. Press `/` for the answer box and
type what you remember, like "lisbon booking ref", and the answer card shows the field, where it came
from and whether it is checked, with `y` to copy it, `Enter` for the PDF and
`o` for the email. When no record matches, the card says so and shows what
`mxr ask` found in all your mail. Below are the kinds (Receipts, Orders, Trips, Bills,
Documents, Subscriptions) and the filters (`g f`). Then come "Coming up" and
"Recent changes", which show only when nothing is filtered, and the ledger by month
with totals. Select a record for its card on the right: every
field with its source on hover, the word "unchecked" beside a field mxr isn't sure of,
its documents and the emails it came from. `,` fixes a field or marks the
card checked, `X` says it isn't a record, `p` opens the issuer's page, `{` and
`}` step through years, and **Export…** in the palette writes a CSV after its
preview. On any
conversation, `X` then `e` files it in Records; **Pass to a mode** in the
palette shows the card first. On a phone,
Records is in **More**, and a record's card opens full screen.
See [Records](/guides/records/).

### Recover a mailbox Archive action

The mailbox Archive action removes messages from the provider Inbox. It is
separate from filing a record in Records or using **Done** on the desk. Press
`e`, or use the Archive button, swipe or hover action, and the conversation
leaves the list at once. An Archive of up to 20 messages does not ask first: the
toast offers **Undo**, and a second Archive of a message that is still being archived does
nothing. Behind the scenes the web app still reviews the selection with the
daemon, keeps a record of it in the browser, submits exactly what was reviewed
and polls the outcome.

The web app waits while the Archive makes progress. After 60 seconds with no
progress it stops waiting, so your next mail
action can run. If it had not sent the archive to the daemon, the error says that
mxr did not start it. If it had sent it, you see the **Archive not confirmed**
warning. The daemon may still be archiving, and some or all of the
messages may be archived. The web app offers no **Undo** after this warning.
While that operation is still running, or its submission has no answer, an
Archive that includes one of its messages does not start.

If you press `u` while a batch Archive is still running, the daemon records a
durable stop flag so remaining batches stop immediately and stay stopped across
restarts. Completed batches undo incrementally.

If the action loses its response, choose **Archive recovery** at the top of the sidebar.
On a phone, look for **Recovery** or the Archive icon. The button shows how many
operations need recovery. If the button shows a warning icon, open the dialog
for the error details. It names each archive and says how it stands. Choose
**Check again** to ask the daemon. Use **Archive now** or **Archive the rest** to
send the same archive again and continue the messages that did not start. If the
mail server did not confirm a message, it may be archived already: check again,
and do not archive it a second time. **Details for a bug report** shows the
operation ID and the state of each message.

## Newsletters and triage

The web app works like the TUI: a list of conversations, a reader beside it,
and the same keys. Press `?` anywhere for the keys that apply to the view
you are in. This section names actions; the
[keybindings reference](/reference/keybindings/#web-app) gives the key for
each.

- **Conversations or messages.** The list groups mail into conversations by
  default. An action on a conversation covers every message in it, as in the
  TUI's thread mode. The **⋯** menu in the list header switches to single
  messages.
- **Open and move.** Move through the list, open a conversation beside it,
  step to the next or previous conversation without acting, or archive and
  open the next in one step. Closing the reader puts you back on the same row
  of the list you came from, including search results.
- **Act.** Archive, mark read and archive, trash, spam, star, mark read or
  unread, label, move, snooze, unsubscribe and reply later. Snooze and send
  later take a time in words ("fri 3", "in 2d") and show the exact time
  before you commit; see [time phrases](/reference/time-phrases/). Changes
  show at once. Undo reverses the last archive, trash, spam, read change,
  star, snooze, move or label change for about a minute after the change
  ends, and survives a rapid page reload during that window. Undoing a
  changed snooze time puts the previous wake time back. If part of a large
  change cannot be restored at once, **Retry** tries that part again.
  Unstarring a conversation clears every star in it, including a starred reply
  in Sent. Category, saved search, and subscription lists query full
  conversation threads in the daemon so rows stay complete across pages.
- **Select.** **Select all** sits above every list. It selects the whole list,
  not only the rows on screen, up to 1,000 conversations at a time. In search
  the button says **Select all results**. While you filter a list it says
  **Select all shown**, because it takes only the rows that the filter shows.
  Then choose **Archive**, **Mark as read**, **Read and archive** or **Trash**,
  or open **⋯** for the other actions. You can also select rows one at a time,
  a range, or all read, unread or starred mail. Trashing or marking several
  conversations as spam, or changing more than 20 messages, asks first. The
  question says how many conversations and messages will change, and only those
  change, even if new mail arrives while it is open.
- **Act on search results.** A result stands for its whole conversation, also
  when only one message matches, and that includes your own replies. An action
  covers messages in Trash or Spam only when the search found one there, and a
  draft only when nothing but drafts matched. The number beside a result is the
  number of messages an action covers. With more than 1,000 results, act on the
  first 1,000, then choose **Select the next 1,000**.
- **See what is still in the Inbox.** In search, saved searches, labels, Starred
  and All Mail, a conversation that is in the Inbox says **Inbox** beside its
  time. The word goes when you archive, snooze or move it.
- **Follow a large change.** A change to 50 or more messages shows one toast
  with a progress bar and a count. The same toast then offers **Undo**. If two
  large changes run at once, one toast shows a bar for each. You can close the
  toast; the change continues. If part of the change fails, the toast says how
  many messages changed and how many did not, and **Undo** reverses the ones
  that changed. Start **Undo** within a minute. It then has 14 minutes to
  reverse the change. If a part was not reversed, the toast says so.
- **Search for text you select.** Select words in an email or on a page, then
  choose **Search** beside them or press `/`. The search box opens with those
  words. Two or more words search as an exact phrase.
- **Filter.** Filter the loaded list by sender, subject or snippet;
  `⌘Enter` in the filter searches all mail instead.

### The reader

A cached conversation paints immediately; an uncached one allows a brief 60 ms
grace window for context after its messages arrive rather than blocking on full
context or mode lookups. When context arrives within that initial paint window
it appears above the messages. If context arrives after the messages are on
screen and has facts or promises to show, the messages stay put and a chip
appears in the reader toolbar (`Reply owed`, `1 promise` or `N promises`, or
`Context`): select it to open the same context details and promise check marks
in a popover.

Context includes:

- **The gist and the ask.** When a language model is configured, one
  sentence says what is currently true in the conversation, and a second line
  says what they are asking of you, or that nothing is. **Show in message**
  scrolls to the sentence that makes the ask, which is marked in the message.
  mxr checks the quote really is in the message before it marks anything. A
  small line above the gist says which model wrote it, local or cloud, and
  what it read: "Local model qwen2.5 · from this thread". Your history with
  the person only goes to a cloud model when you allow it with
  `llm.allow_cloud_relationship_data`. The gist has a fixed place, so the
  messages below never move when it arrives. It shows only for long
  conversations (four or more messages, or over 400 words): for a short one
  the list row already said it, and the ask is still marked in the message.
- **When it arrived.** Every message, open or folded, shows its arrival in
  your local time and your locale's format: "Today, 14:02 · 2 hours ago" for
  today's mail, "Tue 21 Oct, 14:02" for earlier mail this year, and with the
  year after that. Hover the time for the full date. The "2 hours ago" moves
  on while the email stays open. On a phone the arrival has its own line.
- **How you know them.** "You and Maya: 41 emails · you usually reply within
  4h · last spoke 12 Sep", or "your first conversation".
- **Whether you owe a reply**, and since when. Newsletters never count.
- **Open promises** in this conversation, yours and theirs, with due dates.
  Each promise names its own owner, so in a group thread Alice's promise
  never reads as Bob's. The check mark marks one done. A date a model wrote
  shows as "(date unverified)" and is not acted on; see
  [dates mxr does not act on](/guides/forgotten-work/#dates-mxr-shows-but-does-not-act-on).

With no model configured you get the facts only, and nothing asks you to set
one up. The same context is in the TUI and in `mxr briefing context`
([briefings](/guides/briefings-and-loop-in/#thread-context-mxr-briefing-context)).

Older messages you have read fold to one line, so a long conversation opens
on the newest or first unread message. You can move between messages, open
or fold one, or open them all. Quoted history and signatures fold behind a
control that says how much is hidden.

A very long conversation opens on its newest 50 messages, with **Load
earlier messages** above them; each older page is added above without
moving what you are reading. Opening a link to an old message starts on the
page that holds it, with a way to load newer mail below. Archive, done,
search, export and the thread's counts always cover the whole conversation,
loaded or not.

The view switch, and a key for each view, choose between the formatted
HTML, a cleaned reading view, and plain text; as in the TUI, pressing the
HTML or reader key again goes back to plain text.

In the formatted view, the message menu has **Email colours**: **Usual**,
**Match the app**, **As sent** or **Dark**. Match the app follows the light or
dark theme: with a light theme it shows the mail as it was sent. With a dark
theme it uses a warm paper background for designed mail and a dark one for
simple mail. To keep a choice for a sender, use **Always as sent for this
sender** or **Always dark for this sender**. **Forget this sender's setting**
removes it. **Usual** is your choice under **Settings > Reading > Designed mail
in dark themes**.

The line below the message header identifies blocked trackers and remote
images. Choose **Show images** for this message or **Always for** followed
by the sender’s address to allow images from that sender. Loading a remote
image can tell its host that you opened the message.

From **More** or the palette you can list every link in the message to open
or copy, show the raw headers, open the original in a new tab, save the
conversation as Markdown, and summarize it.

The reply field sits where reading ends, after the last message. Click it, or
use the reply, reply-all or forward key, to open the reply in place. The
toolbar above the conversation keeps only close, previous and next, archive,
snooze and the view switch. Everything else is in **More**, with its key, and
in the command palette.

**Draft in your voice** in the reply field (shown when a model is configured)
opens the reply with the **Draft for me** line already open. **Draft a reply**
in the reader's **More** menu opens the same reply. Say what it should say,
or leave the line empty to answer what they asked; anything only you can decide
comes back as a `[[?: ...]]` gap. [How drafts are written](/guides/llm-features/).

### Triage queues

Reply later (the reply queue; reply later adds to it) and the other queues the TUI shows as
lenses live in the rail's Views and Mail groups: owed replies (the desk's
You owe lane in full: people you have written to waiting on you, most
overdue first; the others who wrote to you are in Messages and the page says how
many), invites and subscriptions. On the reply queue each row has a
**Done** button that takes it out of the queue. [Focus & reply](/guides/focus-and-reply/)
(`g F`, in the TUI too) works through owed replies and the reply queue one
conversation at a time.

**Snoozed** lists snoozed mail soonest to wake first, one row per
conversation. **Wake now** wakes every snoozed message in
that conversation. On both lists, the row-action key runs the row's button
for the row under the cursor.

## When mxr is unavailable

If mxr becomes unreachable while the web app is open, one banner under the top
bar says so within a second or two: "mxr isn't running. Showing what was loaded
at 21:04." Mail already loaded stays on screen and the rail keeps every item;
new pages and changes need mxr to answer. `j`, `k`, `Enter`, `Esc` and the `g` jumps keep
working on loaded views. Views you haven't opened yet wait to load.

Changes don't queue. Archive, trash, labels, snooze, Done, undo, send and
opening the composer are refused until mxr can be reached again, and nothing
moves on screen. A reply you were writing keeps its text; the composer shows
that it isn't saved and saves it once mxr is reachable again.

In the Mac app, select **Start mxr** in the banner. In a browser, the banner's
**Copy start command** button copies `mxr restart`. Run it on the
computer running mxr; for a remote bridge, check the tunnel or network first.
The app checks again while disconnected. When mxr is reachable, the banner
clears, lists refresh and live updates reconnect without a page reload.

## When a page is empty, loading or failed

Every page shows one of three states instead of its own variety. An empty page
sits at the top of the content, says what isn't there and, where there is
somewhere better to go, names it ("Next: 3 in Todos"). A loading page draws rows
in the shape of its own list, but only after 150 ms, so a page that answers
from cache never flashes one. A failed page says what happened in plain words,
what still works, and offers the one action that can help: **Try again** for a
failure a retry can fix, **Copy start command** when mxr isn't running, **Reconnect this browser** when this browser isn't recognised, and **Go to Inbox** for a
conversation or item that can't be found. The raw error is under **Details**.
When mxr isn't running, a strip above the page says how old the mail on screen
is and carries **Copy start command**, or **Start mxr** in the Mac app. The page doesn't repeat it.

An empty Messages with nobody listed uses the whole page, and Records' empty
page links to the Inbox and says how to file an email by hand.

## Finishing a page, and what changes in front of you

A done row folds away and the light is already on the next one. Press `e` once
and you see the fold; press it repeatedly and the rows drop at once. When you
put Now, Messages, Todos, Notices or Newsletters to bed, a small shore settles where the list
was, once per mode per day, followed by where the work is next ("Next: 3 in
Todos"). A change the assistant makes, or mail that arrives while the page is
open, shows on its rows as a thin underline that fades in under a second.

A toast shows as soon as you act and names what changed ("Archived: Lease
renewal, Sam Okafor"), with **Undo** when the change can be undone. There is
one at a time, at the bottom left over the list (top right in Focus), clear of
the row you are on. It goes after 5 seconds, or 8 with
Undo. With **Settings > Appearance > Motion** on **Reduced** (or your system
set to reduce motion) rows leave at once, panels only fade and the shore is
skipped.

If live updates disconnect while other requests still work, the app refreshes
loaded mail when the event connection returns. Your open draft keeps its text;
you do not need to reload the page.

## Command palette

`⌘K` (`Ctrl+K` off macOS, or `:`) runs any action by name. With a
conversation open or rows selected, the mail actions for it come first.
**Go to label** opens the palette as a jumper to any mailbox, label or saved
search. You can type straight after opening the palette or quick search:
keys pressed before it has focus land in its field.

## Talk to your mail

`@`, `⌘.` (`Ctrl+.`), or the assistant button beside Search, opens the
[assistant](/guides/assistant/) on the right. It stays as you move between
pages, and opens as a drawer over the page below 1024px wide. Ask it questions or tell
it what to do; replies appear as they are written, and every change waits
on a card until you approve it.

## Compose

Replies and forwards open under the message they answer, with one audience
line such as “To Pat · Reply all”. Select that line to edit To, Cc and Bcc.
New messages open in a fresh sheet, leaving earlier drafts in Drafts. Leaving
the conversation, by Back on a phone, another person or topic, or another
email, saves a reply or forward written under it and closes it; nothing is
put over the list you went to. In Messages the person's row then shows
`Draft:` in the accent colour with the start of the reply, and opening the
person brings the reply back under the conversation with the cursor in it
(see [Unsent replies](/guides/messages/#unsent-replies)). Reply on that
conversation continues it as well. Saved forwards are in Drafts. If the save
fails, the reply stays open in the sheet with your text. You can move a reply
to the sheet or go fullscreen. A sheet is modal:
Tab stays inside it, `Esc` saves the draft and leaves (inside the Markdown
editor `Esc` stays with vim, so use `:q`), and focus goes back to where you
were. On a phone it covers the whole screen. New messages start in the To
field and replies in the body. The editor is Markdown with normal typing by
default; choose **Vim keys** in Settings if you want them. **Writing options** has Plain text, Rich text and Vim keys, and changes this draft only;
**Settings → Compose** remains the default for new drafts. Rich text shows bold, italic, lists,
quotes and links as you write, and sends them that way. Signs that you type, such as `*` or `<name>`,
arrive as you typed them. In a forward, write your note above the original message, which goes out unchanged. Snippets are in
Writing options; signatures fold under the message body. Send timing and reply
actions are in More send options.

**Draft for me** is one line above the page. Click it, or press ⌘J, and say
what the email should do or what to change. The placeholder names what will
happen: an empty draft asks for a reply, a draft with text is finished or
changed, and in the Markdown editor a selection is the only part that
changes. The rich-text editor has no selection editing yet: it always sends
the whole draft and never offers "Edit the selection". **Shorter**,
**Warmer**, **More formal** and **Proofread** steer the answer. **Polish**
is the one action that may change your words. A new email needs to know what
it's for (the subject counts as context, not as the instruction).

The answer comes back as a proof that replaces the page. Your words stay in
plain ink, additions are underlined, cuts are struck through and gaps are
highlighted. Nothing is written over your text until you accept:

- **Enter** accepts. **⌘Z** takes the accept back in one step.
- **Esc** keeps your text as it was. On the help line, Esc closes the line.
  Neither closes the sheet.
- **⌘J** revises the proof with a note. **← →** step through earlier answers
  for the same draft, and **Tab** moves from gap to gap.

In the Markdown editor, words the model wrote keep a dotted underline until
you edit them.

Under the proof, a line says which model wrote the draft (local or
cloud), how many of your emails shaped the voice and whether your history
was used. **Sources** lists those emails and the messages it read from the
conversation; each opens in a new tab on that message
([where a draft came from](/guides/llm-features/#see-where-a-draft-came-from)).

When you reopen a saved reply or forward from Drafts, Draft for me keeps that
stored intent. A new message uses its current recipients and subject.

### Recipients

To, Cc and Bcc hold each address as a chip. Type, then press `Enter`, `,` or
`;` to make a chip, or paste a list separated by commas, semicolons or new
lines. `Backspace` on an empty field removes the last chip. An address that does
not parse stays in the field as an invalid chip until you fix or remove it.

As you type, mxr suggests from the people who have written to you. A
suggestion matches part of the address or the display name, and each address
appears once, with its name, even when it writes to more than one of your
accounts. Addresses already in the field are left out. `↓` and `↑` move through
the list, `Enter` takes the highlighted suggestion, and `Esc` closes it. If a
suggestion does not appear, type the whole address.

Suggestions come from your most frequent inbound senders, so someone you only
write to, or who has written to you rarely, may not be suggested.

Saved forwards reopen from **Drafts** with the note ready to edit and the
original intact when re-rendering matches the stored HTML, or as a read-only
preview otherwise. When you forward a received HTML email, mxr cleans forbidden
elements, scripts, frames, inputs, inline event handlers, and unsafe styles
inside the HTML helper process while keeping valid received HTML byte-for-byte
intact.

While you type, the browser keeps a local recovery copy of unsaved text in
`localStorage` for up to 7 days so a reload, crash, or blocked save does not
lose your words. If a reopened draft differs from the saved draft, a banner
pauses autosave and locks editing until you choose **Keep saved draft** or
**Use unsaved copy**. Pressing `Esc` closes the composer without discarding the
local copy. Local copies clear automatically when you send, discard, sign out,
change tokens, or remove the account.

Closing a menu, dialog, `⌘K`/`Ctrl+K`, or the assistant returns the cursor to
your letter, and typing while focus is on a composer button goes into the
letter. In-flight attachment uploads show a stop button so you can cancel an
upload before it finishes. Compose shortcut labels match your platform (macOS
symbols on Mac, `Ctrl+` labels on Linux and Windows).

Drafts save as you type and when you close the composer. Sending asks for
confirmation with the recipients, the From address and the pre-send safety
check (warning before leaving while the safety check runs), and then waits 10
seconds so you can undo ([undo a send](/guides/focus-and-reply/#undo-a-send)).
Clicking **Undo** stores the stop request in the browser and keeps asking the
daemon until it confirms **Send cancelled** or **Too late to stop it**,
retrying after a reload or reopen if needed. The composer closes
while it waits, and undo opens it again with your message. If another message
is open by then, the cancelled one waits in **Drafts**. When the message
promises something with a date, mxr offers to remind you then
([keep the promises you make](/guides/focus-and-reply/#keep-the-promises-you-make)). **More send options** has send
later, send and archive, and send with a reminder if nobody replies.
Scheduled messages appear at the top of **Drafts** and refresh immediately
when you schedule or cancel a send. Select any scheduled row to read it in a
preview dialog (`Esc` closes it and returns focus to the row), or select
**Cancel send** to cancel it.

The sidebar's **Drafts** entry is backed by mxr's local draft store. On Gmail
and IMAP accounts that expose or allow a `\Drafts` mailbox (including iCloud
Mail), saved drafts sync automatically in the background. The list marks only a draft
that needs a look (**on this computer**, **saving**, **not saved online** or
**two versions**), and offers another try
and a choice between two versions (**Keep this version** acts at once;
**Use the other version** asks first) from the list and compose editor
banner. **Save to your mail service** remains available for an immediate push.

## Search

Press `/` to open quick search. Use `↑` or `↓` to select a conversation
and `Enter` to open it. With no selection, `Enter` opens the full results.
To see all results even when a conversation is selected, press `⌘Enter`
on Mac or `Ctrl+Enter` on Linux. The full results use the same keys and
actions as a mailbox. Operators such as
`from:` and `has:attachment` show as chips you can remove, and the Sender,
List and Category choices in **Filters** narrow it in one click. **Words** is the default;
**Words and meaning** and **Meaning** also find mail that says the same thing in
other words, when [search by meaning](/guides/semantic-search/) is on.

**Save** keeps the query as a saved search in the sidebar, and the first
nine each have a go-to key. Select **Manage saved searches** to rename,
edit, pin, recolour or delete a search.

## Review your mail over a period

**Analytics → Review** (`/analytics/wrapped`) sums up the chosen date range.
It has two views:

- **Everything**: sections for volume, when you get mail, people who wrote most,
  replies, storage and newsletters, and superlatives. Senders and threads in
  them open the matching search or conversation.
- **One at a time**: one fact on the screen (messages, busiest day, who wrote to you
  most, median reply time, storage, longest thread). The arrow keys or the
  previous and next buttons move between them. **Show everything** returns to
  the full page.

**Copy summary** copies a plain-text version of those facts to the clipboard.

## Accounts and screener

The account switcher at the top of the sidebar shows mail from one account or
all of them. Unlike the TUI it does not change your default account; it only
filters what the web shows.

With more than one account, each email row in a mixed view ends with a small
chip: the account's tag, such as `W` or `PE`, on its colour, so you can see
where mail came to without opening it. The reader and the compose From line name
the account too. On the **Accounts** page, **Colour and tag** sets an account's
colour and tag. A tag is one to three letters or digits, and no other account
can use it.

**Accounts** lists each account with **Make default** and **Disable**; open
one to manage it. The account page has **Test connection**, **Sign in again**
(for OAuth accounts), **Make default**, send-as addresses, and **Disable** or
**Remove account** (optionally deleting its local mail). **Save the
password again**, under Details, writes the account's IMAP and SMTP passwords back to mxr's local
secrets file; accounts that sign in with OAuth report that there is nothing
to re-save.

The **Screener** page has a **Waiting** tab of first-time senders and a
**Decided** tab where you can **Decide again** about a sender. Each sender row has
**Messages**, **Newsletters**, **Notices** and **Screen out**, shown on the lit
row with `a`, `f`, `p` and `d` (`1` to `4` work too) to decide for that sender
([screener keys](/reference/keybindings/#screener)). With more than one account, a
picker above the list chooses whose new senders you see. The
list shows the senders the Screener count counts: first seen in the last 14
days, mail in your inbox. **Show all senders** adds everyone without a
decision, however old.

## Sender standalone route

`/sender/<email>` opens one person's page. It shows how many emails you have
swapped, how many conversations wait for your answer, how fast you usually
reply, open promises, and recent emails. It uses your first account. With a
language model set up, **Write a summary** adds a short written summary. While
you read an email, **Sender** opens the same facts beside it.

## Deliveries page

The **Deliveries** entry in the sidebar's Views group opens `/deliveries`,
the same tracked-packages list the [CLI and TUI](/guides/deliveries/) show.
Each row has the merchant or carrier, status, expected or delivered date,
items, order and tracking numbers, and:

- **On the way / Delivered / All** filter tabs.
- **Delivered** (for a parcel that has not arrived) and **Dismiss** for a
  false positive.
- **Open email**, which opens the source conversation in All Mail, plus a
  **Track** link when the carrier provides a tracking URL.

**Look through recent mail again** in the **⋯** menu repeats the search for
parcels and says how many it found or updated. The daemon also scans after each sync.

It reads `GET /mail/deliveries?filter=...`, posts to
`/mail/deliveries/{id}/resolve` and `/dismiss`, and scans with
`POST /mail/deliveries/scan`. See the [bridge reference](/reference/bridge/).

## Calendar invites page

Select **Calendar** in the sidebar's Views group (or press `g v`) to open
`/invites`. It combines connected CalDAV calendar events with mail invites and
mail-detected bookings, appointments, and tickets across your accounts.

Switch between four views at the top of the page:

- **Month**: a calendar grid with day selection and event details.
- **Week**: a seven-day schedule view.
- **Agenda**: a chronological list of upcoming (and optional past) events.
- **Invites**: the detected-invites list and **Found in your mail** bookings
  and appointments.

Filter the calendar by source with **All**, **CalDAV**, **Invites**, and
**From mail**.

Each invite row shows the event summary, when, location and organizer, with:

- **Accept**, **Maybe**, and **Decline** buttons for invites that still
  need a response, plus a row menu with **Accept with a note**, **Maybe with
  a note**, and **Decline with a note**, which open the composer on a reply
  that carries the RSVP.
- A short undo window before the RSVP is sent, as in the TUI and the
  in-thread invite card.
- Your response (Accepted, Maybe, Declined) once you have answered.
- Cancelled invites struck through and updated invites flagged.
- **Download calendar file** to export an `.ics` file for any row with a known
  start time.

When a CalDAV calendar is connected, you can add, update, or remove mail events
in that calendar. Each action previews the change first and asks for
confirmation before writing to the CalDAV server.

The page reads `GET /mail/invites?limit=...`, `GET /mail/events?limit=...`,
`GET /mail/caldav`, and `GET /mail/caldav/events`. It exports `.ics` files
through `GET /mail/events/{message_id}/ics`, replies through
`POST /mail/actions/invite/reply`, and pushes or removes CalDAV events through
`POST /mail/events/{message_id}/caldav/push` and
`POST /mail/events/{message_id}/caldav/delete`. See the
[bridge reference](/reference/bridge/).

## Comparing surfaces

| Surface | When you'd use it |
|---|---|
| **CLI** (`mxr ...`) | Scripts, automation, agents, one-off ops. |
| **TUI** (`mxr` no args) | Daily keyboard-driven mail triage in the terminal. |
| **Web app** (`mxr web`) | Multi-account mail in the browser, installable as a PWA; same daemon, vim-compatible compose editor, registry-backed keyboard model. |

The CLI is the canonical surface. If a feature exists only in the web app it
is incomplete by mxr's product rules; see the [why-mxr guide](/guides/why-mxr/).

## See also

- [HTTP bridge reference](/reference/bridge/): auth, endpoint table, OpenAPI spec.
- [Keybindings reference](/reference/keybindings/#web-app): every web key, generated from the app's action registry.
- [`mxr web` CLI reference](/reference/cli/web/): every flag and what it does.
- [Config reference](/reference/config/#bridge): `[bridge]` keys including `auto_local_token` and `port`.
- [Desktop app](/guides/desktop-app/): the macOS window around this app, with a global new-message shortcut.
- [Sound, key hints and touch](/guides/sound-hints-and-touch/): low tide, the optional sounds, key hints and swiping rows.
- [Desk and places reference](/reference/desk-and-places/): lanes, Done, placement rules and JSON output.
