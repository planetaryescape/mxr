# mxr for iPhone: design specification

Status: build spec, 17 December 2026. Source baseline: `origin/main` at `65b9a52ad`.

This is the one design source for `apps/ios/`. It turns the night desk ([26](../../docs/blueprint/26-web-design-concept.md)), its system ([27](../../docs/blueprint/27-web-design-system.md)), its screens ([28](../../docs/blueprint/28-web-screens.md)) and compose ([36](../../docs/blueprint/36-compose-design.md)) into a native iOS 26 app. Where this file and the web chapters differ, the web chapters win on product meaning (words, verbs, rules), and this file wins on iPhone form (layout, gestures, sizes). Colour values come from the shipped generated theme `apps/web/src/styles/themes.generated.css`, not from chapter 27's printed values, which have drifted (chapter 36 says so).

## 0. What this spec corrects in the brief

I checked each of these in the code. The spec follows the code.

| Brief said | Code says | Source | What the app does |
|---|---|---|---|
| Pairing shows a 6-character challenge | The challenge is a 64-hex SHA-256 bound to the verifiers and the requested capabilities. The web approval list shows its first 12 characters. A pairing expires after 600 s. | `crates/store/src/remote_authority.rs:356`, `PAIRING_TTL_SECONDS = 600`, `apps/web/src/features/settings/RemoteAccessSection.tsx:431` | The phone shows the first 12 characters as three groups of 4 (`a3f9 0c1e 77b2`), the same prefix the host shows. "Show full code" expands all 64. A countdown shows the 10 minutes. |
| Eclipse is an OLED black theme | Eclipse is a violet-black low-glare theme with a magenta accent. Its room is `#050508`, never `#000000`. | `apps/web/src/styles/themes.ts` | Eclipse uses the shipped values. It is the late-night and OLED choice. |
| Overdue red follows the 27 rule that only `cue` marks due dates | Overdue shipped in `danger` red (#1296). Due today stays `cue`. | `c922c9aac`, `TodoRow.tsx` | Overdue date and checkbox ring in `danger`, sorted first. Due today in `cue`. |
| Modes named "Notices" and "Records" | The product nouns are Updates and Archive (26, "same words"). | `GetModeGuide`, 26 mental model | The UI says Updates and Archive. This spec uses those words. |
| Light account chips use `#ffffff` ink | `LIGHT_ACCOUNTS` ink is `#ffffff`, which breaks the "never pure white" rule. | `apps/web/src/styles/themes.ts` | iOS uses `#fdfeff` (Light overlay). The contrast change is under 0.05:1. Unresolved question 4 asks whether to fix the web too. |
| More is a sheet (28, Phone) | A sheet over the tabs loses its place when dismissed, and iOS users expect More to be a tab. | iOS convention | More is a real tab with its own navigation stack. Its root is laid out like the sheet in 28. |

## 1. The night desk in your pocket

### 1.1 What the app is to BK

BK uses Gmail on iOS today. He opens his phone between other things, often one-handed, often at night. He wants to answer the few people who matter, tick off what has a deadline, glance at what services said, read what he chose, and then put the phone down. He needs to know nothing was missed. The phone app is the same desk as the web app, in a smaller room. It is not a second product.

Gmail iOS fails him in specific ways. The app answers each one:

| Gmail iOS today | mxr for iPhone |
|---|---|
| Cards, chips and avatars make rows tall: about 6 to 7 threads per screen | Ruled rows with no boxes. Regular rows are 64 pt with two lines. The target is 10 rows on a 6.1-inch screen, to be checked on device. |
| One undifferentiated inbox, ads in it, tabs nobody trusts | Five modes that each show email their own way. Every item says why it is there and moves in one tap. |
| Forced dark mode inverts marketing HTML into mud | No inversion, ever. Simple mail is re-set in the reading voice. Complex HTML sits on a warm paper page inside the dark app, and one tap switches the view. |
| Notifications for everything | Notifications only for people whose turn it is, to-dos due today, and sign-in codes. Updates and Reading never notify. |
| Navigation and actions at the top of a tall screen | Tabs, search, compose, reply and every row verb are in the bottom 40% of the screen. |
| No sense of done | Each mode has an end. When it is clear, it says so once, and the low tide goes out. |

### 1.2 How the concept translates to touch

| Night desk idea (26) | On iPhone |
|---|---|
| The room, the desk, the lamp: three ink depths | Same three depths. The room is the navigation bar and tab bar zone, the desk is the list, the lamp is the pressed row, the row you came back to, and the reader page. |
| One lit thing per screen, moved with `j` and `k` | Touch has no cursor. The lamp marks where you are: a row lights on touch-down (no delay) and stays lit when you come back from its page, until you scroll more than 44 pt or act. With a hardware keyboard, `j` `k` move the lamp exactly as on the web. |
| Status bar shows freshness and the reason | No status bar on a phone. Freshness is the navigation subtitle on every root page. The reason (`WhyHereLine`) is on the item's own page, never in the row (28, W2). |
| Keys for everything | Gestures for everything: a two-stage swipe in both directions, a long-press menu with the same verb names, and VoiceOver custom actions with the same names. Key chips are never drawn on touch (27). |
| Dense where you work, generous where you read | Compact ruled rows in lists. The reader uses the reading voice at 18 pt with 28 pt leading and a 16 pt side margin. |
| Delight is earned at the end | Routine actions are instant and nearly silent. Clearing a mode plays the low tide once per mode per day with one soft haptic. |

### 1.3 Principles that decide arguments

1. **Cache first, always.** Every screen renders from the local SQLite cache in its first frame. The network only corrects it. No screen ever shows a spinner over content it already had.
2. **Thumb zone owns action.** Anything you do more than once a day sits in the bottom 40% of the screen, or on a swipe. The top of the screen is for reading.
3. **One filled button per surface.** Compose's float, Send, a proof's Apply or an empty state's fill action. Nothing else is filled.
4. **Every change shows at once and can be undone.** Optimistic, with the 60 s server undo (`UNDO_WINDOW_SECS = 60`, `crates/daemon/src/handler/undo_policy.rs`). Anything that reaches another person or cannot be undone goes through a proof sheet first.
5. **Same words as every other mxr client.** Mode names, verbs, reasons and error sentences come from the daemon (`/api/v1/mail/modes/guide`, reason strings). The app does not invent its own.
6. **System chrome is native; our surfaces are flat ink.** The tab bar, sheets, menus and search field are the iOS 26 system controls, Liquid Glass included. Everything we draw is flat ink with hairlines: no glass, gradients, shadows on dark themes, or cards (DESIGN.md).

## 2. Tokens

All tokens live in one Swift module, `MXDesign`, as static values read through the environment (`@Environment(\.mxTheme)`). No view uses a literal colour, size, radius or duration. A unit test fails any `Color(red:` or `.font(.system(` outside `MXDesign`, as `check-type-scale.mjs` does on the web.

### 2.1 Colour: four themes

Hex values copied from `themes.generated.css` at `65b9a52ad`. Swift names drop the CSS hyphens.

| Role | Swift | Midnight | Light | Eclipse | Paper | Used for |
|---|---|---|---|---|---|---|
| Room | `inkRoom` | `#070f18` | `#e9f0f5` | `#050508` | `#f0ece7` | Navigation bar zone, tab bar tint base, offline banner |
| Desk | `inkDesk` | `#0d161f` | `#f4f9fc` | `#0a090e` | `#f8f5f2` | List background, the page |
| Lamp | `inkLamp` | `#161f29` | `#e6f0f6` | `#121217` | `#f0ebe4` | Pressed row, returned-to row, reader page, inline reply field |
| Overlay | `inkOverlay` | `#1f2933` | `#fdfeff` | `#1c1b20` | `#fcfcfb` | Sheets' content, toast, menus we draw, proof sheet |
| Fill | `inkFill` | `#1b2632` | `#e3f0f8` | `#19181e` | `#f1ebe1` | Text field fill, segmented track, skeleton bars |
| Scrim | `scrim` | `#04090f` at 55% | `#10263b` at 18% | `#020203` at 55% | `#28221a` at 18% | Behind custom overlays (system sheets use their own) |
| Text 1 | `text1` | `#e3e9f0` | `#10263b` | `#dadade` | `#28221a` | Unread primary lines, titles, body |
| Text 2 | `text2` | `#a6b2bf` | `#40566b` | `#aaa9b0` | `#585147` | Read rows, secondary lines, meta |
| Text 3 | `text3` | `#7f8f9f` | `#5b6d80` | `#85858e` | `#70695f` | Faint meta, glyphs, eyebrows. Never under 13 pt on `inkOverlay`. |
| Signal | `signal` | `#5cd5fc` | `#006f93` | `#ed9ee5` | `#aa3a18` | Focus, the one primary action, links, change landing |
| On signal | `onSignal` | `#001a22` | `#f4f9fc` | `#200f1f` | `#f8f5f2` | Text on a signal fill |
| Signal soft | `signalSoft` | `#013b4a` | `#d9edf7` | `#391a37` | `#fae0d9` | Selected segment, text selection, swipe "done" fill |
| Cue | `cue` | `#f8ca65` | `#7a5400` | `#f8ca65` | `#7a5400` | Due today, your turn, `new` mark, gaps. Under 3% of a screen. |
| Danger | `danger` | `#fd8a8b` | `#b4242f` | `#fd8a8b` | `#b4242f` | Overdue, failures, destructive verbs. Never filled. |
| OK | `ok` | `#69d7a1` | `#1f7a4d` | `#69d7a1` | `#1f7a4d` | Success states only ("Delivered", "Connected") |
| Star | `star` | `#f8ca65` | `#b07801` | `#f8ca65` | `#b07801` | Star glyph |
| Pending | `pending` | `#baaaf8` | `#5b45c4` | `#baaaf8` | `#5b45c4` | Waiting on someone, queued offline changes |
| Rule soft | `ruleSoft` | `#1f2a35` | `#d8e5ed` | `#1c1c22` | `#e6dfd6` | Hairlines between groups |
| Rule | `rule` | `#2b3743` | `#c0cdd4` | `#29282e` | `#cec7be` | Reader page edge, secondary button border |
| Rule strong | `ruleStrong` | `#434f5b` | `#c0cdd4` | `#3f3f46` | `#cec7be` | Thread line, Increase Contrast rules |
| Input border | `inputBorder` | `#6b7885` | `#7c888f` | `#67666e` | `#89837a` | Text field and checkbox outline |
| Selection | `selection` | `#1d2d39` | `#d9edf7` | `#221d26` | `#fae0d9` | Multi-select row fill |

Rules carried over:

- **Unread is weight and tier, nothing else.** Unread: primary line semibold in `text1`, secondary in `text1`. Read: regular, both lines `text2`. No dot, no leading bar (27, BK 2026-10-30).
- **Paper uses neutral marks.** Count badges and unread markers use `text1` on `inkDesk` in Paper, because rust reads as an error there (D139).
- **Increase Contrast** (`colorSchemeContrast == .increased`): `text3` takes the `text2` value, `text2` takes a value halfway to `text1`, and `ruleSoft` takes `rule`. Port the web's generated increased block when `MXDesign` is first built.
- **Theme choice.** Settings offers the four swatches and "Match system". Match system pairs a dark theme (Midnight by default, or Eclipse) with a light one (Light by default, or Paper). The app sets `preferredColorScheme` from the active theme so that system sheets, keyboards and menus match.

### 2.2 Account slots

Eight slots, one per connected account, shown only while a view mixes accounts. Dark themes (Midnight, Eclipse) use the light fill with dark ink. Light themes (Light, Paper) use the deep fill with light ink. Every pair is 4.5:1 or better (`themes.test.ts`).

| Slot | Dark fill | Dark ink | Light fill | Light ink |
|---|---|---|---|---|
| sky | `#6cc0f0` | `#0b1218` | `#1f6fa8` | `#fdfeff` |
| amber | `#e8a33d` | `#0b1218` | `#8f5a00` | `#fdfeff` |
| green | `#3fbf94` | `#0b1218` | `#00785a` | `#fdfeff` |
| yellow | `#e9dc5c` | `#0b1218` | `#6f6400` | `#fdfeff` |
| blue | `#7aa6f5` | `#0b1218` | `#2f55b8` | `#fdfeff` |
| vermilion | `#f08a5d` | `#0b1218` | `#b3471b` | `#fdfeff` |
| purple | `#d58fc0` | `#0b1218` | `#9a4a84` | `#fdfeff` |
| slate | `#a8b3bf` | `#0b1218` | `#56606b` | `#fdfeff` |

The account mark is a chip 18 pt tall with a 3 pt radius, holding the account's tag (1 to 3 characters) in Meta bold with the slot's ink. The slot is assigned by the daemon (chapter 33). The app never picks one.

### 2.3 Type: Recursive on iOS

Bundle the Recursive variable font (`Recursive_VF_1.085.ttf`, SIL OFL, all five axes) in `Resources/Fonts`. Register it in `Info.plist` (`UIAppFonts`). One factory, `MXFont`, builds every font:

1. Make a `UIFontDescriptor` for family `Recursive` with `kCTFontVariationAttribute` set to the role's axes. The axis keys are the four-character tags as integers: `wght` `0x77676874`, `CASL` `0x4341534C`, `MONO` `0x4D4F4E4F`, `slnt` `0x736C6E74`, `CRSV` `0x43525356`.
2. Add the feature settings: tabular figures (`kNumberSpacingType`, monospaced) on Meta and every number column, and `ss01` `ss02` `ss03` on Mono roles, as on the web.
3. Scale with `UIFontMetrics(forTextStyle:)` for the role's text style, capped per role (below). Wrap it with `Font(uiFont)`.
4. Rebuild when `\.dynamicTypeSize` or `\.legibilityWeight` changes. With Bold Text on, add 100 to `wght`, up to 800.

| Role | Swift | Web role | iOS size / leading | Scales like | Cap at AX5 | Axes | Used for |
|---|---|---|---|---|---|---|---|
| Large title | `.mxLargeTitle` | Display | 32 / 38 | `.largeTitle` | 56 | wght 700, CASL 0 | Root page titles (Now, Messages, ...) in the navigation bar |
| Display | `.mxDisplay` | Display | 26 / 32 | `.title` | 48 | wght 650 | Reader subject, a person's name on their page, the Now headline at AX sizes |
| Title | `.mxTitle` | Title | 20 / 25 | `.title3` | 36 | wght 600 | Sheet titles, inline navigation titles, empty-state headings |
| Heading | `.mxHeading` | Heading | 17 / 22 | `.headline` | 32 | wght 600 | The Now headline, section headings in pages, sender name in a message header |
| Body | `.mxBody` | Body | 16 / 21 | `.callout` | 30 | wght 420 | Row primary and secondary lines, list items, menu items |
| Body strong | `.mxBodyStrong` | Body unread | 16 / 21 | `.callout` | 30 | wght 600 | Unread primary line |
| Control | `.mxControl` | Body | 15 / 20 | `.subheadline` | 28 | wght 520 | Buttons, segmented labels, chips |
| Reading | `.mxReading` | Reading | 18 / 28 | `.body` | 34 | wght 400, CASL 0.3 | Email text, newsletters, model-written prose, compose editor |
| Meta | `.mxMeta` | Meta | 13 / 17 | `.footnote` | 24 | wght 450, MONO 1, tabular | Times, counts, addresses, freshness, reasons' labels, amounts |
| Eyebrow | `.mxEyebrow` | Eyebrow | 12 / 15 | `.caption` | 20 | wght 550, MONO 1, uppercase, tracking 0.96 pt | Section labels in lists (`YOUR TURN`) |

Rules:

- One Large title or Display per screen, then Headings, then Body. Never two titles.
- A secondary line is Body in `text2`, not a smaller size. Size means hierarchy; colour means importance.
- Meta is never more contrasty than the Body it describes.
- System chrome (tab bar labels, system alerts, the keyboard) keeps the system font. We set Recursive on navigation titles through `UINavigationBarAppearance` and on everything we draw.
- Reading size offset: Settings › Reading has "Text size in the reader" (−2 to +4 pt), applied on top of Dynamic Type for `.mxReading` only.

### 2.4 Shape, hit targets and depth

| Token | Value | Use |
|---|---|---|
| `radius.none` | 0 | Rows, lists, the reader page, toasts, banners, our panels. Square by default (D127). |
| `radius.control` | 3 pt | Buttons, text fields, segmented controls, chips, account marks, label squares |
| `radius.round` | full | Avatars, the unread count badge, the live dot, the knob on the low-tide glint. Nothing else. |
| System | system | Sheets, menus, the tab bar, search field and alerts keep their iOS 26 shapes and concentric corners. We never re-round them. |
| `hit.min` | 44 × 44 pt | Every tappable thing. A 16 pt glyph gets an invisible 44 pt frame. |
| `hit.gap` | 8 pt | Minimum space between two adjacent tappable controls |
| `hairline` | 1 px (`1 / displayScale`) | `ruleSoft` between groups. Never between rows: rows are separated by space and the lamp. |
| `edge.reader` | 1 px `rule` | The top edge of the reader page under the navigation bar, and above the bottom toolbar |
| Depth on dark themes | ink lightness only | Room, desk, lamp, overlay. No shadows. |
| Depth on light themes | `shadow.overlay`: y 12, blur 32, spread −12, `#10263b` at 28% | Toast and our own floating panels only. The compose float has none. |

### 2.5 Spacing and rhythm

Base unit 4 pt.

| Token | Value | Use |
|---|---|---|
| `space.pageX` | 16 pt | Side gutter for every list and the reader. 20 pt on screens 430 pt wide and up. |
| `space.rowX` | 16 pt | Row padding inside the gutter |
| `space.leadW` | 40 pt | Lead column: 32 pt avatar or a 22 pt checkbox in a 40 pt column |
| `space.leadGap` | 12 pt | Lead column to text |
| `space.section` | 24 pt | Above each eyebrow |
| `space.eyebrowBelow` | 6 pt | Eyebrow to first row |
| `space.readerTop` | 20 pt | Navigation bar to the reader's Display title |
| `space.thumb` | bottom 40% of the safe area | Where repeated actions go |

Row heights (the work rhythm, D125). Settings › Density picks one for every list:

| Density | Two-line row | One-line row | Avatar |
|---|---|---|---|
| Compact | 56 pt | 44 pt | 28 pt |
| Regular (default) | 64 pt | 48 pt | 32 pt |
| Comfortable | 72 pt | 56 pt | 36 pt |

At accessibility text sizes, rows grow to fit and the trail moves under the primary line. A row's height never changes when it lights.

### 2.6 Motion

Port the web tokens exactly. SwiftUI: `.timingCurve(0.23, 1, 0.32, 1, duration:)` for ease-out arrivals, `.timingCurve(0.4, 0, 1, 1, duration:)` for ease-in exits. No bounce anywhere: every spring is `.spring(duration:, bounce: 0)`.

| Token | Value | Use |
|---|---|---|
| `motion.fast` | 0.12 s | Row fold, lamp fade, toast in and out, crossfades |
| `motion.base` | 0.18 s | Reader content arriving, auto-advance, reply field opening, sheet contents |
| `motion.slow` | 0.28 s | Swipe settle back, swipe commit slide-out |
| `motion.land` | 0.60 s | The cyan change-landing underline fading |
| `motion.pulse` | 1.5 s | The live dot while a sync or a draft-for-me runs |
| `motion.scene` | 1.8 s | The low tide, once per mode per day |

Reduce Motion keeps only 0.12 s opacity fades. The low tide shows as its still frame. Section 5.5 has the full table.

### 2.7 Icons

The web uses lucide. On iOS the icon library is SF Symbols, because it scales with Dynamic Type, matches the system weight and has accessibility labels. One table, `MXGlyph`, maps every product meaning to one symbol, so a mode's glyph is the same in the tab bar, the More list, mode marks, swipe backgrounds and toasts. Weight `.regular`, size 16 pt in rows, 14 pt in meta, 20 pt in toolbars.

| Meaning | Web (lucide) | SF Symbol |
|---|---|---|
| Now | `Sun` | `sun.max` |
| Messages | `MessagesSquare` | `bubble.left.and.bubble.right` |
| To do | `ListChecks` | `checklist` |
| Updates | `Bell` | `bell` |
| Reading | `Newspaper` | `newspaper` |
| Archive | `Archive` | `archivebox` |
| Inbox | `Inbox` | `tray` |
| Arrivals | n/a | `arrow.down.to.line` |
| Compose | `PenLine` | `square.and.pencil` |
| Draft for me | `PenLine` | `pencil.line` |
| Summarize | `TextQuote` | `text.quote` |
| Done here | `Check` | `checkmark` |
| Snooze, later | `Clock` | `clock` |
| Let go | n/a | `hand.wave` |
| Trackers blocked | `Shield` | `shield` |

No icon stands for AI: never `sparkles`, `wand.and.stars`, `brain` or a robot (D141). A unit test greps the bundle for those symbol names. An icon is never shown without a label, except in the tab bar (which has labels), the navigation bar's buttons and the reader toolbar, and each of those has an accessibility label naming the verb.

## 3. Shell and navigation

### 3.1 The tab bar

The system iOS 26 `TabView` with `Tab` values, one `NavigationStack` per tab, each stack's path kept in `@SceneStorage` so a relaunch restores the exact place, including an open reader.

```
┌───────────────────────────────────────────────┐
│ ☀ Now   ▤ Messages   ☑ To do   ▥ Reading  ⋯ More │   ( ⌕ )
└───────────────────────────────────────────────┘
```

- Five tabs: **Now, Messages, To do, Reading, More**. Search is a `Tab(role: .search)`, which iOS 26 draws as its own button at the trailing end with the field at the bottom of the screen. The builder must check the bar at 375 pt width (iPhone SE and mini class). If the labels truncate, Search moves to a toolbar button on each root page and the tab bar keeps five tabs.
- `tabBarMinimizeBehavior(.onScrollDown)`: the bar shrinks while reading a long list or a thread and returns on scroll up.
- Badges on work modes only (D095): Now (items that need you), Messages (your turn), To do (overdue plus due today). Never on Reading or More. The badge colour is `signal` with `onSignal` text (`text1` on `inkDesk` in Paper), set through `UITabBarItem.appearance().badgeColor`. If iOS 26 ignores that setting, show no badges rather than system red, because red means failure here.
- Settings › Tabs lets BK swap the fourth tab: Reading (default), Updates, Archive or Inbox. Whatever leaves the bar appears in More.
- Tapping the active tab scrolls to the top. Tapping it again pops to the root.

### 3.2 The More tab

A tab, not a sheet (section 0). Its root is a plain list grouped like 28's sheet. Counts appear in `text3` meta only where they are work or a tool's size.

```
More
───────────────────────────────────
MODES
 bell        Updates              16:30 digest
 archivebox  Archive
 arrow.down  Arrivals             23 since 18:10
MAIL
 tray        Inbox                49
 star        Starred
 paperplane  Sent
 doc         Drafts               2
 clock       Snoozed              5
 arrowshape  Reply later          3
 tray.full   All mail
 trash       Trash
LABELS
 ■ Family    ■ Work    ■ Receipts       (6 pt colour square, then the name)
───────────────────────────────────
 gearshape   Settings
 person.2    Accounts
```

Every row is 48 pt (one-line) and pushes its page onto the More stack. Labels show their own colour as a 6 pt square before the name (27). The groups come from `/api/v1/mail/rail`, so the phone and the web rail list the same places.

### 3.3 Root page header

Every root page uses one header, `MXRootHeader`, built on the system navigation bar:

```
┌───────────────────────────────────────────────┐
│ [W ▾]                                   [⋯]   │  bar: account pill leading, page menu trailing
│ Messages                                      │  Large title (scrolls into an inline title)
│ ● 4m ago · 12 people · 4 your turn            │  navigationSubtitle: freshness, then the page count
└───────────────────────────────────────────────┘
```

- **Account pill (leading).** The active account's mark (2.2) and a chevron. With "All accounts" it shows the marks of up to three accounts, overlapped by 6 pt. Tap opens a menu: All accounts, each account (mark, name, address, unread work count), then "Manage accounts". The choice filters every tab at once and persists.
- **Freshness (subtitle).** One meta line, owned by `/api/v1/mail/freshness` and the SSE connection (3.6):
  - Live: `● 4m ago`, the dot in `signal`. "4m ago" is when mail last arrived (D119).
  - Syncing: the dot pulses at `motion.pulse`, text `Syncing`.
  - Changes waiting: `● 4m ago · 3 changes waiting` with the dot in `pending`.
  - Offline: `○ Offline · showing 21:04`, the hollow dot in `text3`.
  - Failing: `● Sync failed · Retry`, the dot and "Sync failed" in `danger`, "Retry" in `signal` as a button.
  Tap the subtitle on any root page to open the Sync sheet: last arrival, last sync per account, the queue of waiting changes, the server, and Retry.
- **Page menu (trailing ⋯).** The page's few page-level verbs (filters, "Let go of all", Export). Nothing that belongs on a row.
- The purpose line from `GetModeGuide` appears as the first line of each mode's empty state and in its ⋯ menu as "About this page". There is no room for it under the title on a phone (27 hides it under 640 px).

### 3.4 Compose float

One floating button, bottom trailing, on the root pages of Now, Messages, To do, Inbox and the mailboxes. Never on Reading, Archive, a reader, a person page or Search.

- 52 pt square visual, 3 pt radius, `signal` fill, `square.and.pencil` in `onSignal` at 20 pt, 56 pt hit area. Sits 16 pt above the tab bar and 16 pt from the trailing edge.
- Hides with a 0.12 s fade and 8 pt drop while scrolling down, returns on scroll up, as the tab bar minimizes.
- Tap opens the New message sheet (4.11). Long press opens a menu: New message, each account's address (when more than one), and Resume draft (the latest unsent draft, by subject).
- It is that page's one filled button. A page whose empty state has a fill action hides the float until the list has items.

### 3.5 Undo toast

One toast at a time, `MXUndoToast`, attached at the `TabView` level so it survives tab switches and pushes.

```
┌───────────────────────────────────────────────┐
│ ✓  Done here: RustConf invite          Undo   │   inkOverlay, square, 48 pt
└───────────────────────────────────────────────┘
          (8 pt above the tab bar or the reader toolbar)
```

- Full width minus the 16 pt gutters, square, `inkOverlay`, one line of Body in `text1`, the mode glyph or verb glyph leading in `text2`, **Undo** trailing in `signal` Control weight. The compose float moves up by the toast's height while it shows.
- Visible 8 s when it offers Undo, 5 s otherwise. A swipe down dismisses it. A new toast replaces the old one with a 0.12 s crossfade, never stacking.
- Wording comes from the daemon's verb feedback where it exists. It names what happened and, after auto-advance, where you are: `Done here: RustConf invite. Next: Wendy Data`.
- Undo calls the server undo within its 60 s window. After 8 s the toast goes, but the action stays undoable until 60 s through **shake to undo** and the three-finger swipe: every undoable change registers with the scene's `UndoManager` with the verb as its action name ("Undo Done here").
- VoiceOver posts the toast text as an announcement and adds the "Undo" custom action to the focused element for the toast's lifetime.

### 3.6 Data, sync and offline

These rules shape every screen, so they sit here rather than in each screen.

- **Transport.** HTTPS to the server URL. Every request sends the access credential as the bearer token. The mail API is under `/api/v1/mail/...`. Changes stream over SSE from `/api/v1/events/stream`, and `/api/v1/changes` catches up from a cursor after a gap. Before writing a client call, check the handler (AGENTS.md, "Source of truth"); this spec names routes to orient the builder, not to define them.
- **Cache.** A local SQLite store (GRDB) keyed by account. It mirrors what each screen shows: Now, people, to-dos, updates digest, reading edition, records, mailbox pages, threads with bodies and attachments' metadata. Cold start reads the cache before the first frame. Bodies for the top 50 rows of Now, Messages and To do are prefetched on Wi-Fi.
- **Offline.** Reading, searching the cache (Exact only) and drafting work offline. Triage verbs work offline and queue in an outbox with idempotency keys. Rows act at once and the freshness line counts the waiting changes. Sends offline queue and say so in the toast: `Queued. Sends when you're back online.` A queued change that the server rejects later comes back as a toast with the reason and the row returns to its place.
- **Offline banner.** Under the navigation bar on root pages, as an overlay that never shifts the list: one line of meta on `inkRoom`, `Offline. Showing mail from 21:04.` A server that answers with a protocol mismatch says `This server runs an older mxr. Update it to 0.x or later.` with the version the app needs.
- **Credentials.** In the Keychain, `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`, never in `UserDefaults` or the cache. Signing out runs the server's `Cleanup` with the cleanup secret, then deletes the Keychain items and the cache.
- **Capabilities.** The server grants Read, Send, Triage and AI separately (`RemoteCapability`). A verb whose capability is missing is not drawn (27: no greyed-out controls). Settings › Server lists what was granted and how to ask for more.

## 4. Screens

Each screen lists its layout at 390 pt, what the eye lands on first, the row anatomy, what is primary, secondary and hidden, its states and its interactions. The mockups use `▌` for the lit row and describe dim text instead of drawing it.

### 4.0 Shared parts

**`MXRow`.** The one row for every list (27, Row). A mode fills its slots. It cannot add slots.

```
┌lead┬ primary line ─────────────────────────────┬ trail ──────┐
│(P) │ Pat Colleague  new                        │ ◇ ▢   2h    │
│    │ RustConf 2026 invite · "confirm by Fri"   │             │
└────┴───────────────────────────────────────────┴─────────────┘
```

- **Lead (40 pt column).** Avatar (people, Inbox), checkbox (To do), source glyph (Updates, Reading) or amount (Archive, 88 pt wide, right-aligned meta).
- **Primary line.** Body. Unread: Body strong, `text1`. Read: Body, `text2`. One line, tail-truncated.
- **Secondary line.** Body, `text2` (`text1` when unread). One line, tail-truncated at a word boundary.
- **Trail.** Marks in `text3` at 14 pt: attachment, star, one glyph per other mode the item is in. Then the account mark while accounts are mixed. Then the compact time in Meta (`2h`, `Mon`, `3 Sep`). Overdue and due-today dates replace the time and take `danger` or `cue`.
- **`new` mark.** Meta in `cue` after the name, for an unscreened sender.
- **Message count.** For conversations, Meta `text3` after the sender: `Pat, Ann  3`.
- **Draft.** A person or thread with an unsent reply shows `Draft:` in `signal` Meta at the start of the secondary line.
- **Lamp.** `inkLamp` background on touch-down, with no delay and no system grey. It stays on the row you return to (1.2). Same height lit or not.
- **Leaving.** After a swipe commit the row slides out in the swipe direction (`motion.slow`), then its height folds (`motion.fast`). After a tap verb elsewhere, it folds in place (`motion.fast`).
- **Long press.** A context menu with the row's verbs in the same names as the swipe and the reader toolbar, and a preview of the item (the latest message, a to-do's detail, an update's line).
- **VoiceOver.** One element per row, label composed as name, state, subject, secondary, time, reason badge: `Pat Colleague. Unread. RustConf 2026 invite. Confirm by Friday. 2 hours ago. Your turn.` Every swipe and menu verb is a custom action.

**`MXSection`.** An eyebrow (`YOUR TURN`, `DUE`), optionally with `· 9 more` in `text3`, and a chevron when it folds. No boxes. A folded section is one 44 pt row: eyebrow, count, chevron.

**`WhyHereLine`.** At the end of every opened item (reader, person page, update body, reading issue, record): mode glyph, `Here because <reason>`, placement status in meta (`You chose`, `Not sure`, `Provisional`, `Waiting for full email`), a disclosure for the assessment detail, and two quiet buttons **Move email…** and **Move sender…**. Each opens the Move sheet:

```
Move this email
──────────────────────────────────
 bubble   Messages         people you write with
 checklist To do           it asks you to do something
 bell     Updates          a service telling you something
 newspaper Reading         something you chose to read
 archivebox Archive        a receipt or record to keep
 tray     Inbox only       no mode
──────────────────────────────────
 [ ] Also teach mxr: mail like this from <sender> goes here
```

Picking a mode applies it at once, folds the item from the current mode, shows the toast with Undo, and records the correction in What you taught (4.8).

**`MXProofSheet`.** For anything that reaches another person or cannot be undone: send with a Safety Check finding, unsubscribe, block, empty trash, a batch let go, a sweep. A system sheet at the medium detent:

```
Let go of 14 updates                      (Title)
These leave Updates. They stay in Inbox and search.
──────────────────────────────────────────
 GitHub        Build #489 failed           12:40
 GitHub        Build #488 passed           11:02
 Linear        3 issues assigned           09:15
 … 11 more                                  ›
──────────────────────────────────────────
 [ Let go of 14 ]                         (primary, full width)
   Cancel
```

The title names the change in words. The rows are the exact items, from the same preview path the mutation uses (AGENTS.md: "Preview destructive and batch operations. Commit only the selection shown in the preview."). Apply sends the previewed selection, never a recomputed one. Dragging the sheet down cancels and changes nothing.

**`MXEmptyState`.** Top-aligned under the header: a Title saying what is not here, one Body line in `text2` naming the next useful place (`Next: 3 in To do`), and the fill action if one exists. When a mode reaches its end for the first time today, the low tide (5.4) plays above the Title.

**`MXSkeleton`.** Only when the cache has nothing (first sync, a new account). The page's own frame with rows in its own shape: `inkFill` bars at the line heights, no shimmer. It appears after 150 ms and holds for at least 400 ms once shown, as on the web.

**`MXErrorState`.** A Title saying what happened in plain words, one Body line saying what still works, one action that can fix it. The raw error sits under a "Details" disclosure. Cached content stays visible above an inline error whenever there is any.

### 4.1 Onboarding and connect

**Purpose.** Connect the phone to BK's mxr server in under a minute, without typing a 64-character secret when he does not have to.

```
┌───────────────────────────────────────────────┐
│                                               │
│  mxr                       (Large title, MONO 1, wght 800)
│  Your mail, from your own server.             │  Body text2
│                                               │
│  [ Pair this phone │ Use an access key ]      │  segmented
│                                               │
│  Server                                       │
│  ┌─────────────────────────────────────────┐  │
│  │ https://mxr.example.com                 │  │  URL keyboard, no autocorrect
│  └─────────────────────────────────────────┘  │
│  Name for this phone                          │
│  ┌─────────────────────────────────────────┐  │
│  │ BK's iPhone                             │  │  from UIDevice name
│  └─────────────────────────────────────────┘  │
│  This phone may                               │
│  ☑ Read mail                    (required)    │
│  ☑ Send mail                                  │
│  ☑ Sort, file and tick off                    │
│  ☑ Use your mail models                       │
│                                               │
│  [        Request access        ]             │  primary
│  Try with sample mail                         │  quiet link
└───────────────────────────────────────────────┘
```

**Pair this phone (default).**

1. Request access calls the gateway's `POST /api/v1/remote/pairings` with `StartPairing` (name, capabilities, mail and cleanup verifiers made on device and kept in the Keychain).
2. The waiting screen:

```
  Approve this phone on your computer
  Open mxr on your computer, go to Settings › Remote
  access, and check that the code matches.

        a3f9  0c1e  77b2                (Display, MONO 1, tabular, letter-spaced)
        Show full code                  (quiet; expands 16 groups of 4)

  Read · Send · Sort · Models           (meta, the requested capabilities)
  Expires in 9:41                       (meta, counts down; cue under 1:00)

  ● Waiting for approval                (meta, pulsing dot)
  Cancel                                (quiet, danger text; runs AbandonPairing)
```

3. The phone retries `ClaimPairing` every 3 s, backing off to 10 s, until it succeeds, is rejected or expires. Check the gateway handler for the exact poll and claim contract before building.
4. Approved: a `.success` haptic, the code row turns `ok` with "Approved", then 0.6 s later the first sync screen.
5. Rejected: `The computer turned this request down.` and **Try again**. Expired: `This request expired after 10 minutes.` and **Request again** (a fresh challenge).

**Use an access key.** Server URL and Access key fields. The key field is secure, with a Paste button. Hint text: `Run mxr serve access-key on your computer, then paste the key.` Validate the shape `<client_id>:<64 hex>` as BK types and say which half is wrong. Connect calls `Authenticate`.

**Try with sample mail.** Loads a bundled demo mailbox from fixtures, with no network. Every root page shows a thin `inkRoom` banner: `Sample mail. Nothing here is real.` and **Connect your server**. Demo mode is how the screenshots in the design gate are made.

**Local (debug builds only).** A third segment, **This Mac**, fills `http://127.0.0.1:<port>` and runs the `/api/v1/auth/local-token` handshake for the simulator.

**Errors, one fix each.**

| What happened | Words | Action |
|---|---|---|
| URL does not answer | `No mxr server answered at mxr.example.com.` | Check the address |
| TLS fails | `The server's certificate is not trusted.` | Details (issuer, expiry) |
| Wrong key | `The server did not accept this key.` | Paste again |
| Older server | `This server runs mxr 0.x. The app needs 0.y or later.` | Copy update command |
| Missing capability later | Verb not drawn; Settings › Server says what is missing | Ask for more access |

**First sync.** After connect, Now appears as soon as `/now` answers. Other tabs fill in the background. No progress screen unless Now takes more than 2 s; then a skeleton in Now's shape with the freshness subtitle `Getting your mail`.

### 4.2 Now

**Purpose.** The front page. At most ten things across the modes that need BK today (D110). The eye lands on the headline, then the first person.

```
┌───────────────────────────────────────────────┐
│ [W ▾]                                   [⋯]   │
│ Now                                           │
│ ● 4m ago                                      │
├───────────────────────────────────────────────┤
│ Four things need you.                         │ Heading, text1 (the daemon's headline)
│ 23 arrived since 18:10 · 3 Messages ·         │ Meta text2, tap → Arrivals
│ 12 Updates · 8 Reading                     ›  │
│                                               │
│ PEOPLE · 9 MORE                               │
│ (P) Pat Colleague                        2h   │
│     RustConf invite · "confirm by Fri"        │
│ (W) Wendy Data                        ▢  1d   │
│     API design discussion                     │
│ DUE                                           │
│ ☐  Pay invoice 2847 · $15,000      Overdue    │ danger
│ ☐  Confirm RustConf ticket           by Fri   │ cue when today
│ UPDATES                                       │
│ ⧉  GitHub code  482 913            Copy  8m   │ OTP row, only while fresh
│ ◔  2 updates from 2 sources · 16:30 digest  › │
│ READING                                       │
│ ▥  The Changelog                              │
│    The state of Rust in 2026, and why async…  │
│ ─────────────────────────────────────────     │
│ Not now: 1 to read this week               ›  │ Meta text3
│                                        [✎]    │
├───────────────────────────────────────────────┤
│ Now  Messages  To do  Reading  More      ( ⌕ )│
└───────────────────────────────────────────────┘
```

- **Data.** `/api/v1/mail/now`, `/arrivals`, `/codes`.
- **Arrivals bar.** One meta line under the headline. Zero counts drop out (D119). Tapping it opens Arrivals (4.8).
- **Sections.** People (Messages rows), Due (To do rows), Updates (the OTP row and one digest row), Reading (one pick). Each row behaves exactly as in its own mode: same swipes, same tap. A tap opens the item in its own mode's page, pushed on the Now stack, so Back returns to Now with that row lit.
- **OTP row.** Shows only while a code from `/codes` is under 15 minutes old: source glyph, source name, the code in Meta at Heading size with tabular figures and a thin space every 3 digits, a **Copy** quiet button, the age. Copy writes the code with `UIPasteboard` options `.localOnly` and `.expirationDate` 3 minutes ahead, plays `.success`, and changes the button to `Copied` for 2 s.
- **Primary.** The headline, the first person. **Secondary.** The other rows. **Hidden.** Reasons (on each item's page), the arrivals breakdown (Arrivals), Not now (one line at the end).
- **Empty.** `Nothing needs you right now.` / `Next: Reading has 1 this week.` The low tide plays the first time Now clears today.
- **Pull to refresh.** Requests a sync. The subtitle shows `Syncing`. No spinner over the list.

### 4.3 Messages and the person page

**Purpose.** People you write with, one row per person (D112). Reply, acknowledge or mark done here.

```
┌───────────────────────────────────────────────┐
│ [W ▾]                                   [⋯]   │
│ Messages                                      │
│ ● 4m ago · 12 people · 4 your turn            │
├───────────────────────────────────────────────┤
│ [Needs attention ▾] [Unread] [Past your pace] │ filter row, scrolls sideways
│                                               │
│ NEW SENDERS · 3                            ›  │ one row; opens the screening loop
│ YOUR TURN                                     │
│ (P) Pat Colleague                        6d   │
│     "I asked my manager and they'll cover…"   │
│ (D) Diana, Eve  2                        5d   │
│     Q1 report body text section 3…            │
│ PINNED                                        │
│ (M) Maya Ortiz                           1w   │
│ RECENT                                        │
│ (I) Iris Chen                            3w   │
│ QUIET · 12                                 ›  │
└───────────────────────────────────────────────┘
```

- **Data.** `/api/v1/mail/people`, `/people/page`, `/people/ack`.
- **Filters (D162, 36).** A menu (Needs attention, Your turn, Waiting on them, Everyone) and two toggles (Unread, Past your pace), drawn as chips with `signalSoft` when on. A second meta line appears only when a filter is on: `2 shown · 12 need attention · Clear filters`. The header count never changes with a filter.
- **Row.** Avatar, name (with message count for groups), secondary line is the latest message's first line in quotes or the topic, time. Past your pace puts the time in `cue`.
- **New senders.** Unscreened senders are not mixed into Your turn. They collect behind one `NEW SENDERS · 3` row. Tapping it opens the **screening loop**, a full-height sheet showing one sender at a time:

```
  New sender · 1 of 3                       Done
  ─────────────────────────────────────────────
  Uma Designer                                (Display)
  uma@studio.example                          (Meta)
  Portfolio review request                    (Heading)
  Hi BK, I saw your talk at RustConf and      (Reading, 4 lines)
  wondered whether you'd be open to…
  Here because: first email from this address (WhyHere meta)
  ─────────────────────────────────────────────
  ┌──────────────────┐ ┌──────────────────┐
  │ bubble  Messages │ │ bell    Updates  │   56 pt, secondary buttons
  └──────────────────┘ └──────────────────┘
  ┌──────────────────┐ ┌──────────────────┐
  │ newspaper Reading│ │ nosign  Block    │   Block in danger text
  └──────────────────┘ └──────────────────┘
```

  A choice applies at once with a `.selection` haptic, advances to the next sender with the auto-advance motion (5.3), and toasts with Undo. The sender's own decision can be undone for 10 minutes (`SENDER_UNDO_WINDOW_SECS`, `arrivals.rs`). Block goes through a proof sheet first. The last choice ends with the small low tide and `All new senders sorted.`. The row's long-press menu offers the same four choices, so a single sender can be sorted without the loop.

**The person page** (pushed):

```
┌───────────────────────────────────────────────┐
│ ‹ Messages                              [⋯]   │
├───────────────────────────────────────────────┤
│ Pat Colleague                                 │ Display
│ You've written 14 times since 2024.           │ Body text2, the daemon's sentence
│ Usually replies in a day.                     │
│ [RustConf 2026 invite · 1 of 2 ▾]             │ topic menu, Control
│ People: Pat, you                           ›  │ folded disclosure
│ ─────────────────────────────────────────     │
│ Pat · Mon 20 Oct, 09:12                       │ Meta (earlier, folded to one line)
│ ─────────────────────────────────────────     │
│ Pat                    Today, 14:02 · 2h ago  │ Heading + Meta
│ I asked my manager and they'll cover the      │ Reading
│ ticket. Can you confirm by Friday so I can    │
│ book?                                         │
│ Show quoted text · 12 lines                   │ quiet
│                                               │
│ bubble Here because: your turn since Mon      │ WhyHereLine
│ You chose · Move email… · Move sender…        │
│ ┌─────────────────────────────────────────┐   │
│ │ Reply to Pat…                           │   │ inkLamp, the inline reply
│ └─────────────────────────────────────────┘   │
│ [ Got it ]                                    │ quiet chip
├───────────────────────────────────────────────┤
│ ✓ Done here   ⏲ Reply later   ☑ To do    ⋯   │ bottom toolbar
└───────────────────────────────────────────────┘
```

- Opens at the start of the latest message, in full. Earlier messages fold to one line each (sender, time, first words) and expand on tap. The tab bar hides on this page; the bottom toolbar replaces it.
- **Topic menu.** Switches between this person's open topics. The one that needs BK first is selected on open.
- **Got it.** Tapping it shows an inline proof under the reply field, because it reaches a person: `Send "Got it, thanks." to Pat Colleague from work@…` with **Send** (primary) and **Edit** (opens the reply with that text). Send goes through the undo-send countdown (4.11).
- **After sending or done here.** The topic folds, the next topic opens, and the toast names both. When the person has nothing left, the page auto-advances to the next person with your turn (5.3), or returns to the list if Settings › Triage › After an action says so.
- **Leaving with a draft.** The reply saves silently. The row shows `Draft:` and reopening resumes it.

### 4.4 To do

**Purpose.** Things email asked BK to do, by when to act. Glance and tick off without opening.

```
┌───────────────────────────────────────────────┐
│ [W ▾]                                   [⋯]   │
│ To do                                         │
│ ● 4m ago · 2 overdue · 3 today                │
├───────────────────────────────────────────────┤
│ OVERDUE · 2                                   │ eyebrow in danger
│ ◯  Pay invoice 2847 · $15,000       Tue       │ ring and date in danger
│    Frank Billing · from Mon                   │
│ ◯  Return the lease form            Sun       │
│    Acme Lettings · from Thu                   │
│ TODAY · 3                                     │
│ ◯  Confirm RustConf ticket       by today     │ date in cue
│    Pat Colleague · from Fri                   │
│ ◯  Send the sync agenda              18:00    │
│    from you                                   │
│ COMING UP · 2                              ›  │
│ LATER · 3                                  ›  │
│ DONE · 14                                  ›  │
│                                        [✎]    │
└───────────────────────────────────────────────┘
```

- **Data.** `/api/v1/mail/todos`, `/todos/in/{state}`, `/todos/{id}/schedule`, `/todos/{id}/resolution`, `/todos/{id}/edit`.
- **Order.** Overdue first (the daemon's `overdue` flag, oldest first), then Today, Coming up, Later, Done (folded). Within a section, by act-by time.
- **Row.** Lead: a 22 pt circle checkbox in a 40 pt column, `inputBorder` ring, `danger` at 70% for overdue. Primary: the thing to do (never the subject). Secondary: who it is from and when, or `from you`. Trail: the date in Meta: `danger` when overdue, `cue` when due today, `text2` otherwise.
- **Tick off.** Tapping the checkbox (44 pt hit) fills it with `signal` and draws the tick in 0.12 s with a `.soft` impact, then the row folds. The toast says `Done: Pay invoice 2847` with Undo. Tapping the row elsewhere opens the to-do page.
- **The to-do page** (pushed). Title (the task in Display), when (Meta, absolute), who, the money or reference the daemon extracted, the source email collapsed to its first 3 lines with **Open email**, then `WhyHereLine`. Bottom toolbar: **Done** (primary), **Schedule**, **Edit**, ⋯ (Not a to do, Open email, Copy).
- **Schedule sheet** (medium detent):

```
  When should this come back?              (Title)
  ┌───────────────────────────────────────┐
  │ next thu 9am                          │   natural language field
  └───────────────────────────────────────┘
  Thu 24 Dec, 09:00                          live parse in Meta, signal
  ─────────────────────────────────────────
  Later today               18:00
  Tonight                   21:00
  Tomorrow morning          Fri 08:00
  Weekend                   Sat 09:00
  Next Monday               Mon 08:00
  Pick a date and time                   ›
  ─────────────────────────────────────────
  [ Schedule ]
```

  The presets are the daemon's (`SNOOZE_PRESETS`, `crates/config/src/snooze.rs`), so their times match the CLI. The natural-language field parses through the daemon's time route (check `time_routes.rs`). A field that cannot be parsed says `Couldn't read that as a time.` under it and leaves Schedule pointing at it, never disabled.
- **Make a to do** from any email (reader toolbar ⋯, row long-press, swipe on Inbox): the same sheet shape with a title field prefilled from the daemon's suggestion, a date row and a note. The new to-do lands in its section with the change-landing mark.
- **Empty.** `Nothing due today.` / `Next: Coming up has 2.` Low tide when the last overdue or today item is done (27's definition).

### 4.5 Updates

**Purpose.** A notification reel gathered twice a day. One line per source says the thing, so BK rarely opens the email (BK, 2026-10-14).

```
┌───────────────────────────────────────────────┐
│ ‹ More                                  [⋯]   │
│ Updates                                       │
│ ● 16:30 digest · 9 updates from 6 sources     │
├───────────────────────────────────────────────┤
│ ┌─────────────────────────────────────────┐   │
│ │ shield  GitHub sign-in code   482 913   │   │ pinned OTP banner, inkLamp
│ │ expires in 8m                  [Copy]   │   │
│ └─────────────────────────────────────────┘   │
│ ON THE WAY                                    │
│ ▣  Parcel from Kestrel Books   Out for delivery│ ok when delivered
│    Arrives today · DPD 1Z4…                   │
│ NEEDS A LOOK · 2                              │
│ ◔  GitHub      Build #489 failed at integration│
│ ◔  Bank        Card payment of £412 declined   │
│ CHANGED · 3                                   │
│ ◔  Linear      3 issues assigned to you       │
│ …                                             │
│ ROUTINE · 4 sources                        ›  │ folded
│ ─────────────────────────────────────────     │
│ [ Let go of this digest ]                     │ secondary, opens proof
└───────────────────────────────────────────────┘
```

- **Data.** `/api/v1/mail/updates`, `/updates/sources`, `/updates/let-go`, `/codes`. Parcel lines come from the deliveries data the daemon already joins into the digest (one status row per delivery, v0.6.66).
- **OTP banner.** The one exception to "no boxes": a pinned strip on `inkLamp`, full width, square, while a code is fresh. Same copy behaviour as Now (4.2). It leaves when the code expires.
- **Rows.** One line per source: source glyph, source name in Body strong (unseen) or Body (seen), the update's line, time in the trail. Tap expands the update's body inline under the line in the reading voice (the web's `Space` peek), with `Open email` and the absolute arrival time. A second tap folds it.
- **Source tuning.** Long press, or the trailing long swipe, opens **Tune GitHub**: Show as (Needs a look, Changed, Routine, Hide), Notify (Never by default, or Codes only), and Move sender to Messages or Reading. Changes apply to future mail and show in What you taught.
- **Let go.** The whole digest goes through `MXProofSheet` listing every email by source. A single source's swipe lets go of that source's lines at once, with Undo.
- **Primary.** The first Needs a look line. **Hidden.** Routine (folded, BK's choice 2026-10-14), each body (tap), tuning (long press).
- **Empty.** `The 16:30 digest is let go.` / `Next digest at 08:30.` Low tide on letting go of the current digest.

### 4.6 Reading and the reader

**Purpose.** Newsletters BK chose, as tonight's edition. An edition you read, not a list you process.

```
┌───────────────────────────────────────────────┐
│ [W ▾]                                   [⋯]   │
│ Reading                                       │
│ ● Tonight's edition · 8 issues                │
├───────────────────────────────────────────────┤
│ [ Tonight │ Later · 5 ]                       │ segmented
│                                               │
│ ▥  The Changelog                     9 min    │
│    The state of Rust in 2026, and why async   │ dek, 2 lines allowed here
│    finally feels finished                     │
│ ▥  This Week in Rust                 Wed      │
│    Issue 571: new compiler release, and a…    │
└───────────────────────────────────────────────┘
```

- **Data.** `/api/v1/mail/reading`, `/reading/later`, `/reading/items/{key}`, `/reading/items/{key}/article`, `/reading/highlights`, `/reading/sources`.
- **Row.** Source glyph (the newsletter's favicon only if the daemon cached it; never fetched from the phone), source name, reading time in Meta, the dek as up to two secondary lines. This is the only list where the secondary line may wrap to two, because the dek is the content.
- **The reader** (pushed, tab bar hidden):

```
┌───────────────────────────────────────────────┐
│ ‹ Reading                          Aa   [⋯]   │
│▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔                               │ 2 pt progress line in signal
├───────────────────────────────────────────────┤
│ The Changelog · Mon 15 Dec, 07:02 · 9 min     │ Meta
│                                               │
│ The state of Rust in 2026, and why            │ Display
│ async finally feels finished                  │
│                                               │
│ Body text in the reading voice at 18/28,      │ Reading, CASL 0.3
│ CASL 0.3, 16 pt margins. Links in signal,     │
│ underlined 1 px. Images full width, square.   │
│ …                                             │
│ ─────────────────────────────────────────     │
│ newspaper Here because: you subscribed in May │ WhyHereLine
│ Next: This Week in Rust                    ›  │
├───────────────────────────────────────────────┤
│ ⏲ Later   ⤢ Let go   ⊘ Unsubscribe   →Next    │ bottom toolbar
└───────────────────────────────────────────────┘
```

- The article view is the daemon's extracted article, set natively in the reading voice. **Original** in ⋯ switches to the HTML canvas (4.10) on the warm paper page.
- **Aa sheet.** Text size (reader offset), line width (Narrow 60ch, Wide full), and theme for the reader only (follow app, Paper). Changes preview live behind the sheet.
- **Progress.** A 2 pt `signal` line under the navigation bar, and the issue's position saved every 2 s so it reopens where BK stopped.
- **Highlights.** Selecting text adds **Highlight** to the edit menu. Highlights draw as a `cue` 18% underlay and go to Marginalia (D121).
- **Toolbar verbs.** Later (moves to the Later shelf), Let go (done with this issue), Unsubscribe (proof sheet naming the method: one-click, mailto or a link to open), Next (auto-advance to the next issue). Reaching the end of the article shows the same four verbs as a footer, the natural end of reading.
- **Empty.** `Tonight's edition is read.` / `Next: Later has 5.` Low tide when the last issue is read or let go.

### 4.7 Archive, a record and subscriptions

**Purpose.** The cabinet of receipts, orders, trips, bills and contracts, found by asking.

```
┌───────────────────────────────────────────────┐
│ ‹ More                                  [⋯]   │
│ Archive                                       │
│ ● 4m ago · 312 records                        │
├───────────────────────────────────────────────┤
│ ┌─────────────────────────────────────────┐   │
│ │ What are you looking for?               │   │ Heading-size field, inkFill
│ └─────────────────────────────────────────┘   │
│ [ Records │ Subscriptions ]                   │
│ [All] [Invoices] [Receipts] [Orders] [Trips]… │ chips, scroll sideways
│                                               │
│ DECEMBER 2026 · 14 · $1,204.50                │ eyebrow with total, tabular
│ $15,000.00  Frank Billing                     │ amount lead, 88 pt, right-aligned
│             Invoice 2847 · due Fri            │
│ $   120.00  Hosting Co                        │
│             Receipt · 3 Dec                   │
│ NOVEMBER 2026 · 22 · $2,310.18                │
│ …                                             │
└───────────────────────────────────────────────┘
```

- **Data.** `/api/v1/mail/records`, `/records/answer`, `/records/subscriptions`, `/records/{id}`, `/records/{id}/field`, `/records/export`.
- **Ask.** Submitting the field calls `/records/answer`. The answer appears above the ledger as a short paragraph in the reading voice with `ModelMark` (`model · local` or `model · cloud`, D136), and the records it cites as rows under it. The best match is lit. Without the AI capability, the field searches records by text and says nothing about models.
- **Amounts.** Meta with tabular figures, right-aligned in the lead column, currency as the record has it. Month totals per currency; mixed currencies show each total on its own line.
- **Record page** (pushed). Title: issuer and kind. Then each field as a row: label (Meta `text3`), value (Body `text1`), provenance (Meta `text3`: `from the email`, `from a pattern · unchecked`). **Correct a field** opens an edit row with the original shown struck in `text3`. Then the source email collapsed, **Open email**, and `WhyHereLine`. Toolbar: Open email, Share (exports the record and its PDF attachment if any), ⋯.
- **Subscriptions.** Rows: service name, price and cadence (`£9.99 / month`), next renewal in Meta. A price change shows `was £7.99` in `cue` and a `cue` eyebrow `PRICE CHANGED · 2` at the top. Renewals in the next 7 days sit under `RENEWING SOON`. Tap opens the subscription page with its charge history as a ledger.
- **Archive has no finishing moment** (27).
- **Empty.** `No records yet.` / `Receipts, invoices and bookings appear here as they arrive.`

### 4.8 Arrivals and What you taught

**Purpose.** Trust in what is hidden: what arrived since BK last looked, where it went, and what he has taught mxr.

```
┌───────────────────────────────────────────────┐
│ ‹ Now                                         │
│ Arrivals                                      │
│ ● since 18:10                                 │
├───────────────────────────────────────────────┤
│ [ Since last visit │ Needs sorting · 4 │ What you taught ] │
│                                               │
│ 23 arrived since 18:10.                       │ Heading
│ MESSAGES · 3                               ›  │
│ (P) Pat Colleague                       2h    │
│ UPDATES · 12                               ›  │
│ READING · 8                                ›  │
└───────────────────────────────────────────────┘
```

- **Data.** `/api/v1/mail/arrivals`, `/arrivals/list`, `/arrivals/modes`, `/messages/{id}/move`, `/corrections`, `/moves/{id}/undo`.
- **Since last visit.** Grouped by mode, each group folded to its first 3 rows with a chevron to all. "Since" is the daemon's last-visit mark, the same number as Now's arrivals bar (D132).
- **Needs sorting.** Emails the daemon was not sure about (`Not sure`, `Provisional`). On this page only, rows have a fixed third line: five mode chips (Messages, To do, Updates, Reading, Archive) with the daemon's guess outlined in `signal`. The row is that height whether lit or not. Tapping a chip moves the email, folds the row and toasts with Undo.
- **What you taught.** The corrections log, newest first: `Moved Stripe receipts to Archive`, Meta `Tue 16 Dec, 14:02 · sender rule`, and **Undo** while the daemon allows it. An undone correction shows `Undone` in `text3` and stays in the list for the session.
- **Empty.** `Nothing new since 18:10.` / `Needs sorting`: `Everything is where it belongs.`

### 4.9 Inbox and the mailboxes

**Purpose.** The way back to everything, in arrival order, honest and quiet (D109).

```
┌───────────────────────────────────────────────┐
│ ‹ More                                  [⋯]   │
│ Inbox                                         │
│ ● 4m ago · 49 conversations                   │
├───────────────────────────────────────────────┤
│ (M) Mia, Nate, Oscar  5            ▤  Wed     │ unread: Body strong, text1
│     PR review: fix auth middleware            │
│ (H) Hank, Iris, Jack  3                Wed    │ read: Body, text2
│     Team standup notes                        │
│ (R) Rosa PM                        ▤  Wed     │
│     Database migration plan                   │
└───────────────────────────────────────────────┘
```

- **Data.** `/api/v1/mail/places/{place}`, `/places/{place}/sweep`, plus the mailbox routes in `routes_v6.rs`.
- **Row.** Avatar, senders with count, mode marks and time in the trail, subject as the secondary line. Settings › Density › "Show snippet" adds the snippet after the subject on the same line in `text3`.
- **One unit.** Lists count conversations, and the reader says `2 of 49` in the same unit (D132).
- **Multi-select.** Edit in the ⋯ menu, or a two-finger pan down the avatars, selects rows (`selection` fill, a 22 pt check in the lead). A bottom toolbar replaces the tab bar: Done here, Move, Label, Mark read, ⋯. Batches over 10 items go through the proof sheet.
- **Starred.** Same rows, star glyph in `star`.
- **Sent.** Row shows recipients (`To Pat, Ann`) as the primary line.
- **Drafts.** Row primary is the recipients or `No recipients`, secondary the subject or first line, trail the last-saved time. A draft edited on two devices shows `Changed elsewhere` in `cue`. Opening it asks once: **Keep this one**, **Use the other**, or **Keep both** (the second becomes its own draft).
- **Snoozed.** Trail shows the wake time in Meta (`Fri 08:00`). Swipe offers Wake now.
- **Reply later.** Same rows. The page's name is "Reply later" (28).
- **All mail.** Inbox rows with a mode mark for where each one lives.
- **Trash.** Rows with `Deletes in 23 days` in Meta when the provider says so. **Empty trash** in ⋯ uses the proof sheet with the count and the "cannot be undone" line.
- **Labels.** A label page is an Inbox list titled with the label, its 6 pt colour square before the title.
- **Sweep.** Where the daemon offers a sweep for a place, ⋯ has **Clear older than…** which opens a proof sheet.

### 4.10 The thread reader

**Purpose.** One conversation, read in full. The message is centre stage.

```
┌───────────────────────────────────────────────┐
│ ‹ Inbox                 2 of 49    ⌃  ⌄  [⋯]  │ position in the list's unit, prev and next
├───────────────────────────────────────────────┤
│ PR review: fix auth middleware                │ Display
│ You and Mia: 3 emails · your turn since Wed   │ Body text2, relationship line
│ ┌ model · local ──────────────────────────┐   │ gist, long threads only (D100)
│ │ Mia approved the change and asks you to │   │ Reading, collapsible
│ │ merge by Friday.                        │   │
│ └─────────────────────────────────────────┘   │
│ ─────────────────────────────────────────     │
│ Mia · Wed 22 Oct, 10:02                     › │ folded
│ Nate · Wed 22 Oct, 11:40                    › │ folded
│ ─────────────────────────────────────────     │
│ (O) Oscar                                     │ Heading
│     to you, Mia, Nate · Wed 22 Oct, 14:15     │ Meta, absolute (D148)
│ [shield 3 trackers blocked · images off]      │ chip, Meta
│ [ Themed │ Light page │ Original ]            │ only for HTML mail
│                                               │
│ Message body (native reading voice or the     │
│ HTML canvas)                                  │
│ Show quoted text · 24 lines                   │
│                                               │
│ paperclip  Q3-numbers.xlsx         84 KB      │ attachments as rows
│ paperclip  diagram.png            1.2 MB      │
│                                               │
│ tray Here because: arrived in Inbox           │ WhyHereLine
│ Not sure · Move email… · Move sender…         │
│ ┌─────────────────────────────────────────┐   │
│ │ Reply to all…                           │   │ inline reply
│ └─────────────────────────────────────────┘   │
├───────────────────────────────────────────────┤
│ ✓ Done here  ⏲ Snooze  ☑ To do  ↗ Move  ↩ Reply│ toolbar; Reply filled
└───────────────────────────────────────────────┘
```

- **Data.** Thread and message routes in `routes_v6.rs` and `thread_context_routes.rs`, `/messages/{id}/move`, `/rows/seen`.
- **Opening.** Pushed from any list. Opens at the latest message's start; earlier messages are one line each (sender, absolute time, first words) and expand on tap. Opening marks the thread seen through `/rows/seen`; showing the row lit never does.
- **Arrival time.** Every message header shows the absolute local time: `Today, 14:02 · 2h ago`, `Tue 21 Oct, 14:02`, `Tue 21 Oct 2025, 14:02` for another year. One formatter, `MXDate.received`, ported from `formatReceived` in `apps/web/src/lib/format.ts`. Folded lines keep the time. Long press on a time shows the long form with the time zone.
- **Body rendering. Three paths, chosen per message:**
  1. **Plain text and conversational HTML** (no layout tables, no background colours, at most 2 images): rendered natively from the daemon's reader text, in the reading voice, theme colours, links in `signal`. This is "Themed", the default for these.
  2. **Complex HTML** (layout tables, explicit backgrounds, or more than 2 images): a `WKWebView` canvas. In dark themes it defaults to **Light page**: the HTML on a full-bleed warm paper canvas (`#f8f5f2`, Paper's desk) with a 1 px `rule` edge above and below, and a 6% overlay of the app's desk colour to cut glare at night. Never inverted. In light themes it defaults to **Original**.
  3. **Original**: the sender's HTML on its own background, unmodified apart from blocked remote content.
  The segmented control shows only for HTML mail. The choice is remembered per sender.
- **The canvas.** `WKWebView` with a non-persistent `WKWebsiteDataStore`, JavaScript off (`WKWebpagePreferences.allowsContentJavaScript = false`), a `WKContentRuleList` that blocks every remote load unless BK allowed images, and a viewport that fits the email's width to the screen. Its height follows `scrollView.contentSize` so the thread scrolls as one page. Links open in `SFSafariViewController`; `mailto:` opens compose. Long-press link previews stay native.
- **Tracker shield.** The chip counts blocked remote loads and known tracking pixels. Tap opens a sheet listing each blocked host, then **Load images once** and **Always load images from Kestrel Books**. Remote content follows the server's `render.html_remote_content` default unless BK overrides it on the phone.
- **Quoted text.** Collapsed to one quiet line with its line count. Signatures over 4 lines fold the same way.
- **Attachments.** Rows after the body: glyph by type, name, size. Tap previews in Quick Look. Long press: Share, Save to Files. Inline images show in place.
- **Toolbar.** Done here, Snooze (presets sheet as in 4.4), To do (make a to do), Move (the Move sheet), Reply (primary; long press: Reply all, Forward). ⋯ holds Star, Mark unread, Label, Reply later, Print, Show original source, Block sender, Trash.
- **Prev and next.** The ⌃ ⌄ buttons and a horizontal swipe on the subject area move through the list the reader came from, in its order.
- **After an action.** Auto-advance (5.3) to the next item in the same list, per Settings › Triage › After an action (Next, Previous, Back to the list).

### 4.11 Compose, reply and forward

**Purpose.** Writing the email. The text is the one lit thing (36, rule 1).

**Reply** opens inline under the message it answers (36, rule 2), on `inkLamp` with a 2 pt `signal` leading edge:

```
│ Pat Lee                    Tue 21 Oct, 16:40 · 2h ago │
│ Can you make the Thursday review?                      │
│▌To Pat Lee · reply all                     [W] work   │ Meta; tap to open recipients
│▌                                                       │
│▌Thursday works, any time after 2.                      │ Reading, text1
│▌Numbers by Wednesday.|                                 │
│▌                                                       │
│▌▸ signature · Bhekani                                  │ folded
│▌────────────────────────────────────────────           │
│▌pencil.line Draft for me   paperclip   ⤢    [ Send ]   │
```

- Focusing the field raises the keyboard. The thread scrolls so the cursor and Send stay in view. ⤢ moves the same reply into the full sheet with a two-line quote of the message at the top.
- **Recipients.** One quiet line `To Pat Lee · reply all`. Tapping it opens To, Cc and Bcc as three plain rows with chips. Reply all recalculates To and Cc.
- **One unsent reply per conversation.** Replying again resumes it.

**New message** is a sheet at the large detent:

```
  New message                                ⤢    Close
  ─────────────────────────────────────────────
  [W] work · bk@work.example ▾                    (only with more than one address)
  To   (A) Ann Lee ×  type a name…        Cc  Bcc
  Subject
  ─────────────────────────────────────────────
  Write your message.                             (Reading, placeholder in text3)

  ▸ signature · work default
  ─────────────────────────────────────────────
  pencil.line Draft for me   paperclip Attach   ⋯   [ Send ▾ ]
```

- **Chips.** 3 pt radius, `rule` border, Meta, with the contact's initial. A chip turns `cue` outlined when the address is new to BK, `danger` when it is malformed. Contacts come from the daemon's people data.
- **Attachments.** Attach opens Photos, Files, Camera and Scan document. Each attachment is a row with name and size above the editor's bottom bar. Over the provider's limit, the row says `Too large for Gmail (25 MB). Share a link instead?`.
- **Draft for me** (36). Drawn only with the AI capability and a model turned on. One help line (`Draft a reply, or say what it should say`) that returns a proof: additions underlined in `signal`, cuts struck in `text3`, gaps in `cue`. Accept, Revise, Keep mine. Model text keeps a dotted `text3` underline until edited (D136). No sparkle.
- **Durable drafts.** The draft saves locally on every pause of 600 ms and to the server after that. Saving is silent; only a failure shows, as one Meta line above Send. Closing keeps the draft.
- **Send menu** (long press Send): Send later, Send and done here. **Send later** opens the time sheet (presets plus natural language, as 4.4).
- **Safety Check.** Before sending, the daemon's safety check runs (crate `safety`). If it finds something (an attachment mentioned but missing, a recipient outside the usual circle, reply all to many people, a gap left from Draft for me), Send opens a proof sheet listing each finding with **Fix** (jumps to it) and **Send anyway**. With no findings, Send sends.
- **Undo send.** After Send, the sheet closes at once. The toast reads `Sending in 10s` with **Undo**, and a 2 pt `signal` line along the toast's bottom drains over the window. The window is 0, 5, 10 (default) or 30 s, as on the web (`UndoSendSeconds`). It uses the daemon's schedule-send hold (`undo_window: true`). Undo reopens the draft exactly as it was, cursor included.
- **Esc never destroys** (36). Swiping the sheet down keeps the draft. Discarding is in ⋯ and asks once.

### 4.12 Search

**Purpose.** Find any email, from the bottom of the screen.

```
┌───────────────────────────────────────────────┐
│ Search                                        │
├───────────────────────────────────────────────┤
│ [ Exact │ Hybrid │ Meaning ]                  │ segmented
│ SAVED                                         │
│ ⌕ Invoices this year                          │
│ ⌕ From Pat, has attachment                    │
│ RECENT                                        │
│ ⌕ rustconf ticket                         ×   │
├───────────────────────────────────────────────┤
│ ┌─────────────────────────────────────────┐   │ system search field at the bottom
│ │ ⌕ Search mail                           │   │
│ └─────────────────────────────────────────┘   │
└───────────────────────────────────────────────┘
```

- **Data.** The search routes and `/saved-searches/*`, `/semantic/status`.
- **Modes.** Exact, Hybrid and Meaning, the web's words. The default matches the server's setting. When the semantic index is not ready, Meaning stays tappable and shows `The meaning index is 64% built. Try Exact or Hybrid for now.` above the results.
- **Tokens.** Typing `from:`, `to:`, `has:attachment`, `after:` or a mode name turns into a chip in the field (iOS search tokens). Suggestions under the field offer people and labels as tokens.
- **Results.** A page titled with the query, rows as Inbox rows, grouped and counted in conversations (`2 conversations`). Matched words in `text1` Body strong inside the secondary line. ⋯ has **Save this search**.
- **Offline.** Exact search runs on the local cache and says `Searching what's on this phone.` Hybrid and Meaning need the server and say so.
- **Empty.** `No mail matches "rustconf ticket".` / `Try Meaning, or fewer words.`

### 4.13 Settings

A pushed list from More, grouped. Every row is 48 pt. Every choice shows its current value in `text2` Meta on the right.

| Group | Rows |
|---|---|
| Appearance | Theme: four swatches (each a 44 pt square showing desk, lamp, text1 and signal stripes) and Match system with its dark and light pair. Density: Compact, Regular, Comfortable. Show snippet in Inbox. App icon: Midnight, Paper, Eclipse (6.4). |
| Reading | Text size in the reader. HTML mail: Choose for me (default), Always Light page, Always Original. Load remote images: Ask (default), Always, Never. |
| Triage | After an action: Next item (default), Previous item, Back to the list. Swipe actions: per list type (Inbox and mailboxes, Messages), leading short and long, trailing short and long, each a picker of that list's verbs. Mode lists use fixed swipes (5.1) so they match every client. |
| Compose | Undo send window: Off, 5 s, 10 s, 30 s. Default account. Signatures. Draft for me: model and "Cloud models may read your past mail", as 36 sets out. |
| Notifications | People whose turn it is (on), Due today (on), Sign-in codes (on), Quiet hours (off). Updates and Reading never notify, and the page says so. |
| Feedback | Haptics (on), Sounds (off; the low tide's chime only). |
| Tabs | Fourth tab: Reading, Updates, Archive or Inbox. |
| Accounts | The server's accounts with their marks, names, addresses and sync state. Reorder sets the order in the account menu. |
| Server | URL, this phone's name, granted capabilities (Read, Send, Triage, Models) each with what it allows, server version and protocol, last sync, **Ask for more access** (starts a new pairing with the extra capabilities), **Sign out of this server** (proof sheet: what is removed from the phone and that the server forgets this phone). |
| About | Version, licenses (Recursive OFL), privacy. |

## 5. Gestures, haptics and motion

### 5.1 Swipes

One custom row gesture, `MXSwipe`, built on a `UIPanGestureRecognizer` through `UIGestureRecognizerRepresentable`, because SwiftUI's `swipeActions` cannot commit two different actions by distance. Lists are `ScrollView` plus `LazyVStack`, not `List`.

**Mechanics.**

| Rule | Value |
|---|---|
| Axis lock | Horizontal only when the first 10 pt of travel is at least 1.5 times more horizontal than vertical. Otherwise the scroll view wins. |
| Back gesture | A pan that starts within 24 pt of the leading screen edge is ignored, so the system back swipe always works. |
| Stage 1 arms | At 72 pt of travel |
| Stage 2 arms | At 55% of the row width (about 215 pt on a 390 pt screen) |
| Flick | Release faster than 900 pt/s in the swipe direction after 40 pt commits stage 1 |
| Release below stage 1 | Springs back in `motion.slow`, bounce 0 |
| Commit | The row slides out in the swipe direction (`motion.slow`), then its height folds (`motion.fast`). Stage actions that open a sheet (Snooze, Schedule, Move, Tune) spring back and open the sheet. |
| Visual | Under the row, a fill in the action's colour and the action's glyph and label in Control weight, travelling with the row's edge. When stage 2 arms, the fill and label cross-fade to stage 2's in `motion.fast` and the glyph scales from 1.0 to 1.08. |
| Colours | Done, let go, read: `signalSoft` with `signal`. Snooze, later, schedule, star, pin: `cue` at 18% over the desk with `cue`. Trash, block, unsubscribe: `danger` at 18% over the desk with `danger`. Neutral (mark unread, tune): `inkOverlay` with `text1`. |
| One row at a time | Starting a swipe on one row settles any other open row. |

**Defaults per list.** Short means stage 1, long means stage 2. A dash means no action in that direction.

| List | Leading short | Leading long | Trailing short | Trailing long | Configurable |
|---|---|---|---|---|---|
| Inbox, mailboxes, search results | Mark read or unread | Star | Done here | Snooze (sheet) | Yes |
| Messages (person row) | Mark read or unread | Pin | Done here | Reply later | Yes |
| Now | As the row's own mode | As the row's own mode | As the row's own mode | As the row's own mode | No |
| To do | Done | Tomorrow morning | Schedule (sheet) | Not a to do | No |
| Updates (source line) | Mark seen | n/a | Let go of this source | Tune source (sheet) | No |
| Reading (issue) | Later | n/a | Let go | Unsubscribe (proof sheet) | No |
| Archive (record) | n/a | n/a | Open email | n/a | No |
| Drafts | n/a | n/a | Discard (asks once) | n/a | No |
| Trash | Restore | n/a | Delete now (proof sheet) | n/a | No |
| Arrivals, Needs sorting | Keep where it is | n/a | Move (sheet) | n/a | No |

Every swipe action is also a long-press menu item and a VoiceOver custom action with the same name.

### 5.2 Haptics

Haptics confirm a threshold or a result. Routine success is quiet. All through `MXHaptics`, which respects Settings › Feedback › Haptics and checks `CHHapticEngine.capabilitiesForHardware()`. Generators are prepared when a gesture begins, so the first tick has no lag.

| Moment | Haptic |
|---|---|
| Swipe crosses stage 1 (either way) | `UISelectionFeedbackGenerator` |
| Swipe crosses stage 2 | `UIImpactFeedbackGenerator(.medium)`, intensity 0.7 |
| Swipe falls back below a stage | Selection |
| Swipe commits | None (the arm tick was the confirmation) |
| To-do ticked by its checkbox | `.soft` impact, intensity 0.5 |
| Undo (toast, shake or gesture) | `.rigid` impact, intensity 0.4 |
| Send pressed | `.medium` impact, intensity 0.6. Nothing when it actually sends. |
| Code copied | `.success` notification |
| Pairing approved | `.success` notification |
| Screening choice | Selection |
| A change failed (send rejected, queued change refused) | `.error` notification |
| Pull to refresh | System |
| Low tide | The custom `tide` pattern below |

**The `tide` pattern** (Core Haptics, `Resources/Haptics/tide.ahap`):

- One continuous event at time 0, duration 1.1 s, intensity 0.18, sharpness 0.05, with an intensity curve falling from 0.18 to 0 by 1.1 s. It feels like water drawing back.
- One transient at 0.72 s, intensity 0.3, sharpness 0.4: the first glint.
- Plays once with the scene, never with Reduce Motion's still frame.

### 5.3 Auto-advance

When BK acts on the item a page shows (Done here, Let go, Send, Got it, a screening choice), the page moves to the next item without popping the stack.

1. The verb applies optimistically and the toast names it and the next item.
2. The current content fades out and moves 24 pt toward the leading edge with ease-in over `motion.base`.
3. In the same transaction, the next item's content arrives from 24 pt trailing with ease-out over `motion.base`. The navigation title and the `2 of 49` position update without animation.
4. The list underneath has already folded the finished row, so Back lands on the next row, lit.
5. With no next item, the page pops back to the list. If that list is now clear, its empty state shows and the low tide plays if it is the first time today.

Reduce Motion: step 2 and 3 become one 0.12 s crossfade.

### 5.4 The low tide

The earned moment when a mode is put to bed (27: Now has no items; Messages has no Your turn; To do has nothing due today or earlier; Updates' current digest is let go; Reading's edition is read or let go; Archive has none). It plays once per mode per day, recorded in `UserDefaults` keyed by mode and local date. Losing that record only replays the scene.

**Layout.** Top of the empty state, full width inside the gutters, 112 pt tall (56 pt for the small size used by screening and Focus). Under it, the Title (`Messages is clear.`) and the Body line (`Next: 3 in To do.`). The pair is a `role=status` element for VoiceOver, which reads the two lines.

**Drawing.** A SwiftUI `Canvas` port of `apps/web/src/features/low-tide/LowTide.tsx`, in a 480 × 120 coordinate space scaled to fill the width and cropped vertically to the height (`slice`):

| Layer | Shape (480 × 120 space) | Colour |
|---|---|---|
| Sand | Rect 0,0 to 480,120 | `inkDesk` |
| Pools | Ellipses at (108, 92) r 34 × 5, (296, 102) r 46 × 6, (408, 86) r 22 × 3.5 | `signal` mixed 16% into `inkDesk` |
| Wet sand | `M0 58 Q60 52 120 57 T240 55 T360 58 T480 54 V76 Q400 72 320 75 T160 74 T0 77 Z`, at opacity 0.55 | `signal` 9% into `inkDesk` |
| Sea | `M0 0 H480 V54 Q420 58 360 55 T240 52 T120 56 T0 52 Z` | `signal` 14% into `inkDesk` |
| Deep sea | `M0 0 H480 V34 Q400 38 320 35 T160 33 T0 36 Z` | `signal` 22% into `inkDesk` |
| Waterline | Stroke `M0 52 Q60 56 120 56 T240 52 T360 55 T480 54`, 1 px, not scaled | `signal` 55% into `inkDesk` |
| Glints | Circles (96, 91) r 1.6, (286, 103) r 1.2, (414, 86) r 1.3 in `signal`; (310, 101) r 2 in `cue`. Group opacity 0.85. | as listed |

Mix with `Color.mix(with:by:in: .perceptual)`, the iOS counterpart of the web's OKLCH `color-mix`. Smooth-curve `T` segments reflect the previous control point; port them to `addQuadCurve` with the reflected point.

**Feathering.** A mask so the scene is a horizon, not a box: horizontally clear to opaque from 0% to 18%, opaque to 82%, clear at 100%; vertically clear at the top to opaque at 45%. Draw it with two `LinearGradient` masks intersected (`.mask` inside `.mask`).

**Motion (1.8 s, ease-out).**

| Element | From | To | Timing |
|---|---|---|---|
| Sea, deep sea and waterline (one group) | offset x −6, y +18 | 0, 0 | 0 to 1.8 s |
| Wet sand | opacity 1, offset y +16 | opacity 0.55, offset 0 | 0 to 1.8 s |
| Glints | opacity 0 | 0.85 | starts 0.72 s, lasts 1.08 s |

The end state is the still frame. Reduce Motion shows only the still frame, with the words and no haptic. The optional chime (`low_tide`, off by default) plays only with Sounds on and the ringer on, through an `AVAudioSession` `.ambient` category so it never interrupts other audio.

### 5.5 Every motion in one table

| What moves | Motion | Reduce Motion |
|---|---|---|
| Row lamp on touch | Instant on, 0.12 s fade off | Same |
| Row leaving after swipe | Slide out 0.28 s, fold 0.12 s | Fade 0.12 s, fold instant |
| Row leaving after a verb elsewhere | Fold and fade 0.12 s | Fade 0.12 s |
| Row arriving from SSE | Fade in 0.12 s, then the landing underline | Fade in 0.12 s, underline shown without fading then removed with a 0.12 s fade |
| Change landing | 2 pt `signal` line on the row's bottom edge, opacity 1 to 0 over 0.6 s ease-out. Only for changes from elsewhere (another client, the server, sync), never this phone's own action. | As above |
| Push to a page | System push | System (iOS reduces it) |
| Auto-advance | 5.3 | Crossfade 0.12 s |
| Reply field opening | Fade and rise 8 pt, 0.18 s | Fade 0.12 s |
| Draft for me proof arriving | BK's words stay still; additions fade in 0.18 s | Fade 0.12 s |
| Toast | Rise 8 pt and fade, 0.12 s; out the same way reversed | Fade 0.12 s |
| Undo-send drain line | Linear over the window | Shown as remaining seconds in the toast text instead |
| Live dot (sync, waiting, drafting) | Opacity 1 to 0.4 and back over 1.5 s | Static |
| Compose float hide and show | Fade and 8 pt drop, 0.12 s | Fade 0.12 s |
| Sheets, menus, tab bar minimize | System | System |
| Low tide | 5.4 | Still frame |

VoiceOver hears about SSE arrivals at most once every 30 s, as a polite announcement: `3 new in Messages`.

### 5.6 Hardware keyboard

With a keyboard attached (iPad later, Magic Keyboard on iPhone now), the web keymap applies through `.onKeyPress` and `UIKeyCommand` discoverability titles, so holding ⌘ lists them: `j` `k` move the lamp, `Enter` opens, `e` done here, `Space` tick off or peek, `r` reply, `c` compose, `/` search, `u` undo, `g` then a letter to go to a mode. The keymap parity test on the web is the source; port its table, do not retype it.

## 6. App icon

### 6.1 The mark

The iOS icon is the mxr mark already shipped as `site/public/apple-touch-icon.png`: a cyan diamond outline on deep navy, a pale fader line across its middle and a yellow knob at the centre. It reads as a mixer fader ("mxr" is said "mixer") and as the lamp on the desk. I measured the shipped 180 px icon and scaled it to the 1024 px master below, rounding to whole pixels.

### 6.2 Geometry (1024 × 1024 master, full bleed, the system applies the mask)

| Element | Geometry | Notes |
|---|---|---|
| Background | Square 0,0 to 1024,1024 | Flat, no gradient, no texture |
| Diamond | A square rotated 45°, centred at (512, 512). Outer vertices at (512, 122), (902, 512), (512, 902), (122, 512): outer diagonal 780 px (76.2%). Stroke 54 px measured perpendicular to the edge, drawn inward, so inner vertices sit 76 px inside the outer ones. Miter joins. | Crisp corners, matching mxr's square geometry |
| Fader line | Horizontal, from x 301 to x 723 including its round caps (422 px), centred on y 512, 46 px thick, round caps | |
| Knob | Circle at (512, 512), radius 64 px | Sits on top of the line, no ring |
| Safe area | Everything sits inside the central 780 px, so the iOS squircle mask never clips the diamond's vertices | Check at 1024, 180, 120, 87 and 58 px |

### 6.3 Variants for `Assets.xcassets/AppIcon.appiconset`

One 1024 × 1024 PNG per appearance (`"idiom": "universal"`, `"platform": "ios"`, `"size": "1024x1024"`), with `appearances` set to none, `dark` and `tinted`.

| Variant | Background | Diamond | Fader line | Knob |
|---|---|---|---|---|
| Any (light home screen) | `#071522` (brand ink, DESIGN.md) | `#57d5ff` | `#f4f9fc` | `#ffd166` |
| Dark | Transparent (iOS supplies its dark backdrop) | `#5cd5fc` (Midnight signal) | `#a6b2bf` (Midnight text 2, dimmer at night) | `#f8ca65` (Midnight cue) |
| Tinted | Transparent | Grey `#cccccc` | Grey `#8c8c8c` | Grey `#f2f2f2` (brightest, so the tint lands on the knob) |

The tinted variant is pure neutral grey, so the system's tint replaces the hue and the luminance order (knob, diamond, line) carries the mark.

For the iOS 26 Liquid Glass treatment, also export the four elements as separate layers (background, diamond, line, knob) in SVG for Icon Composer (`AppIcon.icon`). Turn glass on for the diamond, line and knob, keep the background flat. When the project builds with Xcode 26, the `.icon` file is the primary icon and the asset catalog is the fallback.

### 6.4 Alternate icons (optional, Settings › Appearance › App icon)

| Name | Background | Diamond | Line | Knob |
|---|---|---|---|---|
| Midnight (default) | as Any above | | | |
| Paper | `#f8f5f2` | `#aa3a18` | `#28221a` | `#7a5400` |
| Eclipse | `#0a090e` | `#ed9ee5` | `#aaa9b0` | `#f8ca65` |

### 6.5 Launch screen

A plain colour, `LaunchInk` in the asset catalog: `#0d161f` dark, `#f4f9fc` light. No logo. The first real frame comes from the cache, so the launch screen hands straight to content.

## 7. The design gate for the iOS app

A screen is done when, beyond its tests:

1. **Screenshots in every theme.** Midnight, Light, Eclipse and Paper, at 375 pt and 402 pt widths, at the default text size and at AX3, from the sample mailbox. Each is read against section 4's primary, secondary and hidden lists: one title, one filled control, nothing equal-weight that should not be.
2. **Moments performed on a device.** Each swipe stage with its haptic, tick off, auto-advance, the toast and shake to undo, the undo-send countdown, the low tide, pairing from request to approval.
3. **Journeys walked.** Evening clear-down from Now to every mode and back; answer a person with Got it; tick off from the to-do page; read an issue to the end; find a record by asking; sort three new senders.
4. **Accessibility.** VoiceOver reads every row as 4.0 specifies and every swipe is a custom action. Every text tier passes 4.5:1 on desk, lamp and overlay in each theme. Nothing truncates into meaninglessness at AX5.
5. **Lints.** No literal colours, fonts or durations outside `MXDesign`. No `sparkles`, `wand`, `brain` or robot symbols. No em dash or double hyphen in any user-facing string (a unit test scans `Localizable.xcstrings`). No `#000000` or `#ffffff` in any asset or token.

## 8. Unresolved questions

1. **Notifications without a push relay.** I found no APNs sender in the daemon. Without one, notifications come from background app refresh, which iOS runs when it chooses. Do we accept late notifications for v1, or add a push relay to `mxr serve`?
2. **QR pairing.** The web has QR sign-in (`IssueQrTicket`). Scanning a QR on the computer would remove typing the server URL. Does that ticket work for a native client, or only for browsers?
3. **Approving from the CLI.** The waiting screen names Settings › Remote access. Which CLI command approves a pending pairing today? Check `mxr connect` and `mxr serve` help before writing the copy.
4. **Light account ink.** The web's light account chips use `#ffffff`, against the "never pure white" rule. iOS uses `#fdfeff`. Should the web change to match?
5. **SF Symbols or lucide.** This spec uses SF Symbols mapped one-to-one to the web's lucide glyphs. If BK wants the exact web glyphs, lucide can be exported as custom SF Symbols, at the cost of maintaining that set.
6. **Search in the tab bar at 375 pt.** If five tabs plus the search button truncate on the smallest iPhones, Search moves to each root page's toolbar. Builders check this on the simulator first.
7. **Fourth tab choice.** Reading is the default fourth tab per 28. BK's own phone habits may favour Inbox there. The setting allows it; which should ship as default?
