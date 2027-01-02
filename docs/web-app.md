# mxr web app

The mxr web app is a Vite + React 19 SPA in `clients/web/` that talks to the mxr
daemon through the HTTP and WebSocket bridge in `core/web/`. Release builds
embed it in the `mxr` binary and `mxr web` opens it. The TUI is the reference
for behaviour and `DESIGN.md` for look; `docs/web-app-rubric.md` is the bar a
change is judged against.

This doc records why the app is built the way it is and what a maintainer must
not break. For what the code does, read the code.

## Architecture

```
Browser (clients/web SPA)  ──HTTP+WS──>  bridge (core/web)  ──Unix socket──>  daemon
```

- The SPA never calls a mail provider. The bridge is its only server, and the
  bridge is a thin client of daemon IPC.
- Every capability lands daemon-first (IPC plus CLI JSON), then the bridge
  route, then the web surface. A web-only capability is incomplete.
- The bridge binds loopback only and checks the Host header against DNS
  rebinding.

## Locked decisions

| Concern | Choice | Why |
|---|---|---|
| Framework | React 19, TypeScript strict, Vite 7 | |
| Routing | TanStack Router, file routes, auto code splitting | Typed params; route components load lazily |
| Server state | TanStack Query v5 | Realtime invalidation from daemon events |
| UI state | zustand | Small, selector based, usable outside React (key runners) |
| Styling | Tailwind 4 with our own tokens (`styles/tokens.css`) | One token source; shadcn-style components read it |
| Keyboard | One dispatcher over the action registry (`lib/keys`) | See "Keyboard" |
| Compose editor | CodeMirror 6 (Plain text default, Vim keys opt-in) and Tiptap (Rich text), lazy-loaded | Plain typing by default (D210); both editors load on first open |
| HTML mail | DOMPurify, then a sandboxed `srcdoc` iframe | See "Reading a conversation" |
| Charts | No chart library; `BarList` in `features/analytics/analyticsParts.tsx` draws CSS bars | Long labels stay readable and every row is a keyboard drill-down |
| Distribution | `clients/web/dist` embedded with `include_dir!` behind the `web-ui` feature | One artifact |
| Responsive floor | 900 px for the desktop shell; under 640 px, five tabs (`components/MobileTabs.tsx`) | Blueprint 22 puts Now and the modes on a phone, inside the five-tab limit |
| UI prefs | One global set in `state/uiPrefsStore.ts` | No per-account prefs |

Rejected, do not propose: provider calls from the SPA, per-account UI prefs,
redirect-based OAuth in the SPA (device code is canonical). A desktop wrapper
was rejected on 2026-05-12 and reversed on 2026-10-16 (D142): the only
wrapper is the thin shell in `clients/desktop/`, below. The phone layout was rejected until blueprint 22 asked for Now and
the modes on a phone; it is five tabs over the same routes, not a separate
build.

## `mxr web` launch model

`core/cli/src/commands/web.rs`:

- Local: opens `http://mxr.localhost:42829`, reusing a healthy daemon-hosted
  bridge or spawning a detached one. `mxr web stop` stops a detached bridge;
  `--foreground` keeps it attached.
- Remote: a saved `mxr connect` selection opens the selected origin's
  `/api/v1/remote/browser-launch` sign-in page (`core/web/src/remote_signin.{html,css,js}`).
  The page supports WebAuthn passkeys (`core/web/src/remote_passkey.rs`, `webauthn-rs 0.6.3`),
  fragment-based two-minute QR tickets (`#mxr-ticket=<hex>`), five-minute in-browser
  `XXXX-XXXX` device approvals, reusable host access keys (`mxr serve key create`),
  and two-minute 64-character `mxr web` codes (printed in the terminal, never placed
  in the launch URL). `--remote-host` legacy token URLs are rejected with an instruction
  to use `mxr connect`. Nothing binds locally; TLS is the remote operator's job.
- Hosted management: `Settings` → `Devices & passkeys` (`/settings/devices`,
  `clients/web/src/features/settings/RemoteAccessSection.tsx`) calls `/api/v1/remote/access/*`
  to register, rename, and delete passkeys (with WebAuthn Signal API sync), issue QR
  codes, approve or reject waiting browsers and `mxr connect` pairings, revoke paired
  CLI clients, and sign out with server-side session revocation and `Clear-Site-Data`.
  Management routes under `/api/v1/remote/access/*` require `ProofKind::BrowserCookie`
  with strict same-origin `Origin` (rejecting `NativeBearer` callers); device- and
  key-backed cookies also require `remote_admin`, plus all four mail grants
  (`mail_read`, `mail_send`, `mail_triage`, `mail_ai`) to register or rename passkeys,
  issue QR codes, or approve waiting browsers.

`mxr web` on a paired installation does not use the local bridge token. The
browser receives `__Host-mxr-session` after the POST; the native credential
never enters browser storage. A reverse proxy must preserve `Host` and resolve
the gateway's tailnet name with its own resolver. Caddy in an LXC often uses
the LAN gateway, which cannot resolve MagicDNS; add
`resolvers 100.100.100.100` to the upstream transport and keep the TLS SNI.
Otherwise the proxy returns 502 with `lookup …: no such host` while the
gateway is healthy.
- Port conflicts fail unless `--auto-port`; the bound port is written to
  `<config_dir>/bridge-port` for the Vite proxy and scripts.

## Auth

1. The token lives at `<config_dir>/bridge-token` (0600), created on first use.
2. `GET /api/v1/auth/local-token` returns it to same-user loopback peers when
   `[bridge].auto_local_token` is on (default) and the browser request is
   same-origin or on `[bridge].cors_allowlist`. Disallowed browser origins
   (including cross-port localhost origins) receive `404` with no
   `Access-Control-Allow-Origin` header, while non-browser clients with no
   `Origin` or `Sec-Fetch-Site` still pass. The SPA calls it on cold start, on
   401, and after two consecutive unopened WebSocket `1006` closes, so local
   use never asks for a token.
3. Otherwise `#token=…` in the URL is stored and scrubbed from history, and
   `/settings/token` offers a field for the access key and shows `mxr web key`,
   the command that prints it. **Save and connect** checks the
   candidate against the bridge before storing it, then opens Now on a fresh
   page. A rejected token, connection failure, or blocked browser storage stays
   on the form with its own error; an invalid candidate preserves the saved token.
4. `#remote=<origin>` points the app at another bridge
   (`lib/tokenStorage.ts`). Any page can link there, so switching to a new
   origin asks for confirmation first, and the stored local token is cleared
   rather than sent to it: the remote link brings its own `#token=` or none.

The WebSocket authenticates with `Sec-WebSocket-Protocol: bearer, <token>`.
The socket starts before the handshake finishes on a first visit, so
`tokenStorage.onTokenChange` tells it to connect when the token lands.

## Desktop shell

`clients/desktop/` is a Tauri 2 shell for macOS. It is a window around this app,
not a second app: unsigned local builds run an external `mxr` binary, while
signed release builds bundle `mxr-engine` and `mxr-chime-player` beside the app
and still load the web UI from the bridge.
It is outside the root Cargo workspace (own `[workspace]`, `Cargo.lock` and
target dir) so workspace CI never builds tauri.

- Launch: runs `mxr web --session-json --no-open`, finds `mxr` on `PATH` plus
  `/opt/homebrew/bin`, `/usr/local/bin`, `~/.cargo/bin` and `~/.local/bin`,
  and loads the one URL it prints (never logged). No `mxr`, a failure or 15s
  without a URL shows `ui/down.html`, a single inline-CSS page with the
  command to start the daemon and a Try again link.
- Shortcut: Control+Option+Command+M by default. A choice made in Settings > Keyboard
  (`window.mxrDesktop.setShortcut`) wins over `MXR_DESKTOP_SHORTCUT`, which wins
  over the default. It focuses the window and navigates it to `/compose/new`, the deep link above,
  so it opens the same composer as `c`. Do not rename or break that route; the
  shell depends on it (`e2e/compose-send.spec.ts`).
- One instance (`tauri-plugin-single-instance`), window size and position
  restored (`tauri-plugin-window-state`). Closing hides the window; Command+Q
  quits.
- Trust boundary: no capabilities and no `invoke` handler, so no page gets
  Tauri IPC. `src-tauri/src/page/bridge.js` runs in the main frame before the
  app and defines `window.mxrDesktop`. It asks the shell for a fixed list of
  things through a navigation that the shell refuses and reads. Each request
  carries a token that changes at every launch. `on_navigation` allows only the bridge origin it was given and
  the down page; other `http(s)` and `mailto:` links open in the default
  browser through the opener plugin, and `target=_blank` never opens a window.
  Try again is a navigation the shell intercepts, not a command. The opener
  plugin is not registered, only its `open_url` function is used: the plugin
  injects a script that turns `target=_blank` clicks into IPC calls, which the
  shell denies, so links would do nothing.
- Title bar: the shell sets `data-desktop="macos"` on `<html>` and
  `data-desktop-fullscreen="true"` in full screen. The web CSS answers with
  `--desktop-titlebar: overlay`. Without that answer, as with an older remote
  bridge, the shell shows the standard title bar and removes the attribute.
- Dock badge: the `now` badge from `mxr modes rail --format json`, read every
  minute, on focus and after `window.mxrDesktop.refreshBadge()`.
- Menu bar: built from `core/keymap` (`src-tauri/src/menu.rs`), dispatching
  actions into the web registry by id. Modifier chords register as accelerators;
  single-key commands show their key as a badge on macOS 14 and later without
  intercepting typing.
- Start: when mxr stops under an open page, the strip offers **Start mxr**
  (`window.mxrDesktop.startMxr()`). The shell runs the same launch and answers
  with a problem or nothing; one launch serves every request made meanwhile. At
  the same address, the page stays and recovers by itself. At a new address, the
  shell opens the same route there, but only after a warning if the page has
  unsaved work. With a paired remote host there is no button.
- Updates: the shell installs an update but restarts only after **Restart
  now**, and only when the page has no unsaved work.
- Attachments: the page saves them with a blob and `<a download>`, which
  WKWebView only follows with a download handler. `on_download` accepts
  downloads that came from the bridge origin and writes them to `~/Downloads`
  without overwriting. Multiple downloads in one burst group into a single
  summary toast (`features/desktop/downloads.ts`).
- Plain http: the bridge is `http://mxr.localhost`, and App Transport Security
  blocks that in a bundled app. `src-tauri/Info.plist` excepts `localhost`
  and its subdomains and `127.0.0.1`, nothing else.
- Build: `cd clients/desktop && npm ci --ignore-scripts && npx tauri build --bundles app`
  (unsigned). CI is `.github/workflows/desktop.yml`.

## Serving and deep links

With `--features web-ui` the bridge serves `clients/web/dist` at `/` with a strict
CSP (`img-src 'self' data: blob: https:`, `connect-src 'self' ws://127.0.0.1:*
ws://localhost:*`, no inline script), returns 404 for `.map` and `.br` asset
paths at any depth, and falls back to `index.html` for client routes. CSP host sources cannot
hold an IPv6 address, so a page served on `[::1]` opens its own event socket
through `'self'`. Without a built SPA it serves
`core/web/src/spa_placeholder.html` from `core/web/spa-empty-dist/`.

`core/web/src/legacy.rs` still redirects v0.4 API paths, but only for API
clients. A browser navigation (`Accept: text/html` or `Sec-Fetch-Mode:
navigate`) always gets the SPA, so refreshing `/search`, `/rules` or `/drafts`
works. The redirect is a 308 so a POST keeps its method; browser navigations
never receive it, so a browser cannot cache it.

Dev: `cd clients/web && npm run dev` (Vite on 5173) proxies `/api` and the event
socket to the bridge found through `MXR_BRIDGE_URL` or the `bridge-port` file.
Without either, Vite stops with `bridge_port_not_found`. Start the daemon first.

## Routes

URL is the state. The reader is a child route of the list it was opened from,
so the list stays mounted (scroll and cursor survive) and `Esc` returns to the
exact origin, query string included.

| URL | View |
|---|---|
| `/m/<mailbox>` and `/m/<mailbox>/<thread>` | System lens: inbox, starred, sent, archive (All Mail), spam, trash |
| `/m/label/<slug>/<thread?>` | Label lens (slug keeps letters in any script) |
| `/m/saved/<slug>/<thread?>` | Saved search |
| `/search?q=…&mode=…` and `/search/<thread>?…` | Search results with the reader |
| `/reply-queue/<thread?>`, `/owed/<thread?>`, `/snoozed/<thread?>` | Triage lists on the same list+reader component |
| `/drafts`, `/screener`, `/invites`, `/subscriptions`, `/deliveries` | Triage pages (`/invites` renders Calendar with Month, Week, Agenda, and Invites views plus `All`, `CalDAV`, `Invites`, and `From mail` filters and confirmed CalDAV writes) |
| `/now`, `/messages/<thread?>`, `/todos/<thread?>`, `/newsletters` and `/newsletters/<thread>` | The modes; `/newsletters/item/<key>` is an item's reader. The old paths `/todo`, `/reading`, `/updates` and `/archive` redirect, keeping the thread, item and query string. |
| `/arrivals` | Arrival ledger with view and window switchers (`Since last visit`, `Today`, `Last 7 days`, `Needs sorting`, `What you taught`), a mode filter strip, mode-native thread links, and one-click Undo on past corrections |
| `/notices` and `/notices/<thread>` | Notices: the digest as Needs a look, Changed and Routine, with since below; the reader opens beside it. `/paper-trail` redirects here, keeping the thread |
| `/analytics/<dashboard>`, `/rules`, `/accounts`, `/diagnostics`, `/activity`, `/jobs`, `/settings/<section>` (including `/settings/devices`) | Tools |
| `/compose/new`, `/compose/<draft>` | Deep links that open the compose host |
| `/sender/<address>` | One person: your mail with them, promises and recent emails |
| `/records` | The answer box, the ledger of records by month and the record card. Not All Mail, which is `/m/archive` |

`features/mailbox/lenses.ts` turns the shell's sidebar items into typed lenses.
An unknown lens renders "No label by that name"; it never falls back to another
mailbox.

Triage lists pass a `rowAction` to `ListWithReader`, bound to `w`: **Wake now**
on `/snoozed` and **Done** on `/reply-queue`. `/snoozed` groups entries into one
row per conversation, so waking a row wakes every snoozed message in it.

## Layout

- Sidebar (248 px, icon rail below 1280 px): account switcher, mailboxes,
  triage, labels, saved searches (with unread counts), tools. Sections fold.
- Topbar: breadcrumb (lens, then subject), search, compose.
- Main: `features/mailbox/ListWithReader.tsx` for every mail list. With nothing
  open the list is full width; with a thread open it narrows beside the reader;
  below 1024 px or in full-width reader mode the reader replaces it.
- Right rail: context panels (sender, briefing, attachments, whois, ask the
  archive). Below 1024 px it overlays.
- Assistant: `features/assistant/`, a resizable pane beside the whole shell
  (`AssistantSplit`, parked while closed), closed until opened with `@`, `Mod+.` or
  the topbar button and kept across pages; an overlay drawer below 1024 px.
  Turns run in the daemon; the pane refetches on `AssistantUpdated` events.
  See [blueprint 25](blueprint/25-assistant.md).
- Status bar: connection, sync progress or a Sync button, live key hints.

Non-mail pages use `components/Page.tsx` (`Page`, `PageSection`, `PageTabs`).

## Install mxr as an app, and keep extensions out of its keys

### Install it

Chrome, Edge and Brave offer to install the web app when it is open. While
the browser can install it, the status bar shows **install app** and the
command palette has **Install as app**. Installed, mxr opens in its own
window. Hide the offer with its **×**; it stays hidden after that. Firefox
and Safari do not fire the install event, so the offer does not show there.

On iPhone, use Safari's Share menu → Add to Home Screen with **Open as Web
App** enabled. The manifest has a stable app ID, standalone display, and
touch icons. Hosted sign-in must use the server's browser-session cookie to
carry across installation; iOS does not copy Safari's localStorage into the app.

### Read opened mail offline

Open the app and the conversations you want while connected. Its service
worker saves the app resources, visited mail lists, and opened conversations on
that device. When the mail host is unreachable, saved reads stay available;
items that were not saved explain that they need a connection. The hosted app
shows an offline banner and refreshes its views when the host returns.

The private cache holds up to 200 read responses for up to 30 days, subject to
browser storage availability. It excludes authentication, account configuration,
drafts, attachments, and writes. Send and other mutations fail while offline;
they are not queued for replay. Sign-out, token replacement, workspace changes,
and rejected authentication clear saved mail. Cache keys contain read URLs,
not bearer-token headers, and each daemon protocol uses a separate private cache.

An app update offers an **Update** action. Finish editing before accepting it;
the worker waits rather than reloading an open composer automatically. The
daemon protocol check still applies when the app reconnects.

A reverse proxy that returns 403 when Tailscale is disconnected must add
`X-Mxr-Tailnet-Required: 1` to that network-gate response. The worker then
uses saved reads and the offline shell. Unmarked 401/403 responses remain
mailbox authority decisions and clear saved mail; never mark those responses
as a network failure.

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

## Keyboard

The person's keys (`keys.toml`) never hold up the first paint. The app caches
the last keymap the daemon served per bridge in `localStorage`
(`lib/actions/servedKeymap.ts`) and applies it while its modules load, before
`@/App` builds the labels it computes once (`components/navMap.ts`,
`components/sidebarRail.ts`); a first visit, or a browser with storage off,
starts from the definition's keys. The keymap request runs after the first
contentful paint and applies its answer to the same registry: every chord is
live at once, and the store's `version` makes hints, the palette, help and
status strips recompute without a reload. A cached record that isn't the shape
the daemon serves is dropped field by field rather than applied.

The generated definition ships as two modules, both built from
`keymap.generated.json` by `keymapPlugin.ts` so neither can drift from it:

- `virtual:mxr-key-index` is small and in the entry. It holds the ids, keys,
  aliases, scopes and strips the first frame's labels ask for
  (`definedShortcut`, `definedKeys`, `stripKeys`, the overlay helpers), so no
  label on the first screen waits for anything.
- `virtual:mxr-action-catalog` holds the labels, descriptions and groups the
  registry needs, and loads after the first contentful paint
  (`servedKeymap.scheduleActionCatalog`). `fromDefinition` and the registry
  exist only once it lands: before that a keypress runs nothing and claims
  nothing, and the status strip is empty rather than wrong. The person's keys
  are applied to both halves, so the chord that runs when the catalog arrives
  is the one their `keys.toml` names, with no flash of a default.

Neither module is the raw generated JSON, so the 176 kB `keymap.generated.json`
module that used to sit in the entry — including the TUI's own command mapping
— is no longer shipped at all.

`lib/keys/dispatcher.ts` is the app's one key dispatcher. Every key is an action
in the registry (`lib/actions/`), including list and reader motion. Only two
capture listeners sit in front of it: the right rail's `Esc` (closes the rail
before the dispatcher closes the thread) and `lib/keys/typeAhead.ts`. The
latter holds printable keys typed straight after `⌘K`/`Ctrl+K`, `/` or `g l`
for up to 1.5 s and types them into the palette field once it takes focus, so
"⌘K settings" does not lose its first letters. The message iframe forwards
its keystrokes to the dispatcher.

- An action is global or bound to scopes: `sidebar`, `list`, `reader`,
  `screener`. A scoped action names a `command`; the mounted view registers a
  controller with `useScopeController(scope, {command: fn})` and pushes its
  scope with `useShortcutScope(scope, active)`. `e` archives the focused row in
  the list and the open thread in the reader through the same verb.
- Chords use `KeyboardEvent.key` tokens (`?`, `G`, `#`, `g i`, `Mod+k`), so `?`
  and `/` never collide. Off macOS a `Ctrl+` chord also matches `Mod+`, except
  browser essentials (Find, Print, Save, tabs).
  A `macAliases` chord (`Ctrl+P` for the palette, `Ctrl+F` for the list filter)
  is bound and shown on macOS only, because off macOS those are the browser's
  Print and Find. `browserReserved.test.ts` has no exceptions: no binding takes
  a browser shortcut on any platform. The send dialog's override is a plain
  `O` (the TUI's `Ctrl-O` is the browser's Open File); the dialog holds no
  text field.
- Keys are ignored in fields, dialogs and menus, except global modifier chords
  like `⌘K`. A dialog animating closed no longer owns keys. While a palette,
  help, a mail dialog or an overlay composer is open the dispatcher stands down.
- Bindings follow the TUI's live handler (not its help text, which drifted).
  Deliberate differences carry a `tuiNote`, shown in help and the docs.
- The palette, help (`?`), status hints, Settings → Keyboard and
  `site/.../reference/keybindings.md` all read the registry. A unit test fails
  if the published table drifts; `UPDATE_KEY_DOCS=1 npm test` rewrites it.

Adding a key: add an action to the feature's `actions.ts` (or `paneActions.ts`
for motion), implement the command in the view's controller, done.

## Mail actions

`features/mail-actions/` owns acting on mail.

- `performMailAction(action, messageIds, options)` is the only mutation path.
  It records a pending operation, sends the request through the serial
  mutation queue, toasts success with Undo, refreshes every mail query family
  (`invalidateMailQueries`), and only then retires the operation.
- Views render server rows with pending operations projected on top
  (`pendingMailOps.ts`). The projection is lens aware: archive removes a row
  from Inbox but not All Mail; label removal only from that label's lens;
  trash and spam everywhere but their own lens. A failed operation is removed,
  so it cannot undo another action's effect, and a refetch mid-flight cannot
  make a row flicker back.
- Thread rows carry `message_ids`, so an action covers the whole conversation
  (TUI thread mode). A row is starred when any message in its conversation
  is, including messages outside the lens (a starred reply in Sent); the row
  names those in `starred_message_ids`, so its unstar (`MailTarget.unstarIds`)
  reaches them too. Starring stars the listed messages.
- Search results and saved searches in conversation view get their
  `message_ids` from `matched_thread_rows` in the bridge: every message of the
  matched thread, without trash and spam unless a match is there, and without
  drafts unless every match is one. The row shows the first message that matched; its
  count and unread mark describe `message_ids`. When an account's labels are
  unknown, the row covers the matches alone.
- `MailboxList` drops ids from the selection when their rows leave an
  unfiltered list. After a full batch of 1,000 it remembers the last row taken,
  and the next Select all starts after it. Clearing the selection forgets that
  row, unless a mail action ran since.
- Batches of 50 or more show one progress toast (`bulkProgress.tsx`). Its
  numbers come from `bulkProgressStore`, so an update never raises a toast
  again; two batches share the toast. All except Archive, Route and Snooze run
  as daemon mutation jobs;
  Undo sends every chunk, for at most 14 minutes (`UNDO_RUN_MS`), and says if
  a part was not restored. The daemon keeps a job's undo for 15 minutes
  (`JOB_UNDO_WINDOW_SECS`), so the client's 60 s decides only when an undo may
  start. Snooze undoes by waking the messages.
- Category, saved search, and subscription lists use daemon thread queries so
  conversation rows cover every message in scope across pages.
- `u` (or `z`) undoes the newest action for 60 s and survives rapid reloads
  through `sessionStorage` (`mxr.undo` in `undoMemory.ts`). Pressing `u` during
  a running archive sets a durable `stop_requested` flag in the daemon (staying
  stopped across restarts) and reverses completed batches incrementally. Snooze
  undo restores each message's prior wake time (D303). The daemon records undo for
  archive, trash, spam, read changes, stars, moves and label edits (moves and
  label edits restore the prior label set; a star restores each message's
  own prior star, so undoing a conversation star leaves an already-starred
  message starred). See `undoable_kind` in
  `core/daemon/src/handler/mutations.rs`.
- Verbs (`mailVerbs.ts`) are written once and used by the list, the reader, the
  bulk bar and the palette. Trash or spam of several conversations, and any
  batch over 20 messages, confirm first with a list of what will change.
- Dialogs (snooze, labels, move/route, unsubscribe, links, confirm) live in
  `dialogs/` and open through one store, so every surface opens the same one.
- Unsubscribe-and-archive shows the count from a `dry_run` of the same daemon
  request before it runs.

## Notices

`features/updates/` renders the digest as a notification reel.

- A row is the source, its fact and at most one trailing value. `trailingItem`
  (`digestView.ts`) picks it in a fixed order: already in Todos, the Todos
  affordance, the computed change, the first amount the fact leaves out, then
  a routine count. Anything else waits for the peek.
- The row's keys and More menu replace the trailing text while the row is
  focused or hovered on a wide screen with a fine pointer. A narrow or touch
  screen has no hover, so they always show.
- `Space` opens the peek under one row at a time (`UpdateLineRow.tsx`): the
  first four lines of the latest email (`emailPreview.ts`, read through the
  reader's `["thread", id]` query only once the peek is open), why the row is
  here, the numbers the mail quoted, parcel items and references, and the
  link and the email. `Escape` closes it, then a hint.
- Routine is one line until `Enter` opens it, and stays open for that visit.
  "Let go of all" lives in the header at every width and only while the digest
  has something to let go of.
- Subject-only lines ask for a gist with `requestRowGists(..., { automated:
  true })`. The daemon writes it and drops it unless every number in it is in
  the mail (`core/daemon/src/handler/gist_numbers.rs`); a dropped gist leaves
  the rule's fact on the row.

## Newsletters mode

- `features/reading/`: the edition (`ReadingRoute.tsx`: bands, You left off
  here, lead cards, digest links, Later via `?view=later`), the reader
  (`ReadingReader.tsx`: 66ch column, minutes left, progress line,
  Issue/Article, `R` original layout through the sanitized message view,
  engagement every 10 s and on leave, `h` highlights, and `HighlightToolbar.tsx`:
  a selection inside the article text offers Highlight and Highlight with note,
  and a selection equal to a saved highlight's words, which is what clicking a
  drawn highlight selects, offers its note and removal; Marginalia's are
  read-only. Notes and removals go over `/mail/reading/highlights/{id}/note`
  and `/remove`, with the daemon's undo) and the previews
  (`ReadingDialogs.tsx`: unsubscribe with evidence over the purge dry run,
  let go of all over the `SetModeDone` dry run, committing the same
  thread ids). Pure helpers live in `readingView.ts`.
- The reader renders the daemon's cleaned HTML (`ReadingItemDetailData.html`,
  or the article's) inline through `@planetaryescape/reader`, after
  `sanitizeReaderHtml` (`lib/sanitizeHtml.ts`): the email tag allowlist and
  tracker removal, remote images held until "Show images" or a trusted
  sender, and no `style`, `class`, `id`, relative links or relative images,
  so it can't restyle or navigate the app. With no HTML, or nothing left
  after sanitizing, it falls back to the daemon's paragraphs as text. The
  sender's layout (`R`) stays in the sandboxed iframe.
- Reader display (`ReaderSettingsMenu.tsx`, the **Aa** button): theme
  (Match app maps midnight, eclipse, light and paper to Ink, Night, Snow
  and Paper), font, size and line spacing, kept in `uiPrefsStore`
  (`readingDisplay`) as a client preference. Quote highlights are placed by
  matching their text in the rendered article, in the paragraph they were
  made in when the highlight has one (`paragraph` on the highlight, captured
  from the selection's start by `paragraphAnchor.ts`). The anchor is used
  only for mxr's own highlights shown in the view they were made in
  (`marksForView`), because each view and Marginalia number paragraphs
  differently; any other highlight marks its first match.
- The article is fetched only on `L` or the Article tab, or on `M` for a digest link whose article isn't saved (Marginalia needs it first), after the toast
  names the site; Read later in `b`'s Snooze picker saves a link and then fetches
  it so it reads offline.
- Scopes `reading` and `reading-reader` in `lib/actions`; swipe right is
  Later and left is let go on phones.

## Messages: identities, history and reply audiences

Open `/messages`, choose a person, then use the topic selector to choose a
conversation. `features/messages/api.ts` reads the people list from
`/api/v1/mail/people` and the selected page from `/api/v1/mail/people/page`.

Keep these address sources distinct:

- `PersonIdentity` discloses the addresses linked to a person.
- `Conversation` discloses the original From address of each message.
- `ConversationPeople` lists addresses recorded across the selected thread.
  This is history, not a fixed roster or the audience of the next reply.
- `MessageInfoDialog` shows one message's recorded From/To/Cc/Bcc roles.

People and Message info load the existing thread endpoint on demand and share
the `["thread", threadId]` query. The web serializer in `chrome.rs` omits empty
recipient vectors. For this response, omitted To/Cc means none were recorded;
omitted Bcc means it was not recorded in this copy. Neither an empty nor an
omitted Bcc list establishes that no blind copies were delivered. Test the
omitted wire fields as well as explicit empty arrays.

Choose Reply or Reply all to inspect the compact audience summary. Reply
preparation goes through the daemon's `PrepareReply`; shared rules in
`reply_recipients.rs` handle Reply-To and owned addresses. After preparation,
`ComposeEditorPanel` reads To/Cc/Bcc, From and account from the editable draft.
Do not derive that summary from the person row or thread-wide People list.
Messages gives the draft a thread-specific inline slot; `ComposeHost` docks it
under its source subject when that slot disappears. Returning to the source
conversation must preserve edited recipients and text.

Got it displays the daemon's planned text, To and From during its countdown.
Ordinary quiet topics show recency alone; the separate Quiet people band
remains. A quiet topic is not proof that the user read it or that no reply is
needed. The [Messages guide](../site/src/content/docs/guides/messages.md) owns
the user workflow.

## Messages loading and filter continuity

Press `f` to cycle Needs attention, All conversations, Your turn and Waiting
on them; Unread and Later than usual remain set. `g f` focuses the filter bar.
The `messages-filters` shortcut scope belongs to `MessagesRoute`, outside its
result branches, so cycling remains available while loading, empty or failed.
Do not move it into the populated list controller.

`MessagesBody` keeps the pane group, header, filter controls and open person
page mounted while a new view loads. A failed request replaces `MessagesBody`
with the header and an error page. `SelectionAdvance` resets removal tracking
for the new filter without remounting that tree. A change of view is not a
sync removing the selected conversation.

`features/messages/api.ts` keys list requests by account and filter. Its
placeholder can reuse rows only for the same account and turn; a different
turn gets `LOADING_MESSAGES`, and a different account gets no prior list.
History must never appear to be an attention answer while a request waits.
Counts and empty wording wait for the selected filter's answer.

A turn change or a first load shows the shared row skeleton in the existing list
column. An Unread or Later than usual toggle on the same turn keeps the previous
rows until the answer arrives, so no skeleton shows. The filter status line
reserves its height. Messages passes a zero minimum hold to
`useDelayedPending`, so ready data is not delayed to finish an animation.
Both list and person requests consume React Query's cancellation signal.

When testing a slow response, compare the filter element's DOM identity,
focus and rectangle before and after the transition. Also check rapid `f`
presses, an empty answer, failure, and a change of account. Backend latency
and layout continuity are separate checks; use
[Measure local mail views](contributing/mail-view-performance.md) for both.

## Reading a conversation

- Read messages collapse to one line; the newest and every unread message start
  open. `J`/`K` move between messages, `o` toggles one, `X` all.
- Quoted history and signatures fold, in text (`textSegments.ts`) and in HTML
  (`htmlQuote.ts`, Gmail/Apple/Outlook/Yahoo markers). `Q` and `S` show them.
- Views: formatted HTML (`H`), reader text (`R`), plain.
- HTML goes through `lib/sanitizeHtml.ts` (DOMPurify, no style exfiltration,
  tracker pixels stripped) into a `srcdoc` iframe with
  `sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox"` and
  a `script-src 'none'` CSP. No `allow-scripts`, ever. `allow-same-origin` is
  there to size the frame and forward keystrokes to the app, since the frame
  runs no script of its own.
- In Settings → Reading, set **Designed mail in dark themes** to Automatic,
  Always dark or Original colours. In a light scheme, Automatic shows the
  sanitized original. In a dark scheme, it adapts simple mail and uses a paper
  canvas for designed mail. Always dark uses a dark canvas. Original colours
  keeps the sanitized sender colors on a light canvas. New or missing
  preferences use Automatic. Saved choices remain unchanged.
- Use **Appearance** above a formatted message to choose Auto, Dark or Original
  for that message. **Use sender/default** clears the message choice and returns
  to the sender preference or global setting. To keep Dark or Original for a
  sender, choose **Always use Dark** or **Always show Original**. Reset that
  sender in the same menu or under Settings → Reading → Colours you chose for a
  sender. These preferences live in browser UI prefs, not daemon state.
- Remote images are blocked by default; `M` loads them for the thread and
  "Always from <sender>" remembers the sender in UI prefs.
- Inline `cid:` images load through `GET /mail/messages/{id}/inline-image?source=`,
  which serves only parts the daemon materialized for that message, and become
  `data:` URIs.
- Links (`L`), raw headers (palette), open original (`O`), export (palette),
  summary (palette, automatic for long threads only when an LLM is configured).

## Compose

- One host (`features/compose/ComposeHost.tsx`), inline under the thread, as an
  overlay, or fullscreen. `/compose/*` deep links open it.
- A new message focuses To; a reply focuses the body. The cursor belongs to the
  letter until you leave it: closing menus, dialogs, `⌘K`, or the assistant
  returns focus to the editor, and typing on composer buttons enters the letter
  (D306).
- Unsaved draft text mirrors to browser `localStorage` under
  `mxr.compose.unsavedDraftText` (up to 20 copies, 7-day TTL) so blocked saves,
  reloads, or crashes keep what you typed. If a reopened draft differs from the
  saved copy, a recovery banner pauses autosave and locks input until you pick
  **Keep saved draft** or **Use unsaved copy**; `Esc` closes without discarding
  the local copy. Copies clear on send, discard, sign-out, token change, and
  account removal.
- Autosave flushes on close and on switching targets. In-flight attachment
  uploads can be cancelled per file (`AbortController`). One send lock per
  session covers the safety check (with a `beforeunload` warning while checking)
  and the undo window, so a double press sends once.
- Saved forwards reopen in Drafts with the note editable and the original
  intact when re-rendering matches the stored HTML, or as a read-only preview
  otherwise (D308). Forwarding cleans forbidden HTML from received mail inside
  the HTML helper process while keeping valid received HTML byte-for-byte
  intact (D310).
- Send confirmation shows recipients, From and the safety verdict; BLOCKED
  needs an explicit override. Suggested collaborators add as Cc. Clicking Undo
  during the countdown stores the cancellation in the browser and retries until
  the daemon confirms **Send cancelled** or **Too late to stop it**, warning on
  `beforeunload` while unconfirmed (D309). The daemon scheduled-sends loop
  resets to a 45-second grace period after a pause or sleep of 5 seconds or
  more so pending Undo retries arrive before due mail transmits (D311).
- Compose shortcuts format per platform (`formatComposeShortcut`: macOS symbols
  vs `Ctrl+` labels off macOS).
- Send later goes through `POST /compose/session/schedule`, which parses the
  compose file like send does, so reply headers and invite answers survive.
  Scheduled sends appear on the Drafts page with a read-only preview dialog
  (`Esc` restores focus to the trigger) and refresh immediately after scheduling
  or cancelling.
- Send and remind uses the `message_id` the send response returns.

## Search

The search palette (`/`) shows live suggestions; Enter opens `/search`. Results
use the same list and keys as a mailbox. Operators render as removable chips,
sender/list/category facets narrow the query, the account scope applies, and
saved searches can be created, renamed, re-queried, pinned and deleted.
`g f` filters the loaded list in place (TUI `Ctrl-f`).

## Realtime

`lib/ws.ts` holds one socket with backoff and a heartbeat (the bridge answers
`ping` and releases the daemon socket when the browser goes away).
`hooks/useDaemonEventInvalidation.ts` handles the daemon's real events
(`NewMessages`, `MessageUnsnoozed`, `ModesChanged`, `LabelCountsUpdated`,
`Sync*`, `Operation*`, `ReminderTriggered`, `MutationReconciliationFailed`,
`EventsLagged`) and refreshes mail through `invalidateMailQueries`. `ModesChanged`
is how another client's move, mode Done or desk Done reaches this one; a client
that commits either must emit it once per affected account.

## Design system

- `styles/tokens.css` is the only place type, radii and density live. Colours
  are generated per theme: `styles/themes.ts` holds each theme's inputs (a
  base, an accent and a contrast level) and `npm run gen:themes` writes
  `styles/themes.generated.css`, which `tokens.css` imports and lint checks is
  current. Colours are complete values; Tailwind maps them once. The default
  theme is Midnight (neutral near-black with blue `--signal` accent, deeper blue
  `--action` for the main button, and `--selection` for the selected row, D271);
  light, eclipse and paper are alternates; `system` follows the OS live.
  `data-scheme` drives `dark:` utilities.
- Radii follow D206 (confirmed 2026-12-27): controls 6 px, rows 8 px, panels
  10 px, dialogs 14 px, with `rounded-full` reserved for people, dots, and
  counts (`scripts/check-shape.mjs`).
- Type uses the system font (`-apple-system`, San Francisco on macOS, Segoe UI
  on Windows, D271, confirmed 2026-12-27). Monospace (`--font-mono`) is used
  only for codes, raw headers, and the Vim editor. Type sizes come from the
  scale in `tokens.css`: `text-2xs` (12 px) through `text-xl` (20 px) for the
  app, `text-2xl` to `text-4xl` above that. A literal
  size such as `text-[13px]` fails `npm run lint` (`scripts/check-type-scale.mjs`,
  with `check-motion.mjs` beside it). A file that needs one goes on the
  script's `ALLOWLIST` with its reason; keep that list short.
- Editable fields on touch devices or screens narrower than 768 px use at least
  16 px text to prevent iOS focus zoom. Browser pinch-to-zoom remains available.
- Blue (`--signal` / `--primary`) means focus and links, `--selection` marks
  the selected row, and `--action` fills the main button; counts and unread
  marks use `--unread-marker`, which is the accent except in Paper (rust reads
  as error red there, so it is `--text-1`). Amber (`--cue` / `--warning`) is
  for warnings and due dates, and green (`--ok` / `--success`) for success.
- `components/Chip.tsx` is the one small label for a status or a membership
  ("In Todos", "from a rule", a label name): neutral by default, with
  `attention` and `success` tones, one height, radius and size. Pass `asChild`
  to make a link or button look like one. `components/ui/badge.tsx` still
  serves Settings and Compose; new mode UI uses `Chip`.
- A mode page is a `ModeHeader` (title, a one-line subtitle, right-aligned
  actions) over a `ModeFrame` whose `width` is `list` (72 rem), `reader`
  (980 px) or `wide`. `wide` pages split into `ModeColumns` once the page is
  1280 px wide, inside a `mode-page` container. `SectionHeading` is the
  section label (no capitals style, an optional count) and `KeyLine` the key
  hints at the foot of the page, on desktop only. `Page` shares `PageTitle` so
  every title has one size.
- `components/Avatar.tsx` draws a sender's initials in one neutral colour
  (`.avatar-tone`, D271).
- Teaching hints (`AnchoredHint`) sit in the flow under the thing they explain,
  never over a row.
- `styles/base.css` sits in the base layer. An unlayered reset there once beat
  every utility on buttons; keep it layered.
- Rows lay out by their list's width (container queries), not the window's.

### Row attention is separate from selection and completion

Shared rows (`components/Row.tsx`) mark the lit row with the `--ink-lamp`
background alone, with no leading-edge bar. Unread/unseen primary text is
semibold `--text-1`; read/seen is normal-weight `--text-2`. `components/rowTone.ts` also supplies the catch-up
row tone. An omitted attention field stays neutral rather than claiming seen.

Todos and Notices get `unread` and `seen_revision` from the daemon's exact
account/mode/row/revision ledger, including rows without an email. Inbox
and Messages still use message read flags. Opening an email from a mode,
Todos details, or a Notices peek calls `useMarkRowSeen`; moving the lit row
or opening reply compose does not. Opening transitions own the acknowledgment:
a new revision fetched while a view remains open must stay unseen until
the user closes and reopens it. Do not add a revision-dependent effect
that acknowledges every refetch.

The daemon decorates even cached list responses and Now rows with current
ledger state. Its lookup reads only the response's own row revisions, one
query per account and mode, not the lifetime receipt history. The hash
covers stable task/source evidence or update facts/folded mail/tracker
state, not every rendered label or client-side gist. D190 in the [decision log](blueprint/15-decision-log.md#d190-opening-a-to-do-or-updates-row-calms-that-revision)
owns the contract; the [bridge reference](../site/src/content/docs/reference/bridge.md#row-attention)
documents the request.

Check this behavior without adding another browser spec:

```bash
cd clients/web
npm test -- src/features/todo/TodoRow.test.tsx src/features/updates/UpdateLineRow.test.tsx
```

Those component tests cover opening and delayed refreshes. The existing
`e2e/updates.spec.ts` journey checks that the acknowledgment persists through
a reload against the real daemon.

## Accessibility

- The mail list is a `listbox` with `aria-activedescendant`; DOM focus follows
  the active pane. Row controls are mouse affordances; every action has a key.
- Dialogs return focus to the pane that opened them.
- Enter and Space on a focused button, link or checkbox keep their native
  meaning. `prefers-reduced-motion` removes animation.
- Keep component accessibility assertions in Vitest. The Playwright suite
  covers cross-layer journeys and browser-only security, not axe sweeps;
  [its inventory](../clients/web/e2e/README.md) names the boundaries.

## Bundle

What the first screen downloads, measured on the production build (`npm run
build`; gzipped transfer as `vite` reports it):

| Chunk | gzip | Contents |
|---|---|---|
| `index` (entry) | 118 kB | the shell: sidebar, topbar, key dispatcher, key index, query client, WS client |
| `vendor-react` | 76 kB | react, react-dom |
| `vendor-tanstack` | 44 kB | router, query, virtual |
| `vendor-radix` | 44 kB | the Radix primitives the shell and lists use |
| `vendor-icons` | 11 kB | lucide, tree-shaken to the icons used |
| `index.css` | 23 kB | tokens, Tailwind output |

D271 removed the bundled Recursive web fonts (`recursive-latin-casl` and
`recursive-latin-mono`), saving about 182 kB on a cold visit by using the
system font stack.

Compose (editors, sanitizer, address parsing), the palettes, help, mail
dialogs, the assistant and the right rail load the first time they open
(`components/AppShell.tsx`). The editors are the two largest downloads in the
app — CodeMirror is 732 kB raw and Tiptap 377 kB — so nothing outside the
composer may import them, directly or through a shared dependency.

- **Keep the 290 kB key definition off the entry.** `keymap.generated.json` is
  the single largest module the app used to ship in the entry. `keymapPlugin.ts`
  splits it at build time into the 25 kB key index (labels and overlays) and
  the 54 kB catalog (the registry's labels and palette data, 10 kB gzipped),
  which `servedKeymap.scheduleActionCatalog` loads after the first contentful
  paint; the generated JSON itself is now imported only by tests and the docs
  check. The entry went 135 → 118 kB gzipped. Do not import the catalog from
  the entry, `navMap.ts` or `sidebarRail.ts`; they read the index.

- **Do not give `@tiptap`, `@codemirror` or `@lezer` a named chunk** in
  `vite.config.ts`. A named group also collects that group's dependencies, so
  `linkifyjs` (used by plain-text message bodies) rode inside `vendor-tiptap`
  and every thread route downloaded 637 kB of editor it never opened. Named
  chunks are only for libraries every route loads: react, tanstack, radix,
  icons. Everything lazy keeps Rollup's automatic chunking.
- **Keep a first screen's lazy chunk count low.** Rollup makes a chunk per
  shared module by default, so the Messages route pulled about thirty 1–7 kB
  files after the entry ran, each wave paying the round trip again: 2.07 s to
  3.5 s on Fast 4G at 150 ms RTT, which was most of its LCP. `build.
  rollupOptions.output.experimentalMinChunkSize` (25 kB) merges those into the
  chunks that import them; the entry grew 127 → 134 kB gzipped and the first
  screen lost about 500 ms. Check the count if a route's LCP budget moves.
- **Keep zod off the entry path.** The router uses small validators
  (`lib/searchParams.ts`) and `state/uiPrefsStore.ts` repairs the four stored
  Reading display fields itself instead of calling `parseReaderSettings` from
  `@planetaryescape/reader`, whose barrel pulls zod (about 26 kB gzipped).
  `uiPrefsStore.test.ts` fails if the two schemas diverge.
- **Don't defer the toast viewport.** Sonner's `Toaster` starts from an empty
  list and only sees toasts raised after it mounts, so mounting it late drops
  the Undo toast of whatever the person did first.
- **The first paint waits for no network answer.** `main.tsx` renders as soon
  as the bundle runs: auth and UI prefs come from storage, and the keymap from
  its cache (see Keyboard). The keymap request starts after the first
  contentful paint, and the daemon's keys take over without a reload. The full
  action catalog also arrives after that paint; until it does a key runs
  nothing and the status strip stays empty, rather than running or naming the
  wrong action.
- **System fonts only (D271).** The web app no longer bundles Recursive web
  fonts (`styles/fonts.css` was removed). Keep `@fontsource-variable/recursive`
  out of the web app bundle; only the marketing and docs site (`site/`) uses it.
- Budget: the entry chunk is 118 kB gzipped and the whole first screen
  840 kB transferred (from 850 kB in the round-4 build: the entry lost 18 kB
  gzipped and gained back 10 kB as the post-paint catalog). The keymap catalog
  must stay a separate chunk loaded after the first contentful paint;
  importing it from the entry, `navMap.ts` or `sidebarRail.ts` puts the
  176 kB generated module back on the first screen.
  Measured cold, back to back, on Fast 4G at 4× CPU against the 45k-message
  demo profile on a production build: Messages LCP 2.97 s → 2.89 s (1×:
  2.71 s → 2.63 s); the 80 ms is the entry's bytes, and the page is
  data-bound, so the 2.5 s target is not reached yet. Newsletters stays
  data-bound and unchanged within run-to-run noise: its reading query answers
  in about 4 s, so its LCP is 4.5–6 s whichever assets change.
  Raising either budget needs a measurement in the PR.
  `docs/web-app-rubric.md` row 9.2 still says 70 kB; the shell alone (router,
  query, key index, sidebar, topbar) is past that, so the row needs its
  owner's decision rather than a quiet rewrite. Use 120 kB as the regression
  line until then.

## Testing

- Vitest + Testing Library (`npm test`). Tests assert
  what the user sees or what reaches the network, using real `QueryClient`
  cache shapes; they mock modules with `vi.mock` (no MSW).
- Playwright (`npm run e2e`) runs journeys against a real daemon with the
  FakeProvider demo dataset (`scripts/e2e-server.mjs`). Ready PRs run
  `npm run e2e:engine`, a core subset; web changes on main and manual runs use
  the full Chromium suite. A green subset does not validate every permanent
  feature spec. Run affected journeys explicitly when changing a UI contract:

  ```sh
  cd clients/web
  npm run e2e -- e2e/draft-provenance.spec.ts e2e/teaching.spec.ts e2e/wide-layout.spec.ts
  ```
- WebKit: the desktop shell renders with Safari's engine (WKWebView), so the
  suite also runs on Playwright's WebKit. The project is opt-in:
  `npm run e2e:webkit` runs the whole suite and `npm run e2e:webkit:engine`
  the cross-engine subset (navigation, keys, compose, reader, Newsletters, motion,
  one theme of the design gate, accessibility, Messages, Todos, search,
  onboarding and offline banner). `npm run e2e` stays Chromium-only. Install
  the browser with `npx playwright install webkit`. Five tests skip on WebKit
  because they drive the Chrome DevTools Protocol: the three `large-list`
  budgets count V8 block coverage, and the two `delight` touch-swipe tests send
  touches through `Input.dispatchTouchEvent`. WebKit has no clipboard
  permissions, so `helpers/clipboard.ts` records `writeText` calls there
  instead of reading the clipboard back, and `openApp` retries a `goto` that
  WebKit rejects when the router redirects during load. CI runs Chromium only,
  so WebKit is a manual run: `npm run e2e:webkit:engine` for the subset or
  `npm run e2e:webkit` for the whole suite (554 tests at about 2 seconds each
  on one worker).
- Rust: `cargo test -p mxr-web`.

## Maintaining

- New bridge route: handler in `core/web/src`, OpenAPI entry in
  `openapi.rs`, test, then `npm run gen:types` and commit
  `clients/web/src/api/generated.ts` as the generator writes it (do not format it).
- New mail verb: `mailVerbs.ts` plus an action in `verbActions.ts`. It then
  works in the list, reader, bulk bar and palette.
- New list page: `ListWithReader` plus a `<route>.$threadId.tsx` child route
  rendering `ThreadPane`.
- Never edit `routeTree.gen.ts`; the router plugin writes it.

## History

- 2026-05: first release in eleven phases (see git history).
- 2026-09: rebuilt to `docs/web-app-rubric.md`. One key dispatcher, projected
  mutations, list+reader routes, reader folding and remote-image blocking,
  thread-aware paging, one compose host, token system and responsive shell,
  plus bridge routes for owed replies, whois, cadence, saved-search counts,
  mutation jobs, scheduled-send listing, archive questions and inline images.
