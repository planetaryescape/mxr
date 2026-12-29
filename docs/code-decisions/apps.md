# Web, Raycast and desktop apps

Paths are relative to the repository root.

### Desktop shell does not register the Tauri opener plugin, and grants no IPC
**Chosen**: Links open through a plain `open_url` function. The shell has no capabilities and no `invoke` handler, so neither the bundled down page nor the bridge origin can call Rust. "Try again" on the down page is a navigation that `on_navigation` intercepts.
**Rejected**: The opener plugin. It injects a script that turns every `target=_blank` click into an IPC call and cancels the click, which this shell denies, so links would silently do nothing.
**Where**: `clients/desktop/src-tauri/src/lib.rs`, `open_url` and the builder setup; `navigation.rs`

### The desktop webview may only show the bridge origin and the bundled down page
**Chosen**: Navigation to any other origin is refused and web links go to the default browser. A download is accepted only if it is a blob the web app made or a file the bridge serves, and the saved name uses only the last path component the page suggested, never overwriting an existing file.
**Rejected**: Letting the webview browse freely, or trusting the page's suggested path.
**Where**: `clients/desktop/src-tauri/src/navigation.rs`; `downloads.rs`, `is_from_bridge`, `destination`

### Desktop global shortcut is Control+Option+Command+M
**Chosen**: An unusual four-key chord, which the person can change in the app or with `MXR_DESKTOP_SHORTCUT`. The choice made in the app wins.
**Rejected**: Command+Shift+M. It is "Move to" in Mail and "switch profile" in Chrome, and a global shortcut would steal it from every app.
**Where**: `clients/desktop/src-tauri/src/shortcut.rs`, `default_shortcut`, `chosen`

### The desktop shell gives the keyboard back to the page after a window style change
**Chosen**: On macOS, `tao` gives the keyboard to its own empty view each time the window style changes: when the title bar changes, and when the window leaves full screen. No shortcut then works until you click in the page. The shell hands the keyboard back on the main dispatch queue, because `tao` queues the full screen change there first.
**Rejected**: Focusing the page straight from the resize event, which runs before the queued style change and is undone by it.
**Where**: `clients/desktop/src-tauri/src/native.rs`, `focus_page`

### Desktop never logs the web URL or stderr from `mxr web`
**Chosen**: stderr can carry the one-time URL, so it is dropped and never logged.
**Rejected**: Logging it for diagnosis.
**Where**: `clients/desktop/src-tauri/src/mxr_cli.rs`, the `mxr web` runner

### Start mxr in the Mac app runs the normal launch and leaves the page open
**Chosen**: The page can ask the shell to start mxr, with no input except the request to answer. The shell runs `mxr web --session-json --no-open`, as it does when the app opens. Requests made during a start share it. If mxr returns at the same address, the shell does nothing more, because the page recovers by itself. If the address is new, the shell opens the same route there. If the page has unsaved work, it first refuses once with a warning, because the old address is gone and nothing on that page can be saved any more. A remote mailbox is refused.
**Rejected**: Loading the page again, which loses typed text. Waiting for the draft to save, as the update restart does: with the old address gone, that save can never finish.
**Where**: `clients/desktop/src-tauri/src/engine_start.rs`; `lib.rs`, `start_engine`; `clients/web/src/features/desktop/startMxr.ts`

### The desktop menu command does nothing until the page says it is ready
**Chosen**: The menu runs a script that dispatches an action id once the page has set `mxrMenuReady`. Before that, or on the down page, the command is a no-op.
**Rejected**: Navigating away to run the command.
**Where**: `clients/desktop/src-tauri/src/menu.rs`, `menu_action_script`; `clients/web/src/hooks/useDesktopMenu.ts`

### Closing the desktop window unloads the hidden WebView after 60 seconds
**Chosen**: `CloseRequested` hides the main window and starts a 60-second idle timer in `WindowLifecycle`. Reopening within 60 seconds shows the existing window immediately. After 60 seconds hidden, `unload_hidden_main` records the last same-origin bridge route and destroys the `WebviewWindow` so WebKit tears down its `Web Content` and `GPU` helper processes while `RunEvent::ExitRequested` (`code: None`) keeps the lightweight Rust shell alive for Dock reopen, global shortcut, or menu activation. Reopening recreates the window, re-runs `mxr web --session-json --no-open`, restores the saved local route when the origin still matches, and replays any pending compose or menu action after `PageLoadEvent::Finished`.
**Rejected**: Keeping `WKWebView` alive indefinitely after `Cmd+W` (retains hundreds of MiB in WebKit helper processes while closed), or destroying the window immediately on `CloseRequested` (loses state on quick close-and-reopen).
**Where**: `clients/desktop/src-tauri/src/window_lifecycle.rs`, `WindowLifecycle`; `clients/desktop/src-tauri/src/lib.rs`, `show_main`, `schedule_hidden_unload`, `unload_hidden_main`

### Raycast reads never mark mail seen or visited
**Chosen**: Raycast lists read the daemon's ready-made views and send no "seen" or "opened" signal. The thread pane only reads and never calls `setRead`, caches nothing, and fetches only for the selected row.
**Rejected**: Marking on read, which would clear the web app's "since you were last here" lines for mail the person only previewed.
**Where**: `clients/raycast/src/bridge/modes.ts`; `clients/raycast/src/components/pane.tsx`

### Raycast sender text is escaped and images never load
**Chosen**: Sender-controlled header text (subject, names, file names) goes on one line and is escaped so it cannot become an image, link or heading. HTML mail is converted without images; an image becomes its alt text, never the remote address. Initials for avatars are restricted to letters and digits because `getAvatarIcon` writes them into SVG unescaped.
**Rejected**: Rendering remote images or raw header text (tracking pixels, markdown injection).
**Where**: `clients/raycast/src/components/body.ts`, `markdown.ts`, `faces.ts`

### Raycast reply is handed to the daemon, not held by the extension
**Chosen**: Send-later hands the reply to the daemon at `sendAt`, and "open in web composer" stores a local draft. Leaving the form must not discard a reply the daemon already owns.
**Rejected**: A client-side timer, which would lose the undo window when Raycast closes.
**Where**: `clients/raycast/src/bridge/compose.ts`; `clients/raycast/src/components/ReplyForm.tsx`

### Compose send takes one per-session lock held in a ref
**Chosen**: A ref lock taken before the first await is held from the first Send press through save, safety check, confirm dialog and undo window until the send settles or is cancelled. Scheduling takes the same lock. Held chords run once.
**Rejected**: React state for the lock (two presses in one tick both see it unset), and relying on the editor's own send hotkey, which bypasses the surface's `busy` gate.
**Where**: `clients/web/src/features/compose/session/useComposeSend.ts`; `composeShortcuts.ts`

### Only the send itself can fail a send
**Chosen**: Reminder, archive and closing the composer after a send report their own trouble. The post-send safety check starts only once the send is committed and is never awaited.
**Rejected**: Letting a later failure reach the send failure path, which would put a sent reply back and invite a second send.
**Where**: `clients/web/src/features/compose/session/useComposeSend.ts`

### Esc and the discard prompt never destroy a draft
**Chosen**: Esc on a proof keeps the user's text and on the help line closes the line. The discard prompt is yes/no (`y` discards, `n` keeps) and Enter runs the focused option, so Enter never discards from Cancel. Leaving a conversation saves the reply onto it and shows no sheet; only a failed save keeps the sheet open.
**Rejected**: Esc discarding, or a sheet thrown over the list on Back (a phone's Back would look dead).
**Where**: `clients/web/src/features/compose/ComposeHost.tsx`; `ComposeEditorPanel.tsx`

### The composer closes when a send is queued
**Chosen**: The undo window runs with the composer closed, so the list has focus and `u` or `z` cancels. Cancel opens the composer again with the saved draft, in the surface it had. If another message is open by then, the cancelled one stays in Drafts.
**Rejected**: Keeping the composer open for the window. The body kept focus, so `u` typed a letter, and any edit changed the draft's revision and made the send fail with "Draft changed in another editor". Focus and Messages already moved on when a send was queued.
**Where**: `clients/web/src/features/compose/ComposeHost.tsx`; `session/useComposeSend.ts`

### The daemon holds a queued send too, and the page takes it back before it sends
**Chosen**: When a send is queued, the page schedules the stored draft for 20 s after its undo window (`undo_window: true`). The daemon moves a held time to at least 60 s from its own clock, so a wrong browser clock cannot end the undo window early. Before it sends or cancels, the page cancels that schedule. The daemon's cancel succeeds only while the draft is unclaimed, so one side sends. The answers: cancelled, so the page sends, with the reminder and archive it already handles. Refused at the start with a 4xx (a gateway without the grant), so the page alone holds the send and warns before the tab closes. Started (422), so the daemon is sending and the page sends nothing. Nothing waiting (404), so the send was stopped elsewhere and the page neither sends it nor says it was sent. Daemon away: a hold that landed sends when the daemon is back; a hold with no answer is kept in the composer and cancelled when the daemon is back. Undo says "Send cancelled" only after the cancel succeeded, and it keeps trying for five minutes while the daemon is away. A tab that closes with a held send forgets its private copy, because the daemon owns the message. A send with a safety override is not held, because the daemon would block it.
**Rejected**: A page timer alone, which loses the send when the tab closes or crashes. The daemon as the only sender, which needs the override token, the sent id for the reminder, and a timer finer than the 60 s flush.
**Where**: `clients/web/src/features/compose/session/heldSend.ts`; `useComposeSend.ts`

### A composer starts its session with the workspace the page already knows
**Chosen**: Every response names the workspace, so `startComposeSession` sends that name at once. The bridge refuses a compose command from another workspace before it does anything; the page then asks for the current one and starts again. The first compose of a page that has had no response still asks first.
**Rejected**: Asking for the status and the workspace before each composer, which cost one round trip and checked nothing that the bridge does not check itself.
**Where**: `clients/web/src/features/compose/api.ts`; `core/web/src/workspace_owner.rs`

### Compose reopen reads the saved file, and a refresh after an outage does not reload it
**Chosen**: Reopening an intent (undo send, reopened reply) reads the saved file, not the first-loaded session. Loading again resets the editor and drops typed text, so it is never part of recovery after an outage. Autosave flushes when the tab is hidden and on teardown, and stops writing once the file is gone.
**Rejected**: Reusing the first-loaded session; waiting for the 3 s debounce on hide or teardown.
**Where**: `clients/web/src/features/compose/useComposeSession.ts`; `session/useComposeAutosave.ts`

### Compose autofocus never takes focus the user already placed
**Chosen**: Focus moves to the composer only from the mail list or reader (where `c` and `r` were pressed), never from a field the user chose.
**Rejected**: Always focusing the editor.
**Where**: `clients/web/src/features/compose/session/useComposeAutofocus.ts`

### The draft text region uses the daemon's body split, and recipients stay one comma-joined string
**Chosen**: `textRegion` cuts the body exactly as `split_body` does (first `--` line or forward header), so web and daemon agree on what the user wrote. The recipient field keeps the comma-joined string as source of truth; names containing a comma fall back to the bare address.
**Rejected**: A web-only split or a structured recipient list.
**Where**: `clients/web/src/features/compose/assist/textRegion.ts`; `RecipientField.tsx`

### A draft whose body is supplied HTML opens as a preview, not in the markdown composer
**Chosen**: mxr preserves such a document byte for byte on the way to the wire, so the bridge refuses to open it. The web shows a sandboxed preview with scripts off and remote URLs blocked, and recognises the refusal by shape rather than `instanceof`.
**Rejected**: Converting the HTML to markdown, which would rewrite the message.
**Where**: `clients/web/src/features/compose/HtmlDraftNotice.tsx`

### Model-written spans stay marked until the user edits them, in one editor transaction
**Chosen**: Spans are owned by the draft and mapped through each edit. Document and marks change in one transaction. Selection is reported only by the Markdown editor so a stale selection cannot steer help after switching to the rich editor.
**Rejected**: Installing marks before the text (they would be checked against the old document).
**Where**: `clients/web/src/features/compose/assist/modelSpans.ts`; `codemirror/CodeMirrorComposeEditor.tsx`; `ComposeEditorPanel.tsx`

### Lists find the lit row by id, never by position
**Chosen**: The lamp row, the cursor and the done-advance are keyed by row id. A row that left falls to the first row until `useAdvanceOnRemoval` moves to the neighbour. A pointer-folded row still draws but no longer counts. A list row's identity is its thread, not the message that represents it.
**Rejected**: Index-based cursors, which jump on refetch, search re-ranking and sync.
**Where**: `clients/web/src/features/now/nowItems.ts`; `mailbox/rowKey.ts`; `hooks/useAdvanceOnRemoval.ts`; `todo/TodoRoute.tsx`

### Long lists window their rows, keep the lit row mounted, and use a stable item key
**Chosen**: A band mounts a screenful (spike S4: with 5,000 people the browser's style and layout, not React, cost a `j`). The lit row stays mounted wherever it is, because a phone hides the list while a person page is open. `getItemKey` is stable per list; an inline function made the virtualizer recompute every position on every scroll frame.
**Rejected**: Rendering all rows; an inline key function.
**Where**: `clients/web/src/features/messages/MessagesList.tsx`; `mailbox/MailboxList.tsx`

### Messages scroller is a callback ref held in state
**Chosen**: A callback ref into state. React attaches a parent's ref after its children's layout effects, so with a ref object the bands mount without their scroller and, with nothing else re-rendering (daemon stopped), stay empty.
**Rejected**: A ref object.
**Where**: `clients/web/src/features/messages/MessagesRoute.tsx`; `hooks/useScrollFade.ts`

### Messages: opening restores an unsent reply only on an explicit open, and view changes keep the pane
**Chosen**: Opening a row with an unsent reply opens the conversation and brings the reply back inline, but moving the lamp with `j`/`k` never takes the keys. Changing a view is not a sync removing the selected conversation, so the pane tree and open conversation are kept across views, never presenting history rows as attention or one account's mail as another's. A default topic page is reused as that topic's page.
**Rejected**: Resuming on selection; resetting the pane on view change.
**Where**: `clients/web/src/features/messages/MessagesRoute.tsx`; `messages/api.ts`

### The focus queue treats a failed source as an error, not a finish
**Chosen**: The queue starts with whichever source answers first and adds the other later. A failed source cannot prove nobody is waiting, so it is a retryable error. The last conversation left is set aside rather than shown again.
**Rejected**: Waiting for both sources, or calling an empty queue finished.
**Where**: `clients/web/src/features/focus/useFocusSession.ts`; `focusQueue.ts`; `FocusRoute.tsx`

### Desk and place sweeps follow the daemon's removal rules
**Chosen**: Archive, snooze, trash and moves remove owed and new-from-people rows as they leave the inbox. A promise stays until resolved whatever happens to its thread, so due rows leave only for trash and spam. The web app limits sweeps to the selected Updates sender and account. The daemon shows a preview before the user confirms. Use `mxr sweep` to sweep a whole place.
**Rejected**: Treating every row alike or adding a whole-place sweep to Updates.
**Where**: `clients/web/src/features/desk/deskRows.ts`; `places/SweepDialog.tsx`

### Undo is a single slot that is claimed, retired once, and never reaches past an irreversible change
**Chosen**: `u` undoes the newest reversible action (a send in its window or the last mail change). Running an undo retires it, from key or toast, and clears only itself. A change that cannot be undone retires the previous undo. Each verb is either reversible or marked irreversible with a reason and always confirms first.
For a daemon-backed mail Undo, the browser checks its 60-second deadline before it restores the list or sends the request. The browser starts its timer when it offers Undo. Retry gets a new 60 seconds. The daemon starts its own timer when it applies the change, and the reply omits that deadline. For a change of many parts, the daemon keeps every undo for 15 minutes after the change ends.
**Rejected**: A history stack, which lets `u` undo an older action than the user expects.
**Where**: `clients/web/src/features/mail-actions/mailUndo.ts`; `verbFeedback.ts`; `state/undoStore.ts`

### Mutation toasts and refreshes go through one serial queue; large batches run as daemon jobs
**Chosen**: Every mail mutation records a pending operation (instant UI), goes through the serial queue and refreshes every mail query family. Batches over a threshold run as a daemon job (TUI parity) so the daemon chunks provider calls and reports progress. Archive projects like every other mutation, so its row leaves at once (D143, blueprint 26); `archivesInFlight` is what stops a second `e` on the same message from starting a second operation. Archive stays off the job path because its reviewed operation already runs as one.
**Rejected**: Parallel requests per surface; keeping an archived row until the daemon confirms, which #384 added for the review dialog that D143 removed.
**Where**: `clients/web/src/features/mail-actions/mailMutations.ts`; `mailMutationJobs.ts`; `mailQueryInvalidation.ts`; `pendingMailOps.ts`

### A web Archive stops waiting after 60 seconds and hands off to Archive recovery
**Chosen**: One 60 second limit covers the overlap check, the review, the submission and the outcome polls. At the limit the web app aborts the open request and releases the serial mutation queue. Before the submission, the error says mxr did not start the archive. From the submission on, the warning says the outcome is not confirmed, and the operation stays in the browser journal. An Archive that includes a message of a retained operation that is still running, or has no acceptance, first queries that operation and does not start while it stays that way. An unreadable journal skips this check. Items that a finished run left `unknown` or `provider_succeeded` do not block.
The recovery button lives in the top bar, above the area used for toasts. The dialog names each retained archive, says in words how it stands (D299), keeps the ids under "Details for a bug report", and dismisses any warning for an operation it displays. The button shows a warning icon when recovery needs attention. The dialog shows the error details.
**Rejected**: No limit: a running Archive held every later mail action in the tab. Reporting the limit as a failure: the daemon can still finish the work. Blocking every unsettled receipt: nothing settles an `unknown` item yet, so the browser could never archive that message again. Failing every Archive on an unreadable journal: one bad record would disable Archive, and the recovery panel already shows that error.
**Where**: `clients/web/src/features/mail-actions/archiveRecovery.ts`, `ArchiveRecoveryPanel.tsx`, `archiveUnsettled.ts`, `mutationFailure.ts`, `clients/web/src/components/Topbar.tsx`, `AppShell.tsx`

### While the daemon is down, mutations fail at once instead of queueing
**Chosen**: React Query counts as offline when the daemon is down; mutations fail immediately with a toast saying what cannot run and what is safe. "Online" means the daemon answers, replacing the browser's online/offline events.
**Rejected**: React Query's default, which parks mutations and replays them on reconnect (a hidden queue).
**Where**: `clients/web/src/lib/queryClient.ts`; `lib/daemonAvailability.ts`

### One keydown dispatcher, with held-key, text-field and overlay rules
**Chosen**: Only moving and scrolling repeat on a held key (a held `e` must not empty a list). A repeat never starts or extends a chord. Modifier chords work from text fields and closing dialogs, editing chords stay with the field, and Radix dialogs animating closed (still mounted, focus inside) no longer own keys. A palette or dialog owns the keyboard from the moment it opens, and type-ahead after the palette key is inserted as input so Enter picks from the filtered list. Single-character shortcuts turn off with `single_keys = false` (WCAG 2.1.4). Off macOS Ctrl is `Mod`, and browser essentials are never claimed for a Ctrl chord.
**Rejected**: Per-page key listeners (kept only in an allowlisted test list), and bare-letter shortcuts that cannot be disabled.
**Where**: `clients/web/src/lib/keys/dispatcher.ts`; `typeAhead.ts`; `chord.ts`; `hooks/useKeyDispatcher.ts`

### What is typed while a composer opens is held until a field takes focus, however long the session takes to start
**Chosen**: From the moment a compose intent is set, plain keys are captured, shown in the opening composer, and delivered to the first field of the composer that takes focus: an editor gets one character at a time, an input gets each line and an Enter between lines, and a textarea gets all of it at once. CodeMirror receives each character as a keydown (vim may take it) and then through `INSERT_TYPED`, because `execCommand` text was reverted when the editor re-rendered. Esc cancels, a click elsewhere hands the keys back, and a failed session stops the capture. Once the composer has mounted, the capture also stops after 5 s without a focused field. A composer that opened itself (Focus) does not hold keys, because the page's verbs are what the person is pressing. The editors drop the echo of a value they sent earlier (`editorEchoes.ts`) so a late render cannot write it over newer text.
**Rejected**: `holdTypeAhead`, the palettes' version, which gives up (after 1.5 s, or 10 s for the assistant, whose code can load late) and only writes to text fields; suspending shortcuts without keeping the text. Until this, an inline reply left shortcuts live while the daemon started the session, so `r` and a word starting with `e` archived the email.
**Where**: `clients/web/src/features/compose/typedWhileOpening.ts`; `editorEchoes.ts`; `ComposeHost.tsx`

### An overlay whose code is loaded renders in the same frame
**Chosen**: `lazyNamed` renders the component directly once its loader has run, and falls back to `React.lazy` only when it has not. The shell preloads the overlays once the page and its first data are shown, or after 6 s.
**Rejected**: Plain `React.lazy`, which suspends on its first render even when the module is loaded; React then holds the fallback for 300 ms, and keys typed in that window were dropped. Preloading at the first idle moment, which made nine files compete with the first data on a slow connection.
**Where**: `clients/web/src/lib/lazyNamed.tsx`; `components/AppShell.tsx`; `lib/pageCode.ts`, `afterFirstData`

### The page's own code is requested with the entry, from a small generated script
**Chosen**: The build writes a script that maps each path to the files of its route and adds a `modulepreload` for them, so the route's code downloads beside the entry. The start page follows the home setting. The script is a file because the content security policy forbids inline scripts.
**Rejected**: Waiting for the router, which asks for the route's code only after the entry has run. Preloading the main routes on every page, which downloads code the page does not use.
**Where**: `clients/web/src/lib/routeCodePlugin.ts`; `vite.config.ts`

### All tabs share one event stream
**Chosen**: One tab holds a Web Lock and the event stream, and passes each event, the cursor and the connection state to the others over a `BroadcastChannel`. A browser allows six connections to one HTTP/1.1 host, so a stream for each tab left the sixth tab with no connection for its mail. When the holder closes, the next tab continues from the last event. A tab that gets no answer for 4 s takes the lock, because a browser can freeze a background tab. Without Web Locks (a plain HTTP address that is not localhost) each tab keeps its own stream.
**Rejected**: Closing the stream in a hidden tab. New-mail notifications are sent by the page from the stream, so they would stop. A `SharedWorker`, which would need its own bundle and its own copy of the sign-in and reconnect rules.
**Where**: `clients/web/src/lib/eventShare.ts`; `lib/ws.ts`

### A mail change reloads the pages in view, once
**Chosen**: A mail list keeps the pages it has loaded. After a change it reads the pages in view and 50 rows on each side, and joins them to the others by row, so no row is skipped or repeated when offsets move. The other pages are read when they come into view. The page's own change and the daemon's event for it cause one reload: the change waits up to 700 ms for its event. A hidden tab marks its lists as old and reads them when it is shown.
**Rejected**: Reading every loaded page again, which sent 50 list requests for one archive with 25 pages loaded. Offsets corrected in the client, which another client's change makes wrong.
**Where**: `clients/web/src/features/mailbox/mailboxPages.ts`; `mailbox/useMailboxQuery.ts`; `mail-actions/mailQueryInvalidation.ts`

### After a restart the page is read once, when the event stream is back
**Chosen**: When mxr answers again, the page waits for the event stream (1.5 s at most) and then reads. A gap reported within 100 ms joins the same read. A change made between the read and the stream would otherwise be missed, or need a second read.
**Rejected**: One read when mxr answers and another when the stream connects.
**Where**: `clients/web/src/lib/daemonAvailability.ts`, `readAgainAfterGap`

### The rail carries what every page needs from the desk
**Chosen**: The rail returns the Screener's count and account, and the threads on the desk's Waiting lane. The daemon has already composed the desk for the rail's own counts. The sidebar shows the count, and "Not now" uses the list to offer "Bring back if nobody replies".
**Rejected**: Reading the whole desk on every page for one count.
**Where**: `core/daemon/src/handler/rail.rs`; `clients/web/src/components/Sidebar.tsx`; `features/desk/deskLater.ts`, `isWaitingOn`

### Keymap: a cached served keymap is rebuilt field by field, and a rejected one falls back to defaults
**Chosen**: The cached record is untrusted, so each entry is shape-checked and dropped if wrong. A keymap this build's registry rejects (a daemon from another release) must not take the keyboard away. Cached keys are applied before first render; the daemon's list arrives after first paint without blocking.
**Rejected**: Trusting browser storage; waiting for the request before painting.
**Where**: `clients/web/src/lib/actions/servedKeymap.ts`; `catalog.ts`

### Keys are read when they are shown or pressed, never when a module loads
**Chosen**: The person's keys change after modules load: the action catalog imports feature modules before the cached keymap applies, the daemon's keymap arrives after first paint, and Settings saves a remap while the app is open. So a key is never held in a module constant, and a component that reads one while rendering calls `useKeymapVersion()` to render again when the keymap changes. `ActionKey` does this itself.
**Rejected**: Remounting the page on a keymap change, which loses form and scroll state; keys fixed at module load, which kept the defaults for the whole session.
**Where**: `clients/web/src/state/keymapStore.ts`; `clients/web/src/components/ActionKey.tsx`; `clients/web/src/components/navMap.ts`

### Group and scope tables are Records so the compiler enforces them
**Chosen**: Records rather than arrays: adding a group or scope to the union without updating the table fails compilation. The Rust side checks scopes but not groups, so a misspelt group would otherwise appear in help as a new section.
**Rejected**: Arrays of known values.
**Where**: `clients/web/src/lib/actions/definition.ts`

### Web mirrors of daemon rules are kept in step by tests
**Chosen**: Some rules exist in both the daemon and the web: freshness words, the text region split, the sidebar lens ids, and the invite card (mirrors the TUI variant). Tests restate the daemon's cases. See issue `web-mirrors-of-daemon-rules`.
**Rejected**: Asking the daemon on every render; a shared crate for the TS side.
**Where**: `clients/web/src/features/freshness/copy.ts`; `compose/assist/textRegion.ts`; `mailbox/lenses.ts`; `thread/InviteCard.tsx`

### The mailbox sanitizer treats untrusted HTML and untrusted storage as hostile
**Chosen**: Markup placed in the app's own DOM drops style, class, id and name attributes (they could restyle or shadow the app), allows only web and mail links, and shows blocked images as a small note instead of an empty box (the sender learns nothing and text does not reflow twice). Message HTML runs in a sandboxed frame without scripts; keyboard focus is handed back by the page (`messageFrameFocus`). Assistant markdown is sanitised first and walked into elements. Only web addresses open from reading verbs.
**Rejected**: Trusting sender markup, or a script inside the frame.
**Where**: `clients/web/src/lib/sanitizeHtml.ts`; `features/thread/MessageBody.tsx`; `thread/messageFrameFocus.ts`; `assistant/markdown.ts`; `reading/readingVerbs.ts`

### Links never fetch on their own
**Chosen**: A Reading link opens the same issue or article from the URL but never fetches the article by itself (that tells its site you came). A To do link is highlighted in its email and never opened. The link preview loads nothing until the card is open.
**Rejected**: Prefetching or auto-opening links.
**Where**: `clients/web/src/features/reading/ReadingReader.tsx`; `thread/linkHighlight.ts`; `assistant/useLinkPreview.ts`

### An open email finds its parcel in one shared list
**Chosen**: `ParcelsProvider` holds one query for all parcels at the top of the app, as `AccountIdentitiesProvider` does for accounts. An email looks its id up in a map. The daemon sends `ModesChanged` after it scans new mail for parcels, so that event refreshes the list.
**Rejected**: A query in each email. Most emails have no parcel, but each one paid for the query. That added 4 to 6 ms to the opening of a cached conversation and broke the 75 ms limit in CI.
**Where**: `clients/web/src/features/deliveries/useParcels.tsx`; `clients/web/src/hooks/useDaemonEventInvalidation.ts`

### The hover preview is one state machine we own, as a Popover
**Chosen**: `usePreviewOpen` decides when the card opens and closes; Esc anywhere cancels it. The link is the Popover anchor, so Radix adds no click handling.
**Rejected**: A hover library, whose timers run separately for hover and focus, cannot be cancelled together and skip closing during a press.
**Where**: `clients/web/src/features/assistant/usePreviewOpen.ts`; `LinkHoverCard.tsx`

### Secrets never travel over the bridge
**Chosen**: LLM settings store the name of an environment variable, never the key; the panel says which CLI command stores one. The Marginalia token is checked then kept in the daemon's secrets file and never returns to the page. Opening in Marginalia sends the email only on `M`, and opens the tab on the keypress before the send finishes so the browser does not block it.
**Rejected**: Entering or echoing secrets in the page; sending mail text to Marginalia on view.
**Where**: `clients/web/src/features/settings/LlmRoutesPanel.tsx`, `LlmSettingsSection.tsx`, `MarginaliaSection.tsx`; `reading/readingVerbs.ts`

### Cached model output is keyed on the model policy
**Chosen**: The thread gist cache is keyed on what decides which model writes and what it may read, so a settings change never shows an answer written under the old policy. A reply records where it ran so it still says so after the model is switched.
**Rejected**: Keying on thread id alone.
**Where**: `clients/web/src/features/llm/useLlmStatus.ts`; `assistant/Copy.tsx`

### Sound is cached, rare and never audible outside an action
**Chosen**: One AudioContext created on first need and resumed inside a gesture; the player reads a cache and never subscribes; the chime setting is re-read when the page returns to view because the TUI and CLI share it. Sound changes are patches applied by the daemon, and a stale reply cannot overwrite a newer change. No voice outlasts the action; ramps never use a linear or zero set (they click).
**Rejected**: Subscribing the player to settings; a hard gain set.
**Where**: `clients/web/src/features/sound/player.ts`, `voices.ts`, `feedback.ts`, `api.ts`; `settings/SoundSection.tsx`

### Hints show once, one at a time, and never on arrival
**Chosen**: At most one hint at a time; a hint waits until the user has pressed a key or clicked on this page; dismissing one never reveals another. Dismissal writes to the daemon so every client agrees; the cache flips first and flips back on a failed write. Private windows show the hint again next visit.
**Rejected**: Per-browser dismissal only; stacking.
**Where**: `clients/web/src/features/hints/hintSlot.ts`, `api.ts`; `arrivals/useTrustHint.ts`

### The service worker caches reads only, never credentials
**Chosen**: Cache only the read URL, never bearer-token headers, only reads needed to reopen a conversation (never auth, drafts or actions). A token change deletes cached reads directly because the page may have no worker yet. A read finishing after sign-out cannot recreate the private cache. Old HTML is not kept per URL because hashed assets may be gone; offline navigations return the current precached shell.
**Rejected**: Caching per-URL HTML; keeping reads across accounts.
**Where**: `clients/web/src/pwa/service-worker.ts`; `pwa/offlineReads.ts`

### The Mac app takes a page update by itself until you touch the page
**Chosen**: When the page finds a newer copy of itself, the Mac app loads it at once if nobody has pressed a key, clicked or scrolled since the page opened. After that it asks, because a reload loses what you were doing. A browser always asks, because an update reloads every open tab and another tab may hold a half-written reply.
**Rejected**: Asking every time, which made people press Update again right after they updated the Mac app; updating without a question in browsers.
**Where**: `clients/web/src/pwa/offerUpdate.ts`

### Remote bridge links need explicit consent and never carry the local token
**Chosen**: A `#remote=` fragment on any page may only point the app at another bridge after the user consents; a remote link brings its own token or none.
**Rejected**: Honouring the fragment silently.
**Where**: `clients/web/src/lib/tokenStorage.ts`

### Bundle splitting: few shared chunks, no named chunks for the compose editors
**Chosen**: Small shared modules are merged (on Fast 4G at 150 ms RTT the Messages route pulled about thirty 1-7 kB files before first paint). Named vendor chunks are only for libraries every route loads. The compose editors stay unnamed, because naming @tiptap and @codemirror also pulled their whole dependency trees into the shared chunk.
**Rejected**: Default chunking; vendor groups for the editors.
**Where**: `clients/web/vite.config.ts`, `manualChunks`

### The speed gate runs against a production build with one budget
**Chosen**: Keydown-to-paint p95 budget 50 ms (rubric B1), measured on `vite preview` because React's development build adds owner-stack work users never pay. A slower CI runner sets its budget through `MXR_KEY_TO_PAINT_BUDGET_MS`. Each press must paint the expected result. The cached-reader check requires a rendered body from the selected conversation and holds new conversation reads. The optimistic mutation checks confirm that requests reached the test routes while those routes hold the replies.
The HTML iframe uses its themed background during load. The browser shows the body on its first render.
**Rejected**: Timing the next paint alone, which passes a key the app ignored; loosening the assertion.
**Where**: `clients/web/e2e/helpers/speed.ts`, `playwright.perf.config.ts`, `clients/web/src/features/thread/MessageBody.tsx`

### E2E processes: separate process groups and a shared demo account address
**Chosen**: `e2e-server` runs the daemon and Vite in their own process groups and stops them on SIGTERM because Playwright's default group SIGKILL never reaches them. The account uses the demo's own address so sent mail syncs as outbound. Hints are pre-dismissed because every spec shares one daemon.
**Rejected**: Default process handling; a separate address per spec.
**Where**: `clients/web/scripts/e2e-server.mjs`; `playwright.config.ts`

### `/api/v1/health` is exempt from the bearer requirement in the OpenAPI doc
**Chosen**: It is the one tokenless route, so it does not inherit the document-level bearer requirement.
**Rejected**: Marking all routes secured.
**Where**: `site/scripts/validate-docs.mjs`

### Unresolved merge markers fail the docs check
**Chosen**: Every markdown tree the repo publishes is scanned, because the decision log carried one to main twice.
**Rejected**: Scanning only the docs site.
**Where**: `site/scripts/validate-docs.mjs`

### Open conversations paint without waiting for or shifting on late modes and context
**Chosen**: `ThreadPane` waits for the thread page, `useDelayedPending`'s 150 ms skeleton delay and 400 ms minimum hold when shown, plus a 60 ms `CONTEXT_GRACE_MS` grace window when the body was not already cached, then paints `ThreadReader`. `ReaderModesLine` renders inline in `PageFrame`'s `freshness` slot alongside labels. If context is not ready at mount, `ThreadReader` keeps the message column fixed and shows `ContextChip` in `ThreadHeader` (`Reply owed`, `N promises`, or `Context`) with the full `ContextDetails` and promise actions in a popover.
**Rejected**: Blocking first paint on mode membership and context queries, or inserting `ContextBlock` above already-painted messages and shifting what the reader is looking at.
**Where**: `clients/web/src/features/thread/ThreadPane.tsx`, `CONTEXT_GRACE_MS`; `ThreadHeader.tsx`; `ThreadReader.tsx`; `context/ContextBlock.tsx`, `ContextChip`; `clients/web/src/features/modes/ReaderModesLine.tsx`.

### Raycast pins its resolved target, verifies workspace identity on both own-host and remote routes, and fails closed on invalid or changed selection
**Chosen**: The extension opens its connection with `connectMxr` from `mxr-sdk/node`, passing `currentDirectory()` (the Raycast data directory preference, `MXR_CONFIG_DIR`, or `~/Library/Application Support/mxr` when both are blank) as an explicit `configDir` with `env: {}` and `platform: "darwin"`. That keeps an empty preference on `~/Library/Application Support/mxr` instead of falling back to `~/.config/mxr` or guessing default port `42829` when `bridge-port` is missing (mapping `bridge_port_not_found` to "mxr is not running" when no custom folder was chosen, and to a data-folder check when one was), and fails with `invalid_connection_state` instead of falling back to local when `client-connection.json` is corrupt or malformed. When `selected` is present and `bridge-port` exists, the local shortcut runs only when `selected` records `host_id`, `workspace_id`, and `recovery_generation` and the local bridge proves the exact same `workspace_id` and `recovery_generation` via `GET /api/v1/mail/archive-operations/workspace`; all requests then send the verified `x-mxr-workspace` header (unless the caller supplies an explicit one) so a restored local generation cannot accept writes or syncs, and an unrelated local daemon never overrides the selected remote mailbox. Remote sessions verify `GET /api/v1/remote/ready` (falling back to `/api/v1/mail/archive-operations/workspace` on older hosts, or reporting an actionable `--public-origin` error on older bare gateways that return 404) once per session for `host_id`, `client_id`, `workspace`, grants, `accepting_mail`, and `web_enabled` (`webBase()` returns `undefined` when `web_enabled` is false so bare `mxr serve` never hands off a draft to a nonexistent browser composer). Once resolved, all target routes (unpaired local, own-host local, and remote) and the connection fingerprint stay pinned for the active command; `resolveSession` checks `session.dataDirectory !== currentDirectory()` for both `pinnedSession` and `pendingSession` so requests waiting on an opening connection also stop with `selection_changed` if the data folder preference changes, with caller abort signals honored on shared probes. `withCommandSession` wraps all view commands (and `useCommandSession` wraps widgets; no-view commands reset at launch) so reopening a command in a warm Raycast worker resets the pinned session, and clicking Try Again on `selection_changed` in `MailLoadError` restarts the root command boundary via an epoch key so rows, `useWebBase`, and `AccountDropdown` remount together without mixing workspaces.
**Rejected**: Passing `configDir: undefined` for an empty preference (which let `mxr-sdk` fall back to `~/.config/mxr` or guess port 42829), returning `pendingSession` without rechecking `currentDirectory()`, redirecting to any local bridge that answers `GET /api/v1/health`, re-resolving target routes or local ports on every request, leaving a stale `selection_changed` pin across reopened commands in a warm Raycast worker, resetting `pinnedSession` on retry without remounting the full command state, silently falling back to localhost on corrupt connection state, exposing `Open in mxr` against a bare gateway with no web app, or overwriting remote 404/grant errors with a generic local-update message.
**Where**: `sdks/typescript/src/connection.ts`, `connectMxr`, `readState`, `openOwnHost`, `verifyRemote`; `clients/raycast/src/bridge/client.ts`, `chosenDirectory`, `currentDirectory`, `openSession`, `startSession`, `resolveSession`, `connectionFailure`, `requestFailure`, `webBase`, `bridge`; `clients/raycast/src/components/session.tsx`, `useCommandSession`, `withCommandSession`, `useRestartCommandSession`; `clients/raycast/src/components/MailRow.tsx`, `MailLoadError`; `clients/raycast/src/bridge/mail.ts`, `getFreshCodes`; `clients/raycast/src/components/web.ts`, `useWebBase`; `clients/raycast/src/copy-code.ts`; `clients/raycast/src/sync-now.ts`; `clients/raycast/src/components/SyncAction.tsx`; `clients/raycast/src/widgets/now-card.tsx`.

### Raycast uses mxr-sdk as an outside app would
**Chosen**: The extension links `sdks/typescript` as an npm dependency and imports only its public entry points, so the tests and the bundle use the built package. Calls go through `bridge()`, which opens the connection with `connectMxr`, pins it for the command and turns SDK errors into `BridgeError` messages. SDK retries are off, because the views have their own refresh and retry. The Store export depends on the published version.
**Rejected**: Importing the SDK's source files or copying them into the Store export, which hid packaging faults and let the extension keep its own HTTP client.
**Where**: `clients/raycast/package.json`; `clients/raycast/src/bridge/client.ts`, `bridge`, `bridgeFailure`; `clients/raycast/scripts/export-store.mjs`

### Web app streams SSE first with `Last-Event-ID` and caches read-only views in bounded IndexedDB
**Chosen**: `mxr-sdk` owns the transport: `fetch`-based SSE against `/api/v1/events/stream` with Bearer auth, a 60-second idle watchdog, `event: reset` translated into `EventsLagged` full invalidation, and a fallback to the `/api/v1/events` WebSocket on `404`/`405`. `DaemonEventClient` adds the browser parts: it persists `Last-Event-ID` in `sessionStorage` and reconnects on `online`, `focus` and `visibilitychange`. `OfflineReadCache` persists only read-only mail queries (`now`, `mailbox`, `thread`/`threads`, `messages-mode`/`people`, `todos`, `updates`, `reading`, `records`) in IndexedDB capped at 30 days and 200 LRU entries scoped by `target::workspace_id::recovery_generation`, hydrates on mount/offline, clears on sign-out, workspace change, or `EventsLagged` reset, and leaves mutations strictly online-first while `OfflineBanner` shows an honest read-only offline notice.
**Rejected**: Caching auth tokens, drafts, or offline mutation queues in IndexedDB, or breaking compatibility with daemons that only serve `/api/v1/events` WebSocket.
**Where**: `sdks/typescript/src/sse.ts`, `subscribeBridgeEvents`; `clients/web/src/lib/ws.ts`, `DaemonEventClient`; `clients/web/src/lib/offlineCache.ts`, `OfflineReadCache`; `clients/web/src/lib/queryClient.ts`; `clients/web/src/components/OfflineBanner.tsx`.

### Web app makes every daemon call through mxr-sdk
**Chosen**: `mxr()` returns one `createMxrClient` instance for each daemon address, and features call its typed methods, so a route, field or reply that the OpenAPI document does not describe fails the type check. The app keeps only what belongs to it: token storage, the reachability banner, its error wording and the offline cache. Tests use `mockBridge`, a real client on a fake `fetch`, so they also cover URL and body encoding. SDK retries and timeouts are off, because TanStack Query retries reads.
**Rejected**: Keeping `apiFetch`, which took any path and any claimed reply type and so hid routes and fields missing from the OpenAPI document.
**Where**: `clients/web/src/api/client.ts`, `mxr`; `clients/web/src/lib/workspaceOwner.ts`, `workspaceTracker`; `clients/web/src/test/bridge.ts`, `mockBridge`
