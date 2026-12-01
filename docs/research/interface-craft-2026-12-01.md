# Interface craft audit, 1 December 2026

Findings 29 to 42 come from a second walk, after BK asked if the first one was complete. It added search, the palette, settings, the assistant, drafts, send, the Screener, rules, accounts, Archive, analytics, a 1024 px window, and the Eclipse and Paper themes.

The audit tests the running app against fifteen design lessons from a video about how Linear builds quality. The notes are in BK's Obsidian vault ("How Linear builds quality" and the 14 notes it links). Each finding below comes from the app. A code search was only a lead.

## What was measured, and on what

- Base: `origin/main` at `c2240b0a1` (v0.6.253). "Before" is a production web build of that commit. "After" is the same build of this branch. Both talked to one daemon.
- Daemon: the fake provider in demo mode, in its own config, data and socket directories. The first walk used the base commit's debug binary and 825 messages. The timings marked "release" used a release build of the base commit and 6,600 messages. That is a small mailbox next to BK's 111,000.
- Browser: Chromium 1248 through Playwright, with real pointer and key events, at 1440 x 900 and 390 x 844, in Midnight and Light.
- TUI: the same binaries in tmux, 120 x 24.
- The computer was busy for the first walk (load average 40 to 80). Timings from that time show the order of events and are marked "busy". The later timings ran at load 7 to 20.

Nobody's real mail was read, sent or changed.

## Findings, ranked by how often a person meets them and what they cost

| # | Action | What happened | Lesson | State |
|---|---|---|---|---|
| 1 | Press `r` in the reader and type | The reply opens inline, and shortcuts stayed live until the daemon answered. "everyone agrees" archived the email, moved to another conversation and opened the Move dialog. A new message (`c`) dropped the typed letters. | Delay breaks the sense of control | Fixed |
| 2 | Archive with `e` | The row stayed until the review, the job, the poll and a refetch were done: 378 ms (release), 5.4 s (busy). Trash left in 29 ms and 283 ms. The toast with Undo came later still. | Instant feel, undo | Fixed |
| 3 | Open any picker for the first time | 390 to 580 ms from key to focus. Keys in that time were lost, so `b` then `1` did not snooze. | Open with the cursor in the box, type at once | Fixed |
| 4 | Let go of the third issue in Reading, or of a source in Updates | The lit row jumped to the top of the list. | Nothing moves under the cursor | Fixed |
| 5 | Undo in a mail list | The row came back, and the lit row stayed on the next one. Now, Messages and To do returned to it. | Undo in place | Fixed |
| 6 | TUI: press `u` while the change is in flight | "Nothing to undo", and the mail stayed gone. With an earlier change, `u` undid that one instead. | Undo | Fixed |
| 7 | TUI: move down in the label picker | The list did not scroll. After 12 presses no row was highlighted, and `Enter` applied the hidden label. The box changed size on each letter. | Stable pickers | Fixed |
| 8 | Read a key from a menu or tooltip | "Raw headers `g h`" left the email for Now (three places). "Export `E`" did nothing. "Let go of all (A)" and "Tick off (Space)" named keys that had moved. | Controls show their own shortcuts | Fixed |
| 9 | Open the label picker on mail that has labels | The labels on the mail were in alphabetical place, below the fold. An applied label that was not highlighted showed an empty box, so "on all" and "on some" looked the same. | Selected first, stable order | Fixed |
| 10 | Type in a picker | The centred dialog shrank and moved down 102 px under the cursor. | Nothing moves under the cursor | Fixed |
| 11 | Type fast in a reply | The editor could write an older value over newer text and lose a letter. | Instant feel | Fixed |
| 12 | Look at a to-do's date | "act by Thu 3 D…", cut by two letters, with free space beside it. | Show the meaningful number | Fixed |
| 13 | Light a person in Messages | The verbs took the space: "Samir…". | Show the meaningful number | Fixed |
| 14 | Read "7 of 150 conversations" | Only 150 were loaded. The list beside it said "150+". | Mark the filter | Fixed |
| 15 | Hover the message buttons | Star and Reply had no tooltip. Compose and Assistant used the browser's slow one. | Tooltips, instant after the first | Fixed for icon buttons, see [native-title-tooltips](../issues/native-title-tooltips.md) |
| 16 | Use a phone | Tapping Not now said "Next time: b". "Let go" showed as "let". | Match the help to the reader | Fixed |
| 17 | Undo anywhere | The row returns after the request and a refetch: about 300 ms (release), 0.5 to 7 s (busy). | Instant feel | Fixed |
| 18 | Open the composer | Three requests run one after the other before the first field exists. | Instant feel | Two rounds now, see [compose-opens-after-three-requests](../issues/compose-opens-after-three-requests.md) |
| 19 | Open Messages | No row is lit, so `Enter`, `e` and the strip's "Enter open" do nothing. D124 lights the first row. | Defaults | `Enter` works, see [messages-opens-with-nothing-lit](../issues/messages-opens-with-nothing-lit.md) |
| 20 | Read a to-do on a phone | The date shows as "shows up Tu…". The act-by date is not visible. | Show the meaningful number | Fixed |
| 21 | Read the inbox on a phone | "Not sure Yesterday" leaves about 14 letters of the subject. | Show the meaningful number | Fixed |
| 22 | Hover a mode mark | The hover replaces the marks with the verbs, so the mark's tooltip cannot appear. | A strange control answers at once | [mode-mark-tooltips-cannot-appear](../issues/mode-mark-tooltips-cannot-appear.md) |
| 23 | Press `X` | The picker does not say where the email is now, and starts on Messages. | Menus show state | Fixed |
| 24 | Let go of an issue, or add an update to To do | Once each, the list moved another row, or the same row, after the refetch. | Nothing moves under the cursor | Updates fixed. Reading did not move again in three more tries |
| 25 | Open a dialog | The whole page blurs. The concept chapter says no glass, and the composer uses the plain scrim. | Calm | Fixed |
| 26 | Remap a key | About 70 key chips are written by hand and keep the old key. | Controls show their own shortcuts | Fixed |
| 27 | Open Messages at 1440 px | The filters take four lines and leave a gap of 70 px above the list. | Calm | [messages-filters-take-four-lines](../issues/messages-filters-take-four-lines.md) |
| 28 | TUI: undo in a mail list; label mail | The cursor stays on the next row. The picker lists Inbox, Sent and Trash as labels and does not mark the applied ones. | Undo in place, selected first | Fixed |
| 29 | Allow or deny a sender in the Screener | The row stayed, and `u` said "Nothing to undo". The Screener, desk, Updates and rail then answered after 19 to 38 s, because one decision marked all 2,473 threads for sorting. | Instant feel, undo | Fixed |
| 30 | Send a message | The next desk read took 28 s. A send changed your own address's history, so every thread you wrote in was sorted again. | Instant feel | Fixed |
| 31 | Press a key after Send | The composer stayed open for 10 s with the body focused. `u` typed a letter, and any edit made the send fail with "Draft changed in another editor". | Instant feel, undo | Fixed |
| 32 | Press Tab after the subject | Tab went to "Draft for me". Typing the message there pressed the button, and Ctrl+Enter asked an AI model for a draft. From To, Tab stopped at Cc and Bcc. | Open with the cursor in the box, type at once | Fixed |
| 33 | Type "settings" in the palette and press Enter | It ran Undo. The palette sorted its groups in the wrong order. | The result you meant is first | Fixed |
| 34 | Open a sender's page | It showed raw JSON. | Match the help to the reader | Fixed |
| 35 | Use the keyboard on Drafts, Deliveries or Subscriptions | `j`, `k` and `Enter` did nothing. | Every list moves the same way | Fixed |
| 36 | Open the assistant with no model | The field was disabled, and keys went to the mail behind it. | Open with the cursor in the box, type at once | Fixed |
| 37 | Read a key in Focus, Archive, Links, Reply later or the Marginalia setting | They were written by hand. The Marginalia setting named `M`; the key is `O`. The composer showed Mac keys on every computer. | Controls show their own shortcuts | Fixed |
| 38 | Open a late settings tab on a narrow window | The selected tab was off screen. | Menus show state | Fixed |
| 39 | Start a new rule | No field had focus, and the Account menu had the browser's own font and size. | Open with the cursor in the box | Fixed |
| 40 | Use Deliveries, Focus, the Find page, Diagnostics, the assistant with a toast | See the issue for each. | Several | [deliveries](../issues/deliveries-waits-and-has-no-undo.md), [focus](../issues/focus-shows-its-verbs-twice.md), [find](../issues/find-page-has-no-way-in.md), [diagnostics](../issues/pages-shift-while-they-load.md), [toast](../issues/toast-covers-the-assistant-composer.md) |
| 41 | Let go of one line in Updates | It asks first, although undo puts the line back. | Instant feel | [updates-asks-before-one-line](../issues/updates-asks-before-one-line.md) |
| 42 | Close the tab in the undo window of a send | The message is not sent. The browser warns first, and the draft stays. | Nothing is lost | [a-send-is-lost-when-the-tab-closes](../issues/a-send-is-lost-when-the-tab-closes.md) |

## Before and after

1. `r`, then "everyone agrees". Before, the email is archived and the Move dialog holds the rest of the words. After, the words are in the reply. (`i` first, because the default editor has vim keys.)
   ![Reply keeps your words](interface-craft-2026-12-01/reply-keeps-your-words.webp)
2. Label picker on a conversation with Waiting and Work.
   ![Applied labels first](interface-craft-2026-12-01/label-picker-order.webp)
   ![The picker stays put](interface-craft-2026-12-01/label-picker-stays-put.webp)
3. To do, at 1440 px.
   ![The whole act-by date](interface-craft-2026-12-01/todo-act-by.webp)
4. The lit row in Messages.
   ![The lit row keeps the name](interface-craft-2026-12-01/messages-lit-row.webp)
5. The reader's More menu.
   ![Export no longer claims E](interface-craft-2026-12-01/reader-menu-keys.webp)
6. Palette, "settings". Before, the first result is Undo and the page is blurred.
   ![The command you typed is first](interface-craft-2026-12-01/palette-settings.webp)
7. Send, then `u` in the undo window. Before, `u` goes into the message and the send continues.
   ![Undo brings the message back](interface-craft-2026-12-01/undo-send.webp)
8. To do and the inbox at 390 px, before and after in pairs.
   ![The act-by date and the subject on a phone](interface-craft-2026-12-01/phone-dates-and-subjects.webp)

| Measurement (median) | Before | After |
|---|---|---|
| Archive: key to row gone (release, 5 runs) | 378 ms | 31 ms |
| `b`, first open, key to focus (debug daemon, 3 runs, as the rows below) | 545 ms | 119 ms |
| `l`, first open | 576 ms | 110 ms |
| `/`, first open | 388 ms | 69 ms |
| Palette, first open | 490 ms | 133 ms |
| `c`, first open | 568 ms | 179 ms |
| `r`, first open | 730 ms | 433 ms |
| `b` then `1` after 60 ms and 120 ms, first time | lost | snoozed |
| Undo: key to row back (release, 5 runs) | 241 ms | 33 ms |
| Screener: key to row gone | stays | 2 ms |
| Screener decision: the next Screener read (12,000 messages, release) | 22 s and 38 s | 0.6 to 0.7 s |
| Send: the next desk read (12,000 messages, release) | 28.3 s | 0.5 s |
| Send: key to composer closed | about 10.5 s | 70 to 330 ms |

The Screener and send rows ran on a busy computer (load 13 to 29). The load was higher for the "after" send than for the "before" one. The composer closes after a save and a safety check, so a busy daemon makes it later.

## What mxr already does well, so nobody redoes it

- **Trash, star, snooze and Done act at once.** Trash left the list in 29 ms (release) and the next row lit in the same frame.
- **Messages, Now and To do light the next row, and undo returns to the first one.**
- **Focus comes back.** After `Esc` from each picker, focus was on the list and the same row was lit.
- **A picker takes the second press in place.** In the label picker, `Enter` twice on a label left it as it was, and the row did not move.
- **The next tooltip is instant.** In the reader toolbar, the first tooltip took 358 ms and the next one 4 ms.
- **Menus grow from their trigger,** from either edge, through Radix's transform origin.
- **Submenus hold a diagonal.** A diagonal move from "Send and remind me" to the lowest row kept the submenu open.
- **Motion is rare, and lint holds it.** Keys never animate; `check-motion.mjs` fails the rest.
- **One action registry** drives keys, palette, help and the status strip. The wrong keys in finding 8 were the ones written by hand.
- **The theme comes from three inputs** (base, accent, contrast) and the text tiers are tested.
- **Counts are marked as partial** in the list header ("150+ conversations").
- **Delight is at the end only:** the low tide once per mode per day, no badges or streaks.
- **The assistant proposes, shows a proof and offers undo** (D122, D135). This audit had no model to exercise it with.

## Conflicts between a lesson and a decision

The decision stands in each case. Nothing here changed one.

- **Optimistic archive.** `docs/code-decisions/apps.md` listed "optimistic archive" as rejected. D143 in the decision log says the row folds at once, as the design chapters describe. The entry came from a comment that outlived its reason: #384 held the row while a confirm dialog was open, D143 removed the dialog, and #565 did not put the projection back. The double archive it guarded against is stopped by `archivesInFlight`. The branch follows D143 and corrects the entry. If BK meant the row to wait, revert commit `fix: move on at once after an archive`.
- **Key hints in a tooltip.** The lesson puts the shortcut in every tooltip. D130 shows keys in three places only. The tooltips that already had a key keep it; the two new ones have none.
- **Filled "Let go of all".** The lesson says a bright default invites its use. `docs/web-app-controls.md` makes it the page's one primary on purpose, with a preview first.
- **Tooltip delay by familiarity.** The app uses 300 ms everywhere. A one-second delay on the rail would need a decision.
- **Notes into work.** Linear turns a list into issues in place. mxr's `t` already makes a to-do with undo, and D118 asks for no more teaching surfaces.

## What this audit did not cover

- A mailbox of BK's size. The daemon's own reads are measured in [mail-view-performance](mail-view-performance-2026-10-26.md).
- Real phones, WebKit (not installed on this computer), a screen reader, and a remote gateway. Findings 1, 3 and 18 cost more over a slow link, but that was not measured.
- The assistant with a model, rules and accounts with many rows, and reader highlights.
