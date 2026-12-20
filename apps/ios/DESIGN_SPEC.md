# mxr for iPhone: design specification

The phone-first layout shipped on 17 December 2026. The 20 December pass covers Inbox, Boxes, sign-in codes, search, reading and replies. The previous TestFlight build used `12972a29d`.

**The phone-first redesign replaced the web-desk port on 17 December 2026.** The first build copied the web night desk onto the phone: five tabs, a More tab, a compose float, flat ink with no cards, and the Recursive font. BK used it and found it no better than Gmail. A Mobbin study of Spark, HEY, Apple Mail, Gmail and Notion Mail set a new direction, and BK approved it: one Inbox home with bundles, a bottom Liquid Glass bar in place of tabs, a Boxes sheet in place of More, a Screener for new senders, cards for grouped content, the system font, and iOS-native colours for Dark and Light. The product meaning did not change: the modes, words, verbs and rules are the same as on the web.

This is the one design source for `apps/ios/`. It takes the night desk's product meaning ([26](../../docs/blueprint/26-web-design-concept.md)), its system ([27](../../docs/blueprint/27-web-design-system.md)), its screens ([28](../../docs/blueprint/28-web-screens.md)) and compose ([36](../../docs/blueprint/36-compose-design.md)) into a native iOS 26 app. Where this file and the web chapters differ, the web chapters win on product meaning (words, verbs, rules), and this file wins on iPhone form (layout, navigation, gestures, sizes, type and colour). Eclipse and Paper colour values come from the shipped generated theme `apps/web/src/styles/themes.generated.css`, not from chapter 27's printed values, which have drifted (chapter 36 says so). Dark and Light use iOS-native palettes (2.1).

## 0. What this spec corrects in the brief

I checked each of these in the code. The spec follows the code.

| Brief said | Code says | Source | What the app does |
|---|---|---|---|
| Pairing shows a 6-character challenge | The challenge is a 64-hex SHA-256 bound to the verifiers and the requested capabilities. The web approval list shows its first 12 characters. A pairing expires after 600 s. | `crates/store/src/remote_authority.rs:356`, `PAIRING_TTL_SECONDS = 600`, `apps/web/src/features/settings/RemoteAccessSection.tsx:431` | The phone shows the first 12 characters as three groups of 4 (`a3f9 0c1e 77b2`), the same prefix the host shows. "Show full code" expands all 64. A countdown shows the 10 minutes. |
| Eclipse is an OLED black theme | Eclipse is a violet-black low-glare theme with a magenta accent. Its room is `#050508`, never `#000000`. | `apps/web/src/styles/themes.ts` | Eclipse uses the shipped values. It is the low-glare late-night choice. Dark is the pure black (`#000000`) choice (2.1). |
| Overdue red follows the 27 rule that only `cue` marks due dates | Overdue shipped in `danger` red (#1296). Due today stays `cue`. | `c922c9aac`, `TodoRow.tsx` | Overdue date and checkbox ring in `danger`, sorted first. Due today in `cue`. |
| Modes named "Notices" and "Records" | The product nouns are Updates and Archive (26, "same words"). | `GetModeGuide`, 26 mental model | The UI says Updates and Archive. This spec uses those words. |
| Light account chips use `#ffffff` ink | `LIGHT_ACCOUNTS` ink is `#ffffff`, which breaks the "never pure white" rule. | `apps/web/src/styles/themes.ts` | iOS account chips use `#fdfeff` ink. The contrast change is under 0.05:1. Unresolved question 4 asks whether to fix the web too. |
| The phone uses tabs and a More sheet (28, Phone) | A tab port felt no better than Gmail (BK, 17 December 2026). `MainShellView` has no `TabView`. One `NavigationStack` opens the grouped Inbox or the date-ordered mailbox, with `ShellBottomBar` at the bottom. | `Sources/MXApp/MainShellView.swift`, Mobbin study of Spark, HEY, Apple Mail, Gmail and Notion Mail | No tab bar and no More. The bottom bar has Search, Boxes and Compose (3.1). Every place opens from the Inbox home or the Boxes sheet (3.2). |

## 1. A phone-first app with the desk's words

### 1.1 What the app is to BK

BK uses Gmail on iOS today. He opens his phone between other things, often one-handed, often at night. He wants to answer the few people who matter, tick off what has a deadline, glance at what services said, read what he chose, and then put the phone down. He needs to know nothing was missed. The phone app keeps the web app's modes, words and verbs. Its form belongs to the phone: one Inbox home that puts people first, bundles for everything else, and one bottom bar, as in Spark and HEY.

The inbox needs to work both for scanning new mail and for finding people who need an answer.

| Task | mxr for iPhone |
|---|---|
| Scan new mail | In **By date**, show sender, subject and preview on separate lines. Reserve space for the time and unread dot. Keep account details next to the avatar. |
| Find people who need a reply | In **By person**, show **Your turn** first. Group To do, Updates, Reading and Archive below it. |
| Read a newsletter at night | Keep the original HTML on a paper background in the dark theme. |
| Reach common actions with one hand | Keep Search, Boxes and Compose at the bottom and let people star mail directly from the list. |
| Finish a list | Show when a mode is clear. |

### 1.2 How the concept translates to touch

| Night desk idea (26) | On iPhone |
|---|---|
| The room, the desk, the lamp: three ink depths | Same three depths. The room is the navigation bar zone, the desk is the list, the lamp is the pressed row, the row you came back to, the cards and the reader page. |
| One lit thing per screen, moved with `j` and `k` | Touch has no cursor. The lamp marks where you are: a row lights on touch-down (no delay) and stays lit when you come back from its page, until you scroll more than 44 pt or act. With a hardware keyboard, `j` `k` move the lamp exactly as on the web. |
| Status bar shows freshness and the reason | No status bar on a phone. Mode pages show sync status below the large title. Inbox by date shows unread mail or sync status below its compact title. The reason (`WhyHereLine`) is on the item's own page, never in the row (28, W2). |
| Keys for everything | Gestures for everything: a two-stage swipe in both directions, a long-press menu with the same verb names, and VoiceOver custom actions with the same names. Key chips are never drawn on touch (27). |
| Dense where you work, generous where you read | Compact ruled rows in lists. The reader uses the reading voice at 17 pt with 26 pt leading and a 16 pt side margin. |
| Delight is earned at the end | Routine actions are instant and nearly silent. Clearing a mode plays the low tide once per mode per day with one soft haptic. |

### 1.3 Principles that decide arguments

1. **Cache first, always.** Every screen renders from the local SQLite cache in its first frame. The network only corrects it. No screen ever shows a spinner over content it already had.
2. **Thumb zone owns action.** Anything you do more than once a day sits in the bottom 40% of the screen, or on a swipe. The top of the screen is for reading.
3. **One filled button per surface.** The Compose circle in the bottom bar, Send, a proof's Apply, the Screener's Let in or an empty state's fill action. Nothing else is filled.
4. **Every change shows at once and can be undone.** Optimistic, with the 60 s server undo (`UNDO_WINDOW_SECS = 60`, `crates/daemon/src/handler/undo_policy.rs`). Anything that reaches another person or cannot be undone goes through a proof sheet first.
5. **Same words as every other mxr client.** Mode names, verbs, reasons and error sentences come from the daemon (`/api/v1/mail/modes/guide`, reason strings). The app does not invent its own.
6. **Floating controls are glass; grouped content is a card; lists are ink.** The navigation bar, sheets, menus and search field are the iOS 26 system controls. Our own floating controls use Liquid Glass: the bottom bar (3.1) and the reader's action pill (4.10). Grouped content sits on `inkLamp` cards with an 18 pt radius: bundles, boxes, the screener, the reading feed and code banners. Lists stay flat ink with hairlines. No gradients, and no shadows on dark themes.

## 2. Tokens

All tokens live in one Swift module, `MXDesign`, as static values read through the environment (`@Environment(\.mxTheme)`). No view uses a literal colour, size, radius or duration. A unit test fails any `Color(red:` or `.font(.system(` outside `MXDesign`, as `check-type-scale.mjs` does on the web.

### 2.1 Colour: two iOS-native themes and two from the web

`MXTheme.swift` holds every value. Dark (`midnight` in code, shown as "Dark") and Light are iOS-native palettes: system black and white surfaces, system greys, and one blue accent. Eclipse and Paper copy `themes.generated.css` at `65b9a52ad` and did not change in the redesign. Swift names drop the CSS hyphens.

| Role | Swift | Dark (`midnight`) | Light | Eclipse | Paper | Used for |
|---|---|---|---|---|---|---|
| Room | `inkRoom` | `#000000` | `#f2f2f7` | `#050508` | `#f0ece7` | Navigation bar zone, offline banner |
| Desk | `inkDesk` | `#000000` | `#ffffff` | `#0a090e` | `#f8f5f2` | List background, the page |
| Lamp | `inkLamp` | `#1c1c1e` | `#f2f2f7` | `#121217` | `#f0ebe4` | Pressed row, returned-to row, cards, reader page, inline reply field |
| Overlay | `inkOverlay` | `#1c1c1e` | `#ffffff` | `#1c1b20` | `#fcfcfb` | Sheets' content, toast, menus we draw, proof sheet |
| Fill | `inkFill` | `#1c1c1e` | `#f2f2f7` | `#19181e` | `#f1ebe1` | Text field fill, segmented track, skeleton bars |
| Scrim | `scrim` | `#000000` at 50% | `#000000` at 20% | `#020203` at 55% | `#28221a` at 18% | Behind custom overlays (system sheets use their own) |
| Text 1 | `text1` | `#f2f2f5` | `#111114` | `#dadade` | `#28221a` | Unread primary lines, titles, body |
| Text 2 | `text2` | `#a1a1aa` | `#5d5d66` | `#aaa9b0` | `#585147` | Read rows, secondary lines, meta |
| Text 3 | `text3` | `#8a8a93` | `#6c6c75` | `#85858e` | `#70695f` | Faint meta, glyphs, eyebrows. Never under 13 pt on `inkOverlay`. |
| Signal | `signal` | `#4d9bff` | `#0a66e8` | `#ed9ee5` | `#aa3a18` | Focus, the one primary action, links, change landing, glyph tiles |
| On signal | `onSignal` | `#001a22` | `#ffffff` | `#200f1f` | `#f8f5f2` | Text and glyphs on a signal fill |
| Signal soft | `signalSoft` | `#10233d` | `#e6f0ff` | `#391a37` | `#fae0d9` | Selected segment, text selection, swipe "done" fill, glyph tile fill |
| Cue | `cue` | `#f5b544` | `#a35f00` | `#f8ca65` | `#7a5400` | Due today, your turn, `new` mark, gaps. Under 3% of a screen. |
| Danger | `danger` | `#ff6961` | `#d70015` | `#fd8a8b` | `#b4242f` | Overdue, failures, destructive verbs. Never filled. |
| OK | `ok` | `#4fd18b` | `#1f8a4c` | `#69d7a1` | `#1f7a4d` | Success states only ("Delivered", "Connected") |
| Star | `star` | `#f5b544` | `#c98500` | `#f8ca65` | `#b07801` | Star glyph |
| Pending | `pending` | `#b5a4ff` | `#5b45c4` | `#baaaf8` | `#5b45c4` | Waiting on someone, queued offline changes |
| Rule soft | `ruleSoft` | `#222226` | `#e9e9ee` | `#1c1c22` | `#e6dfd6` | Hairlines between groups |
| Rule | `rule` | `#2c2c30` | `#dcdce1` | `#29282e` | `#cec7be` | Reader page edge, secondary button border |
| Rule strong | `ruleStrong` | `#3a3a3f` | `#c7c7cc` | `#3f3f46` | `#cec7be` | Thread line, Increase Contrast rules |
| Input border | `inputBorder` | `#5a5a62` | `#aeaeb4` | `#67666e` | `#89837a` | Text field and checkbox outline |
| Selection | `selection` | `#13253d` | `#e6f0ff` | `#221d26` | `#fae0d9` | Multi-select row fill, the reading card you came back to |

Rules carried over:

- **Unread is weight and tier, nothing else.** Unread: primary line semibold in `text1`, secondary in `text1`. Read: regular, both lines `text2`. No dot, no leading bar (27, BK 2026-10-30).
- **Paper uses neutral marks.** Count badges and unread markers use `text1` on `inkDesk` in Paper, because rust reads as an error there (D139).
- **Increase Contrast** (`colorSchemeContrast == .increased`): `MXTheme.increasedContrast()` swaps in a stronger value per theme for `text2`, `text3`, `inkFill`, `rule`, `ruleStrong` and `inputBorder`, and for `signal` in Light and Paper. `ruleSoft` takes the stronger `rule`.
- **Theme choice.** Settings offers the four swatches (Dark, Light, Eclipse, Paper) and "Match system appearance". Match system pairs a dark theme (Dark by default, or Eclipse) with a light one (Light by default, or Paper). The app sets `preferredColorScheme` from the active theme so that system sheets, keyboards and menus match.

### 2.2 Account slots

Eight slots, one per connected account, shown only while a view mixes accounts. Dark themes (Dark, Eclipse) use the light fill with dark ink. Light themes (Light, Paper) use the deep fill with light ink. Every pair is 4.5:1 or better (`themes.test.ts`).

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

When Inbox combines accounts, the account tag sits on the lower corner of the sender avatar. Other lists use an 18 pt chip. The daemon assigns each account a colour slot (chapter 33).

### 2.3 Type: the system font for every role

Every role uses the system font, SF Pro. The app bundles no font: Recursive is gone from `Resources` and from `UIAppFonts` in `project.yml`. One factory, `MXFontFactory` in `MXFont.swift`, builds every font, and views ask for a role with `.mxFont(_:)`:

1. Each role has a size, a line height, a cap and a weight on a 100 to 900 scale. The factory maps the weight to a `UIFont.Weight` (under 470 regular, under 560 medium, under 660 semibold, under 760 bold, under 860 heavy) and calls `UIFont.systemFont(ofSize:weight:)`.
2. A view can ask for mono (`mono: true`). Then the factory uses `UIFont.monospacedSystemFont` (SF Mono). One-time codes, the pairing code and the onboarding wordmark use it.
3. Meta and Eyebrow get tabular figures (`kMonospacedNumbersSelector`).
4. The size scales with `UIFontMetrics(forTextStyle:)` for the role's text style and stops at the role's cap. Line spacing fills the gap up to the role's line height.
5. The font rebuilds when `\.dynamicTypeSize` or `\.legibilityWeight` changes. With Bold Text on, the weight goes up by 100, up to 800.

| Role | Swift | Web role | iOS size / leading | Scales like | Cap at AX5 | Weight | Used for |
|---|---|---|---|---|---|---|---|
| Large title | `.largeTitle` | Display | 34 / 41 | `.largeTitle` | 56 | 700, bold | Root page titles (Inbox, People, To do, ...) at the top of the page content |
| Display | `.display` | Display | 28 / 34 | `.title1` | 48 | 650, semibold | Reader subject, a person's name on their page, avatar initials at 48 pt and up |
| Title | `.title` | Title | 20 / 25 | `.title3` | 36 | 600, semibold | Sheet titles, inline navigation titles, empty-state headings, section headings on the Inbox home and in Boxes, reading card titles, the screener's sender name |
| Heading | `.heading` | Heading | 17 / 22 | `.headline` | 32 | 600, semibold | Section headings in pages, sender name in a message header, one-time codes (mono) |
| Body | `.body` | Body | 17 / 22 | `.callout` | 30 | 420, regular | Row primary and secondary lines, list items, menu items |
| Body strong | `.bodyStrong` | Body unread | 17 / 22 | `.callout` | 30 | 600, semibold | Unread primary line, bundle and box names |
| Control | `.control` | Body | 15 / 20 | `.subheadline` | 28 | 520, medium | Buttons, segmented labels, chips |
| Reading | `.reading` | Reading | 17 / 26 | `.body` | 34 | 400, regular | Email text, newsletters, model-written prose, compose editor |
| Meta | `.meta` | Meta | 13 / 18 | `.footnote` | 24 | 400, regular, tabular | Times, counts, addresses, freshness, reasons' labels, amounts, labels in the reader's action pill |
| Eyebrow | `.eyebrow` | Eyebrow | 13 / 18 | `.caption1` | 20 | 600, semibold, uppercase, tracking 0.02 em, tabular | Section labels in lists (`YOUR TURN`) |

Rules:

- One Large title or Display per screen. Never two of them.
- Section headings use Title on the Inbox home and in the Boxes sheet, where they head cards. They use Eyebrow in lists such as People and To do.
- A secondary line is Body in `text2`, not a smaller size. Size means hierarchy; colour means importance.
- Meta is never more contrasty than the Body it describes.
- System chrome (system alerts, menus, the keyboard) uses the system font as well. `MXNavigationBarStyle` sets the Large title and Title role fonts on navigation titles through `UINavigationBarAppearance`, so they match the roles.
- Reading size offset: Settings › Reading has "Reader text size" (−2 to +4 pt), applied on top of Dynamic Type for `.reading` only.

### 2.4 Shape, hit targets and depth

| Token | Value | Use |
|---|---|---|
| `MXRadius.none` | 0 | Rows, lists, the reader page, the toast, the offline banner, label squares |
| `MXRadius.control` | 10 pt | Text fields, segmented controls, filter chips, recipient chips, account marks, a quiet button's pressed fill |
| `MXRadius.card` | 18 pt | Cards for grouped content: the bundles card, code banners and the screener banner on the Inbox home, box tiles and lists in the Boxes sheet, the screener's sender card, reading feed cards |
| Capsule | full | Primary and secondary buttons (48 pt high), the bottom bar's search field, the reader's action pill. Views draw these with `Capsule()`, so there is no radius token. |
| Circle | full | Avatars, the unread count badge, the live dot, the Boxes and Compose buttons in the bottom bar |
| System | system | Sheets, menus, the search field and alerts keep their iOS 26 shapes and concentric corners. We never re-round them. |
| `hit.min` | 44 × 44 pt | Every tappable thing. A 16 pt glyph gets an invisible 44 pt frame. |
| `hit.gap` | 8 pt | Minimum space between two adjacent tappable controls |
| `hairline` | 1 px (`1 / displayScale`) | `ruleSoft` between groups. Never between rows: rows are separated by space and the lamp. |
| `edge.reader` | 1 px `rule` | The top edge of the reader page under the navigation bar, and above the bottom toolbar |
| Depth on dark themes | ink lightness only | Room, desk, lamp, overlay. No shadows. |
| Depth on light themes | `theme.overlayShadow`: y 12, radius 16. Light `#000000` at 12%, Paper `#10263b` at 28% | The toast only (`mxOverlayShadow()`) |
| Glass | `glassEffect(.regular.interactive())` | Our floating controls only: the bottom bar (3.1) and the reader's action pill (4.10). The Compose circle adds a `signal` tint. Glass brings its own system depth, so it takes no shadow. |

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

The web uses lucide. On iOS the icon library is SF Symbols, because it scales with Dynamic Type, matches the system weight and has accessibility labels. One table, `MXGlyph`, maps every product meaning to one symbol, so a mode's glyph is the same in the Inbox bundles, the Boxes sheet, mode marks, swipe backgrounds and toasts. Weight `.regular`, size 16 pt in rows, 14 pt in meta, 20 pt in toolbars.

| Meaning | Web (lucide) | SF Symbol |
|---|---|---|
| People (Messages mode) | `MessagesSquare` | `bubble.left.and.bubble.right` |
| To do | `ListChecks` | `checklist` |
| Updates | `Bell` | `bell` |
| Reading | `Newspaper` | `newspaper` |
| Archive | `Archive` | `archivebox` |
| Inbox | `Inbox` | `tray` |
| Arrivals | n/a | `arrow.down.to.line` |
| Boxes | n/a | `square.grid.2x2` |
| Screener | n/a | `person.crop.circle.badge.questionmark` |
| Compose | `PenLine` | `square.and.pencil` |
| Draft for me | `PenLine` | `pencil.line` |
| Summarize | `TextQuote` | `text.quote` |
| Done here | `Check` | `checkmark` |
| Snooze, later | `Clock` | `clock` |
| Let go | n/a | `hand.wave` |
| Trackers blocked | `Shield` | `shield` |

No icon stands for AI: never `sparkles`, `wand.and.stars`, `brain` or a robot (D141). A unit test greps the bundle for those symbol names. An icon is never shown without a label, except the Boxes and Compose buttons in the bottom bar and the navigation bar's buttons. Each of those has an accessibility label naming the verb.

## 3. Shell and navigation

### 3.1 One stack and a bottom bar replace the tabs

`MainShellView` has no `TabView`. One `NavigationStack` opens the grouped Inbox (`InboxHomeView`, 4.2) by default. With **By date** selected or mail modes off, it opens `MailboxListView` for Inbox. Other pages use `AppRoute` on the same stack.

```
┌───────────────────────────────────────────────┐
│ ( ⌕ Search                    )  ( ▦ )  ( ✎ ) │   ShellBottomBar, Liquid Glass
└───────────────────────────────────────────────┘
  Search capsule                   Boxes  Compose
```

- **Search**: a glass capsule, 52 pt high, that fills the space left of the circles. It shows the search glyph and "Search" in `text2`. Tap opens the search sheet (4.12).
- **Boxes** (`square.grid.2x2`): a 52 pt glass circle next to Compose, for one-handed reach (#1338). Tap opens the Boxes sheet (3.2).
- **Compose**: a 52 pt glass circle tinted `signal`, with `square.and.pencil` in `onSignal`. Tap opens New message (4.11) with a selection haptic. Long press opens a menu: New message, and "Resume: <subject>" for the latest draft. It shows only when the server granted Send.
- The bar is `ShellBottomBar` in a `GlassEffectContainer`, 16 pt in from each side, placed with `safeAreaInset(edge: .bottom)`. An opaque background keeps scrolling text clear of the controls.
- **Where the bar shows.** On the Inbox home and on list pages: People, To do, Reading, Updates, Archive, Arrivals and every mailbox (`AppRoute.showsShellBar`). It hides on detail pages: a thread, a person, a to-do, a reading issue, a record, Settings, Accounts, Search and the Screener. It also hides while a mailbox is in multi-select. It slides in from the bottom and fades, in `motion.fast`.
- **Opening a place.** A place picked in the Boxes sheet closes the sheet and replaces the stack with that one page, so Back always returns to the Inbox home.
- **Deep links.** `mxr://now` and `mxr://inbox` close any sheet and pop to the Inbox home. `mxr://messages`, `mxr://todos` (or `mxr://todo`) and `mxr://reading` push People, To do and Reading. `mxr://search` opens the search sheet. `mxr://compose` and `mailto:` links open New message. `mxr://thread/<id>` opens that thread.

### 3.2 The Boxes sheet holds every other place

**Boxes** opens a system sheet with a drag indicator, **Edit** and **Done**. It opens at half height and expands to full height. At accessibility text sizes it opens at full height with one column.

```
Edit               Boxes                   Done
┌──────────────────┐ ┌──────────────────┐
│ [bubble]       4 │ │ [checklist]    3 │   smart boxes: glyph tile, count
│ People           │ │ To do            │
└──────────────────┘ └──────────────────┘
┌──────────────────┐ ┌──────────────────┐
│ [bell]         9 │ │ [newspaper]    8 │
│ Updates          │ │ Reading          │
└──────────────────┘ └──────────────────┘
┌──────────────────┐ ┌──────────────────┐
│ [doc.text]       │ │ [arrow.down]  23 │
│ Archive          │ │ Arrivals         │
└──────────────────┘ └──────────────────┘
┌─────────────────────────────────────────┐
│ ask        Ask                         › │
└─────────────────────────────────────────┘
Mailboxes                                      (Title)
┌─────────────────────────────────────────┐
│ tray       Inbox                    49 › │
│ star       Starred                     › │
│ clock      Snoozed                   5 › │
│ arrowshape Reply later                 › │
│ doc        Drafts                    2 › │
│ paperplane Sent                        › │
│ tray.full  All mail                    › │
│ block      Spam                        › │
│ trash      Trash                       › │
│ subs       Subscriptions               › │
└─────────────────────────────────────────┘
Categories                                      one card, when the account has categories
More                                            Owed, Focus, Promises, Deliveries, Activity, Analytics
Labels                                          one card, 6 pt colour square before each name
Saved searches                                  one card
You
┌─────────────────────────────────────────┐
│ person.2   Accounts                  2 › │
│ tune       Rules                       › │
│ gearshape  Settings                    › │
└─────────────────────────────────────────┘
```

- **Edit** in Boxes and **Inbox and Boxes** in Settings or the main Inbox menu open the same layout settings. The top six rows become tiles. The seventh becomes the first mailbox row. Putting Inbox first keeps Arrivals available in that row. Tapping Inbox when it is already the root clears the stack.
- With **Show mail modes** off, the mailbox list starts with Inbox and the mode tiles disappear. The reader hides the mode explanation and Move action. The device retains both the previous order and the opening view for when the user enables modes again.
- The smart boxes use two columns, or one at accessibility sizes. The sheet uses `inkDesk` so each `inkLamp` card stands out. The 36 pt icons match the Inbox bundles. People counts replies owed, To do counts items due now, Updates counts unseen items, Reading counts tonight's issues and Arrivals counts new mail since the last visit. Archive has no count.
- **Ask.** One row under the tiles opens Ask.
- **Mailboxes.** One card of 50 pt rows: Inbox (unread count), Starred, Snoozed (count), Reply later, Drafts (count), Sent, All mail, Spam, Trash, Subscriptions. Sent, Spam and Trash show only when the Inbox sidebar has those system labels (`BoxesSheet.mailboxEntries`). Each row has its glyph in `signal`, the name in Body, the count in Meta and a chevron.
- **Categories.** The categories from the Inbox mailbox's sidebar, with unread counts. Hidden when there are none.
- **More.** Owed, Focus, Promises, Deliveries, Activity and Analytics.
- **Labels.** The labels from the Inbox mailbox's sidebar, with unread counts. Hidden when there are none.
- **Saved searches.** Each one closes the sheet, opens the search sheet and runs the saved query. Hidden when there are none.
- **You.** Accounts (with the number of accounts), Rules and Settings.
- In sample mode, a primary **Connect your server** button ends the sheet.

### 3.3 Root page header

Every root page uses one header: the system navigation bar for its buttons, and `MXRootPageHeader` at the top of the page content for the title.

```
┌───────────────────────────────────────────────┐
│ [W ▾]                                   [⋯]   │  bar: account pill leading, page menu trailing
│ Inbox                                ● 4m ago │  Long sync messages wrap below the title
└───────────────────────────────────────────────┘
```

- **Account pill (leading).** On the Inbox home, People, To do and Reading. The active account's mark (2.2) and a chevron. With "All accounts" it shows the marks of up to three accounts. Tap opens a menu: All accounts, each account by name and address, then "Manage accounts". The choice filters every page at once and persists.
- The sync button shows when mail last arrived. It sits beside the title when space permits. Pages with a summary use a second line. The state comes from `/api/v1/mail/freshness` and the live connection (3.6).
  - Live: `● 4m ago`, the dot in `signal`. "4m ago" is when mail last arrived (D119).
  - Syncing: the dot pulses at `motion.pulse`, text `Syncing`.
  - Changes waiting: `● 4m ago · 3 changes waiting` with the dot in `pending`.
  - Offline: `○ Offline · showing 21:04`, the hollow dot in `text3`.
  - Failing: `● Sync failed · Retry`, the dot and "Sync failed" in `danger`, "Retry" in `signal` as a button.
  Tap the sync button on any root page to open the Freshness sheet: the server, the number of waiting changes, each account's sync state, and **Sync now**.
- **Page menu (trailing ⋯).** The page's few page-level verbs (filters, "Let go of all", Export). Nothing that belongs on a row.
- The purpose line from `GetModeGuide` appears as the first line of each mode's empty state and in its ⋯ menu as "About this page". There is no room for it under the title on a phone (27 hides it under 640 px).

### 3.4 Compose lives in the bottom bar

There is no compose float. Compose is the bar's trailing circle (3.1).

- It shows wherever the bar shows: the Inbox home and every list page. It is not on detail pages. There, the reader's Reply (4.10) and the inline reply start a message.
- Tap opens the New message sheet (4.11). Long press opens a menu: New message, and "Resume: <subject>" for the latest unsent draft.
- It is the shell's one filled control (1.3, principle 3).

### 3.5 Undo toast

One toast at a time, `MXUndoToast`, attached to `MainShellView` over the one navigation stack, so it survives pushes and pops.

```
┌───────────────────────────────────────────────┐
│ ✓  Done here: RustConf invite          Undo   │   inkOverlay, square, 48 pt
└───────────────────────────────────────────────┘
          (above the bottom bar when the bar shows)
```

- Full width minus the 16 pt gutters, square, `inkOverlay`, one line of Body in `text1`, the mode glyph or verb glyph leading in `text2`, **Undo** trailing in `signal` Control weight. It sits above the bottom bar while the bar shows, and lower on pages without the bar (`bottomPadding` 76 or 64 pt in `MainShellView`).
- Visible 8 s when it offers Undo, 5 s otherwise. A swipe down dismisses it. A new toast replaces the old one with a 0.12 s crossfade, never stacking.
- Wording comes from the daemon's verb feedback where it exists. It names what happened and, after auto-advance, where you are: `Done here: RustConf invite. Next: Wendy Data`.
- Undo calls the server undo within its 60 s window. After 8 s the toast goes, but the action stays undoable until 60 s through **shake to undo** and the three-finger swipe: every undoable change registers with the scene's `UndoManager` with the verb as its action name ("Undo Done here").
- VoiceOver posts the toast text as an announcement and adds the "Undo" custom action to the focused element for the toast's lifetime.

### 3.6 Data, sync and offline

These rules shape every screen, so they sit here rather than in each screen.

- **Transport.** HTTPS to the server URL. Every request sends the access credential as the bearer token. The mail API is under `/api/v1/mail/...`. Changes stream over SSE from `/api/v1/events/stream`, and `/api/v1/changes` catches up from a cursor after a gap. Before writing a client call, check the handler (AGENTS.md, "Source of truth"); this spec names routes to orient the builder, not to define them.
- **Cache.** A local SQLite store (`MxrCacheStore`, on the system SQLite3 library) keyed by server and workspace (`cacheNamespace`). It keeps a snapshot of what each screen shows: the Inbox home's data, people, to-dos, updates digest, reading edition, records and mailbox pages. A thread and its bodies are cached when BK opens it. After each refresh on a network that is not expensive or constrained (Wi-Fi, in practice), the app fetches up to 50 threads into the cache, taken in order from the Inbox home, People and To do (`AppStore+Prefetch.swift`). It skips a thread whose cached copy is newer than its row. Cold start reads the cache before the first frame.
- **Offline.** Reading, searching the cache (Exact only) and drafting work offline. Done, Archive and to-do changes work offline and queue in an outbox with idempotency keys. Rows act at once and the freshness line counts the waiting changes. Drafts started offline stay on the phone and fill recipients from the cached thread (including `Reply-To` metadata and cached per-account addresses). Sending requires the server. Tapping Send offline keeps the draft on the phone (`ComposeError.notOnServer`). A queued change that the server rejects later comes back as a toast with the reason and the row returns to its place.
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

- **Lead (40 pt column).** Avatar (people, mailboxes, Updates sources), checkbox (To do) or amount (Archive, 88 pt wide, right-aligned meta). Reading uses feed cards instead of rows (4.6).
- **Primary line.** Body. Unread: Body strong, `text1`. Read: Body, `text2`. One line, tail-truncated.
- **Secondary line.** Body, `text2` (`text1` when unread). One line, tail-truncated at a word boundary.
- **Trail.** Marks in `text3` at 14 pt: attachment, star, one glyph per other mode the item is in. Then the account mark while accounts are mixed. Then the compact time in Meta (`2h`, `Mon`, `3 Sep`). Overdue and due-today dates replace the time and take `danger` or `cue`.
- **`new` mark.** Meta in `cue` after the name, for an unscreened sender.
- **Message count.** For conversations, Meta `text3` after the sender: `Pat, Ann  3`.
- **Draft.** A person or thread with an unsent reply shows `Draft:` in `signal` Meta at the start of the secondary line.
- **Lamp.** `inkLamp` background on touch-down, with no delay and no system grey. It stays on the row you return to (1.2). Same height lit or not.
- **Leaving.** After a swipe commit the row slides out in the swipe direction (`motion.slow`), then its height folds (`motion.fast`). After a tap verb elsewhere, it folds in place (`motion.fast`).
- **Long press.** A context menu with the row's verbs in the same names as the swipe and the reader's action pill, and a preview of the item (the latest message, a to-do's detail, an update's line).
- **VoiceOver.** One element per row, label composed as name, state, subject, secondary, time, reason badge: `Pat Colleague. Unread. RustConf 2026 invite. Confirm by Friday. 2 hours ago. Your turn.` Every swipe and menu verb is a custom action.

**`MXSection`.** An eyebrow (`YOUR TURN`, `DUE`), optionally with `· 9 more` in `text3`, and a chevron when it folds. No boxes. A folded section is one 44 pt row: eyebrow, count, chevron.

**Why here.** The mode icon and reason follow the message. Status and details appear when available. Tap **Move** to move the email. Hold it for **Move sender**. VoiceOver also offers **Move sender** as a custom action. Both actions open the Move sheet.

```
Move this email
──────────────────────────────────
 bubble   Messages         people you write with
 checklist To do           it asks you to do something
 bell     Updates          a service telling you something
 newspaper Reading         something you chose to read
 archivebox Archive        a receipt or record to keep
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
│                 ◇ mxr                         │  Mail mark and wordmark
│  Your mail, from your own server.             │  Body text2
│                                               │
│  [ Use an access key │ Pair this phone ]      │  Pairing selected below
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
│  Try with sample mail                       › │  Opens the sample inbox
└───────────────────────────────────────────────┘
```

**Pair this phone.** Select the pairing option above the server address.

1. Request access calls the gateway's `POST /api/v1/remote/pairings` with `StartPairing` (name, capabilities, mail and cleanup verifiers made on device and kept in the Keychain).
2. The waiting screen:

```
  Approve this phone on your computer
  Open mxr on your computer, go to Settings › Remote
  access, and check that the code matches.

        a3f9  0c1e  77b2                (Display, SF Mono)
        Show full code                  (quiet; expands 16 groups of 4)

  Read · Send · Sort · Models           (meta, the requested capabilities)
  Expires in 9:41                       (meta, counts down; cue under 1:00)

  ● Waiting for approval                (meta, pulsing dot)
  Cancel                                (quiet, danger text; runs AbandonPairing)
```

3. The phone retries `ClaimPairing` every 3 s, backing off to 10 s, until it succeeds, is rejected or expires. Check the gateway handler for the exact poll and claim contract before building.
4. Approved: a `.success` haptic, the code row turns `ok` with "Approved", then 0.6 s later the first sync screen.
5. Rejected: `The computer turned this request down.` and **Try again**. Expired: `This request expired after 10 minutes.` and **Request again** (a fresh challenge).

**Use an access key** opens first. Enter the HTTPS server address. Run `mxr serve key create` on the server, then tap **Paste** in the key field. The key must contain a client ID, a colon and 64 hexadecimal characters. The keyboard moves from the server field to the key. **Connect** becomes available when the server field has text and the key has the right format.

**Try with sample mail** opens a bundled inbox without a server. A **Sample mail** label appears in the Inbox navigation bar. Other pages keep the sample mail notice. Use this mailbox for screenshots.

**Local (debug builds only).** A third segment, **This Mac**, fills `http://127.0.0.1:<port>` and runs the `/api/v1/auth/local-token` handshake for the simulator.

**Errors, one fix each.**

| What happened | Words | Action |
|---|---|---|
| URL does not answer | `No mxr server answered at mxr.example.com.` | Check the address |
| TLS fails | `The server's certificate is not trusted.` | Details (issuer, expiry) |
| Wrong key | `The server did not accept this key.` | Paste again |
| Older server | `This server runs mxr 0.x. The app needs 0.y or later.` | Copy update command |
| Missing capability later | Verb not drawn; Settings › Server says what is missing | Ask for more access |

**First sync.** After connect, the Inbox home appears at once. Until the People data arrives, it shows an 8-row skeleton in its own shape. The other pages fill in the background.

### 4.2 The Inbox home

**Purpose.** The front page and the root of the stack. People come first: who is waiting on BK, then the bundles that hold everything else. The eye lands on the first person whose turn it is. The Inbox home replaced Now.

```
┌───────────────────────────────────────────────┐
│ [W ▾]                                   [⋯]   │
│ Inbox                                ● 4m ago │
│ ┌─────────────────────────────────────────┐   │
│ │ shield GitHub                482 913  ⧉ │   │ Tap anywhere to copy
│ │        Sign-in code · 8m left           │   │
│ └─────────────────────────────────────────┘   │
│ ┌─────────────────────────────────────────┐   │
│ │ (U)(V)(W) 3 new senders               › │   │
│ │           Uma Designer, Vic Studio      │   │
│ └─────────────────────────────────────────┘   │
│ Your turn   4                                 │
│ (P) Pat Colleague                        2h   │ person rows, shared with People
│     "I asked my manager and they'll cover…"   │
│ (W) Wendy Data                           1d   │
│     API design discussion                     │
│ Bundles                                       │
│ ┌─────────────────────────────────────────┐   │
│ │ [bell]  Updates                     9 › │   │ glyph tile, name, count
│ │         GitHub, Linear, Bank            │   │ summary, Meta
│ │ [news]  Reading                     8 › │   │
│ │         The Changelog, This Week in Rust│   │
│ │ [box]   Archive                     2 › │   │
│ │         Hosting Co · Receipt            │   │
│ │ [check] To do                       3 › │   │
│ │         Pay invoice 2847                │   │
│ └─────────────────────────────────────────┘   │
│ Pinned                                        │
│ (M) Maya Ortiz                           1w   │
│ Recent                         See everyone   │
│ (I) Iris Chen                            3w   │
├───────────────────────────────────────────────┤
│ ( ⌕ Search                    )  ( ▦ )  ( ✎ ) │
└───────────────────────────────────────────────┘
```

- **Data.** No route of its own. It reads the store's People, Updates, Reading, Records, To do and Arrivals data and the fresh codes.
- The header shows **Inbox** and the sync time. The reply count sits beside **Your turn**. When the title scrolls away, the navigation bar shows Inbox or the sample mail label.
- A single card groups current, unexpired sign-in codes. Each row shows the sender, time left, grouped digits and a copy icon. A ring around the shield shows the remaining time. At large text sizes, the digits move below the sender. Tap the row to copy the code without spaces. The phone shows **Copied** for two seconds. The clipboard item stays on the device and expires after three minutes or when the code expires, whichever comes first.
- The new sender card shows one entry per address, up to three avatars and the first two names. Tap the card to open the Screener. The **Screen** label appears for a single sender when the device can triage mail. At accessibility sizes the card uses one avatar and a chevron.
- **Your turn.** Person rows (`MessagesPersonRow`, shared with People), with the same swipes, long-press menu and tap. With nobody waiting, a Title `You're all caught up.` and a Body line `No one is waiting on a reply from you.`
- The bundles share one card. Each row shows a 36 pt icon, name, summary and chevron. A badge shows a nonzero count. At accessibility sizes the summary has up to three lines and the count moves underneath.
  - Updates: the first three source names. The count is unseen lines. Opens Updates.
  - Reading: the first three sources in tonight's edition, or `Nothing new to read`. The count is tonight's issues. Opens Reading.
  - Archive: the latest record's issuer and title. The count is records coming up.
  - To do: the first to-do due now, or the daemon's headline. The count is to-dos due now. Opens To do.
- **Pinned.** Pinned person rows.
- **Recent.** The first 6 recent people. **See everyone** opens People. With no pinned or recent people, a `See everyone you write with` link opens People.
- **Page menu (⋯).** Sync now, Screen new senders (while any wait), Arrivals, Sync status, About this page. About says: "People who wrote to you sit at the top, one row per person. Updates, Reading, Archive and To do wait in their own bundles, so they never push a person down."
- **Primary.** The first person whose turn it is. **Secondary.** The screener banner, the bundles, pinned and recent people. **Hidden.** Reasons (on each item's page), everyone else (People), arrivals (⋯ › Arrivals, or the Arrivals box).
- **Loading.** Until the People data arrives, an 8-row skeleton.
- **Pull to refresh.** Requests a server sync. The subtitle shows `Syncing`. No spinner over the list.

### 4.3 People, the Screener and the person page

**Purpose.** People you write with, one row per person (D112). Reply, acknowledge or mark done here. The page is titled People. The mode behind it is still Messages, as on the web and in the daemon.

```
┌───────────────────────────────────────────────┐
│ ‹ [W ▾]                                 [⋯]   │
│ People                                        │
│ ● 4m ago · 12 people · 4 your turn            │
├───────────────────────────────────────────────┤
│ [Needs attention ▾] [Unread] [Past your pace] │ filter row, scrolls sideways
│                                               │
│ NEW SENDERS · 3                            ›  │ one row; opens the Screener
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

- **Opening it.** From the People box, from **See everyone** on the Inbox home, or with `mxr://messages`.
- **Data.** `/api/v1/mail/people`, `/people/page`, `/people/ack`.
- **Filters (D162, 36).** A menu (Needs attention, Your turn, Waiting on them, Everyone) and two toggles (Unread, Past your pace), drawn as chips with `signalSoft` when on. A second meta line appears only when a filter is on: `2 shown · 12 need attention · Clear filters`. The header count never changes with a filter.
- **Row.** `MessagesPersonRow`, the same row the Inbox home uses. Avatar, name (with message count for groups), secondary line is the latest message's first line in quotes or the topic, time. Past your pace puts the time in `cue`.
- **New senders.** Unscreened senders are not mixed into Your turn. They wait behind one `NEW SENDERS · 3` row, the eyebrow in `cue`, shown while no filter is on. Tapping it opens the Screener. The Inbox home's screener banner and the ⋯ menus on both pages open it too.

**The Screener** (pushed, `ScreenerView`). It replaced the screening sheet. It shows one sender at a time, as a card. The inline title is `1 of 3`, then `Screener` when the queue is done.

```
┌───────────────────────────────────────────────┐
│ ‹                  1 of 3                     │
├───────────────────────────────────────────────┤
│ ┌─────────────────────────────────────────┐   │
│ │ (U)  Uma Designer                       │   │ 56 pt avatar, Title
│ │      uma@studio.example                 │   │ Meta
│ │ Portfolio review request                │   │ Body strong
│ │ Hi BK, I saw your talk at RustConf and  │   │ Body text2, up to 5 lines
│ │ wondered whether you'd be open to…      │   │
│ │ First email from this address.          │   │ Meta text3, the reason
│ └─────────────────────────────────────────┘   │ card on inkLamp
│ Do you want mail from Uma Designer?           │ Body strong
│ ( ⊘ Screen out )      ( ✓ Let in )            │ secondary in danger, primary
│ Or send future mail to                        │ Meta
│ [Updates] [Reading] [Archive]                 │ chips with glyphs
└───────────────────────────────────────────────┘
```

- **The queue.** The daemon's not-sure arrivals, one per sender address. The card loads the email's snippet from its thread.
- **Let in** moves the email to Messages with a sender rule, so the sender's future mail goes to People too.
- **Updates, Reading, Archive** do the same for that mode. The chip for the daemon's current guess shows as on.
- **Screen out** opens a proof sheet first: `Screen out Uma Designer`, then `Future mail from uma@studio.example skips your Inbox and every box. This email leaves the Screener.` Apply blocks the sender.
- Each choice plays a selection haptic and moves to the next sender with the auto-advance motion (5.3), or a fade with Reduce Motion. A move shows a toast, with Undo when the server returns a correction to undo.
- **End.** After the last sender: `Everyone is screened.` and `N let in. M sent elsewhere or screened out.`, with the small low tide and **Back to Inbox**. With an empty queue: `No one is waiting to get in.` and `New senders wait here before they reach your Inbox.`
- Without the Triage capability, the page shows `Screening senders needs the Triage permission on this device.` in place of the choices.

**The person page** (pushed):

```
┌───────────────────────────────────────────────┐
│ ‹ People                                [⋯]   │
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
│ bubble Pat asked you to confirm…         Move │
│ ┌─────────────────────────────────────────┐   │
│ │ Reply to Pat…                           │   │ inkLamp, the inline reply
│ └─────────────────────────────────────────┘   │
│ [ Got it ]                                    │ quiet chip
├───────────────────────────────────────────────┤
│ ✓ Done here   ⏲ Reply later   ☑ To do    ⋯   │ bottom toolbar
└───────────────────────────────────────────────┘
```

- Opens at the start of the latest message, in full. Earlier messages fold to one line each (sender, time, first words) and expand on tap. The bottom bar hides on this page; the bottom toolbar takes its place.
- A single topic shows its full subject. When several topics are open, tap the subject to switch between them.
- **Got it** appears below an empty reply. Tap to review the acknowledgement, then send, edit or cancel it. Typing a reply hides the suggestion.
- **After sending or done here.** The topic folds, the next topic opens, and the toast names both. When the person has nothing left, the page auto-advances to the next person with your turn (5.3), or returns to the list if Settings › Triage › After an action says so.
- **Leaving with a draft.** The reply saves silently. The row shows `Draft:` and reopening resumes it.

### 4.4 To do

**Purpose.** Things email asked BK to do, by when to act. Glance and tick off without opening.

```
┌───────────────────────────────────────────────┐
│ ‹ [W ▾]                                 [⋯]   │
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
│ ‹                                       [⋯]   │
│ Updates                                       │
│ ● 16:30 digest · 9 updates from 6 sources     │
├───────────────────────────────────────────────┤
│ ┌─────────────────────────────────────────┐   │
│ │ shield GitHub                482 913  ⧉ │   │ Tap anywhere to copy
│ │        Sign-in code · 8m left           │   │
│ └─────────────────────────────────────────┘   │
│ ON THE WAY                                    │
│ ▣  Parcel from Kestrel Books   Out for delivery│ ok when delivered
│    Arrives today · DPD 1Z4…                   │
│ NEEDS A LOOK · 2                              │
│ (G) GitHub     Build #489 failed at integration│ the source's avatar leads
│ (B) Bank       Card payment of £412 declined  │
│ CHANGED · 3                                   │
│ (L) Linear     3 issues assigned to you       │
│ …                                             │
│ ROUTINE · 4 sources                        ›  │ folded
│ ─────────────────────────────────────────     │
│ [ Let go of this digest ]                     │ secondary, opens proof
└───────────────────────────────────────────────┘
```

- **Data.** `/api/v1/mail/updates`, `/updates/sources`, `/updates/let-go`, `/codes`. Parcel lines come from the deliveries data the daemon already joins into the digest (one status row per delivery, v0.6.66).
- Updates uses the same sign-in card, expiry and clipboard rules as Inbox (4.2).
- **Rows.** One digest line per source. The row leads with the source's avatar (its initials, `MXAvatar`), then the source name in Body strong (unseen) or Body (seen), the update's line, time in the trail. Tap expands the update's body inline under the line in the reading voice (the web's `Space` peek), with `Open email` and the absolute arrival time. A second tap folds it.
- **Source tuning.** Long press, or the trailing long swipe, opens **Tune GitHub**: Show as (Needs a look, Changed, Routine, Hide), Notify (Never by default, or Codes only), and Move sender to Messages or Reading. Changes apply to future mail and show in What you taught.
- **Let go.** The whole digest goes through `MXProofSheet` listing every email by source. A single source's swipe lets go of that source's lines at once, with Undo.
- **Primary.** The first Needs a look line. **Hidden.** Routine (folded, BK's choice 2026-10-14), each body (tap), tuning (long press).
- **Empty.** `The 16:30 digest is let go.` / `Next digest at 08:30.` Low tide on letting go of the current digest.

### 4.6 Reading and the reader

**Purpose.** Newsletters BK chose, as tonight's edition. An edition you read, not a list you process.

```
┌───────────────────────────────────────────────┐
│ ‹ [W ▾]                                 [⋯]   │
│ Reading                                       │
│ ● 4m ago · Tonight's edition · 8 issues       │
├───────────────────────────────────────────────┤
│ [ Tonight │ Later · 5 ]                       │ segmented
│ ┌─────────────────────────────────────────┐   │
│ │ (C) The Changelog                  Mon  │   │ avatar, source, time
│ │ The state of Rust in 2026, and why      │   │ Title
│ │ async finally feels finished            │   │
│ │ A long look at what changed in the      │   │ standfirst, up to 3 lines
│ │ compiler and the ecosystem this year…   │   │
│ │ newspaper 9 min · changelog.com         │   │ Meta text3
│ └─────────────────────────────────────────┘   │
│ ┌─────────────────────────────────────────┐   │
│ │ (T) This Week in Rust              Wed  │   │
│ │ Issue 571                               │   │
│ │ newspaper 4 min left                    │   │
│ │ ━━━━━━━━━━━━━━━━━━━──────────────────── │   │ progress, part-read only
│ └─────────────────────────────────────────┘   │
└───────────────────────────────────────────────┘
```

- **Data.** `/api/v1/mail/reading`, `/reading/later`, `/reading/items/{key}`, `/reading/items/{key}/article`, `/reading/highlights`, `/reading/sources`.
- **Feed cards.** Reading is a feed of cards, not rows. Each issue is a card on `inkLamp` with `MXRadius.card`, 12 pt apart. The card has a 24 pt source avatar, the source name (Meta, semibold) and the arrival time; the issue title in Title (`text1` until opened, then `text2`); the standfirst in Body `text2`, up to 3 lines; a Meta line in `text3` with the reading glyph, the minutes (`9 min`, or `4 min left` once started) and the domain; and a `signal` progress bar while the issue is part-read (between 2% and 98%). The card BK came back to fills with `selection`. The swipes in 5.1 still apply, and long press offers the same verbs.
- **The reader** (pushed, bottom bar hidden):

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
│ Body text in the reading voice at 17/26,      │ Reading
│ 16 pt margins. Links in signal,               │
│ underlined 1 px. Images full width, square.   │
│ …                                             │
│ ─────────────────────────────────────────     │
│ newspaper You subscribed in May               │ WhyHereLine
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
│ ‹                                       [⋯]   │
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
- **Ask.** Submitting the field calls `/records/answer`. The answer appears above the ledger as a short paragraph in the reading voice with `ModelMark` (`Made on your computer` or `Made in the cloud`, D136), and the records it cites as rows under it. The best match is lit. Without the AI capability, the field searches records by text and says nothing about models.
- **Amounts.** Meta with tabular figures, right-aligned in the lead column, currency as the record has it. Month totals per currency; mixed currencies show each total on its own line.
- **Record page** (pushed). Title: issuer and kind. Then each field as a row: label (Meta `text3`), value (Body `text1`), provenance (Meta `text3`: `from the email`, `from a pattern · unchecked`). **Correct a field** opens an edit row with the original shown struck in `text3`. Then the source email collapsed, **Open email**, and `WhyHereLine`. Toolbar: Open email, Share (exports the record and its PDF attachment if any), ⋯.
- **Subscriptions.** Rows: service name, price and cadence (`£9.99 / month`), next renewal in Meta. A price change shows `was £7.99` in `cue` and a `cue` eyebrow `PRICE CHANGED · 2` at the top. Renewals in the next 7 days sit under `RENEWING SOON`. Tap opens the subscription page with its charge history as a ledger.
- **Archive has no finishing moment** (27).
- **Empty.** `No records yet.` / `Receipts, invoices and bookings appear here as they arrive.`

### 4.8 Arrivals and What you taught

**Purpose.** Trust in what is hidden: what arrived since BK last looked, where it went, and what he has taught mxr.

```
┌───────────────────────────────────────────────┐
│ ‹                                             │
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
- **Since last visit.** Grouped by mode, each group folded to its first 3 rows with a chevron to all. "Since" is the daemon's last-visit mark, the same total the Arrivals box shows in Boxes (D132).
- **Needs sorting.** Emails the daemon was not sure about (`Not sure`, `Provisional`). On this page only, rows have a fixed third line: five mode chips (Messages, To do, Updates, Reading, Archive) with the daemon's guess outlined in `signal`. The row is that height whether lit or not. Tapping a chip moves the email, folds the row and toasts with Undo.
- **What you taught.** The corrections log, newest first: `Moved Stripe receipts to Archive`, Meta `Tue 16 Dec, 14:02 · sender rule`, and **Undo** while the daemon allows it. An undone correction shows `Undone` in `text3` and stays in the list for the session.
- **Empty.** `Nothing new since 18:10.` / `Needs sorting`: `Everything is where it belongs.`

### 4.9 Inbox and the mailboxes

**Purpose.** The way back to everything, in arrival order, honest and quiet (D109).

```
┌───────────────────────────────────────────────┐
│ ‹                                       [⋯]   │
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
- **Inbox by date** uses a compact navigation title. Tap it to open sync status. Each row has a 40 pt avatar, the latest sender and a count for longer conversations. Today’s mail shows the local time. Unread rows use a dot and heavier type. The subject and preview have separate lines. Comfortable density allows two preview lines. **Show snippet in Inbox** hides or restores previews. At large text sizes, the time moves above the sender. Refresh keeps the loaded page size. The combined Inbox and individual accounts have separate saved lists.
- **Star** marks the newest message. Removing the star clears starred messages across the conversation, including replies in Sent. The control disappears in selection mode.
- **Other mailboxes** use two lines. The second line holds the subject and optional snippet.
- **One unit.** Lists count conversations, and the reader says `2 of 49` in the same unit (D132).
- **Multi-select.** In Inbox by date, tap the sender’s initials to select a conversation. In mailboxes, tap **More → Select** or drag two fingers across the rows. Selection requires permission to manage mail. Drafts, Snoozed and Reply later do not offer either. Selected rows show a `selection` fill and a 22 pt check in the lead. The bottom bar hides and a bottom toolbar takes its place: Done here, Mark read, the selection count (`3 selected`), and Trash. A batch of more than 10 conversations goes through the proof sheet first. A smaller batch applies at once and shows the Undo toast.
- **Starred.** Same rows, star glyph in `star`.
- **Sent.** Row shows recipients (`To Pat, Ann`) as the primary line.
- **Drafts.** Row primary is the recipients or `No recipients`, secondary the subject or first line, trail the last-saved time. A draft edited on two devices shows `Changed elsewhere` in `cue`. A scheduled draft shows `Sends` and its time. Swiping left offers Discard, which asks once. If the server draft changed while the phone held unsaved edits, the composer keeps the phone copy and blocks saving, uploads and sending. **More** → **Discard phone copy** removes only the phone copy, and the server draft stays in Drafts (`ComposeModel.markServerDraftChanged`). The **Keep this one**, **Use the other** and **Keep both** choice is not built ([issue](../../docs/issues/ios-drafts-and-trash-actions-not-built.md)).
- **Snoozed.** Trail shows the wake time in Meta (`Fri 08:00`). Swipe offers Wake now.
- **Reply later.** Same rows. The page's name is "Reply later" (28). Swipe offers Done, which takes the conversation off the list.
- **All mail.** Inbox rows with a mode mark for where each one lives.
- **Trash.** Same rows, with no swipes. The deletion date, **Empty trash**, Restore and Delete now are not built ([issue](../../docs/issues/ios-drafts-and-trash-actions-not-built.md)).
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
│ ┌ Made on your computer ──────────────────┐   │ gist, long threads only (D100)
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
│ bubble Pat asked you to confirm by Friday     │ WhyHereLine
│ Not sure                                 Move │
│ ┌─────────────────────────────────────────┐   │
│ │ Reply to all…                           │   │ inline reply
│ └─────────────────────────────────────────┘   │
│ ┌─────────────────────────────────────────┐   │
│ │   ↩        ⏲        ✓         ⋯         │   │ floating action pill,
│ │  Reply    Later    Done     More        │   │ Liquid Glass capsule
│ └─────────────────────────────────────────┘   │
└───────────────────────────────────────────────┘
```

- **Data.** Thread and message routes in `routes_v6.rs` and `thread_context_routes.rs`, `/messages/{id}/move`, `/rows/seen`.
- **Opening.** Pushed from any list. Opens at the latest message's start; earlier messages are one line each (sender, absolute time, first words) and expand on tap. Opening marks the thread seen through `/rows/seen`; showing the row lit never does.
- **Arrival time.** Every message header shows the absolute local time: `Today, 14:02 · 2h ago`, `Tue 21 Oct, 14:02`, `Tue 21 Oct 2025, 14:02` for another year. One formatter, `MXDate.received`, ported from `formatReceived` in `apps/web/src/lib/format.ts`. Folded lines keep the time. Long press on a time shows the long form with the time zone.
- **Body rendering. Three paths, chosen per message:**
  1. **Plain text and conversational HTML** (no layout tables, no background colours, at most 2 images): rendered natively from the daemon's reader text, in the reading voice, theme colours, links in `signal`. This is "Themed", the default for these.
  2. **Complex HTML** (layout tables, explicit backgrounds, or more than 2 images): a `WKWebView` canvas. In dark themes it defaults to **Light page**: the HTML on a full-bleed warm paper canvas (`#f8f5f2`, Paper's desk) with a 1 px `rule` edge above and below, and a 6% overlay of the app's desk colour to cut glare at night. Never inverted. In light themes it defaults to **Original**.
  3. **Original**: the sender's HTML on its own background, unmodified apart from blocked remote content.
  For HTML mail, open the display menu to choose the rendering mode. The app remembers the choice per sender.
- **The canvas.** `WKWebView` with a non-persistent `WKWebsiteDataStore`, JavaScript off (`WKWebpagePreferences.allowsContentJavaScript = false`), a `WKContentRuleList` that blocks every remote load unless BK allowed images, and a viewport that fits the email's width to the screen. Its height follows `scrollView.contentSize` so the thread scrolls as one page. Links open in `SFSafariViewController`; `mailto:` opens compose. Long-press link previews stay native.
- **Tracker shield.** The chip counts blocked remote loads and known tracking pixels. Tap opens a sheet listing each blocked host, then **Load images once** and **Always load images from Kestrel Books**. Remote content follows the server's `render.html_remote_content` default unless BK overrides it on the phone.
- **Quoted text.** Collapsed to one quiet line with its line count. Signatures over 4 lines fold the same way.
- Messages in both readers show the file name and size below the text. Tap a file to preview it in Quick Look. Hold to share it or save it to Files. Expand an earlier message to reach its attachments.
- **Action pill.** The reader has no bottom toolbar. A floating Liquid Glass capsule sits at the bottom, 16 pt in from each side, with four equal controls, each a glyph over a Meta label, 56 pt tall:
  - **Reply.** Tap replies. Long press: Reply all, Forward.
  - **Later.** Opens the snooze sheet (presets and natural language, as in 4.4).
  - **Done.** Done here.
  - **More.** A menu: Reply later, Make a to do, Move (the Move sheet), Labels.
  The pill hides while the inline reply has focus, and its controls are disabled while an action runs. No control in it is filled.
- **Top ⋯ menu.** Star (or Unstar), Mark unread, Print, Show original source, Block sender, Trash.
- **Prev and next.** The ⌃ ⌄ buttons and a horizontal swipe on the subject area move through the list the reader came from, in its order.
- **After an action.** Auto-advance (5.3) to the next item in the same list, per Settings › Triage › After an action (Next, Previous, Back to the list).

### 4.11 Compose, reply and forward

**Purpose.** Writing the email. The text is the one lit thing (36, rule 1).

The inline reply sits below the email on `inkLamp`. A 2 pt `signal` outline shows which reply has focus.

```
│ Pat Lee                    Tue 21 Oct, 16:40 · 2h ago │
│ Can you make the Thursday review?                      │
│ To Pat Lee                                             │
│▌                                                       │
│▌Thursday works, any time after 2.                      │ Reading, text1
│▌Numbers by Wednesday.|                                 │
│▌                                                       │
│                                                       │
│▌────────────────────────────────────────────           │
│ ⤢                                            [ Send ] │
```

- The same reply field appears on the person page and in a thread. It grows to eight lines as you type. During editing the bottom actions give way to **Expand** and **Send**. Expanding carries the text into the full composer.
- A thread reply shows the recipients while editing. Expand the reply to change the recipient list or attach a file.
- **One unsent reply per conversation.** Reopening a conversation brings the saved reply into view. A filename or count shows which files go with the reply. Tap it to review them in the full composer. A forward has its own draft.
- **Check a change between Reply and Reply all.** Show the saved To, Cc and Bcc lists before resuming in the full composer. Let the writer edit them, keep them or cancel.

**New message** is a sheet at the large detent:

```
  Close               New message                  ⋯
  ─────────────────────────────────────────────
  [W] work · bk@work.example ▾                    (only with more than one address)
  To   (A) Ann Lee ×  type a name…        Cc  Bcc
  Subject
  ─────────────────────────────────────────────
  Write your message.                             (Reading, placeholder in text3)

  ─────────────────────────────────────────────
  paperclip Attach                              [ Send ]
```

- Tap the recipients to edit them. **Next** moves through the visible address fields to Subject and then the message. **Send** and **Close** include the last typed address even if you skipped Next. Invalid addresses stay visible for correction. Send requires at least one recipient.
- **Attachments.** Choose a file, a photo or video, or take a photo when a camera is available. Each file can be up to 25 MB. A row shows its name and upload status. Send waits for all uploads. A failed upload offers Retry and Remove.
- **Replying offline.** If the server suggests different To or Cc addresses when the phone reconnects, compare the two lists. Choose one and tap Send again. Bcc stays as entered. Cancel keeps both options open.
- **Durable drafts.** After a 600 ms pause, mxr saves edits on the phone and updates the server copy if one exists. A reply started offline stays on the phone until you send it or attach a file while connected. Closing keeps the draft and references to uploaded files. If the server copy fails to update, the composer shows an error above Send and keeps the local edits.
- **Keep each draft in its original mailbox.** Save a replacement and remove the previous local copy in one transaction. When an older local draft lacks the attachment list, check the server revision before updating it. If the revision changed, preserve both copies and let the writer review them.
- **Send menu** (long press Send): Send later, Send and done here. **Send later** opens the time sheet (presets plus natural language, as 4.4).
- **Safety Check.** Before sending, the daemon's safety check runs (crate `safety`). If it finds something (an attachment mentioned but missing, a recipient outside the usual circle, reply all to many people, a gap left from Draft for me), Send opens a proof sheet listing each finding with **Fix** (jumps to it) and **Send anyway**. With no findings, Send sends.
- **Undo send.** After Send, the sheet closes at once and the inbox updates optimistically (restoring the prior snapshot on undo or error). The toast reads `Sending in 10s` with **Undo**, and a 2 pt `signal` line along the toast's bottom drains over the window. The window is 0, 5, 10 (default) or 30 s, as on the web (`UndoSendSeconds`). On Send, the app places a daemon safety hold (`POST /api/v1/mail/scheduled-sends` with `undo_window: true`, clamped to at least 60 s on the daemon clock). When the local countdown finishes, `HeldSendDelivery` releases that hold (`DELETE /api/v1/mail/scheduled-sends/{draft_id}?undo_window=true`) and sends immediately (`POST /api/v1/mail/compose/session/send`): `404` means another client cancelled it (restore UI, do not send), `422` means the daemon already started sending (do not resend, refresh), and a network error leaves delivery to the daemon safety hold. When send completes (or when SSE delivers `OperationCompleted` for `send_recovery` or `ModesChanged`), `AppStore` refreshes and bumps `mailRevision` so open person and thread views reload in place. Undo releases the hold and reopens the draft.
- **Esc never destroys** (36). Swiping the sheet down keeps the draft. Discarding is in ⋯ and asks once.

### 4.12 Search

**Purpose.** Find any email, from the bottom of the screen.

```
┌───────────────────────────────────────────────┐
│ Close            Search                       │ a sheet with its own stack
├───────────────────────────────────────────────┤
│ [ Exact │ Hybrid │ Meaning ]                  │ segmented
│ SAVED                                         │
│ ⌕ Invoices this year                          │
│ ⌕ From Pat, has attachment                    │
│ RECENT                                        │
│ ⌕ rustconf ticket                         ×   │
├───────────────────────────────────────────────┤
│ ┌─────────────────────────────────────────┐   │ system search field (`.searchable`)
│ │ ⌕ Search mail                           │   │
│ └─────────────────────────────────────────┘   │
└───────────────────────────────────────────────┘
```

- Tap **Search** to start typing. Selecting a saved search runs it immediately. Close returns to the underlying page.
- **Data.** The search routes and `/saved-searches/*`, `/semantic/status`.
- Online search offers Exact, Hybrid and Meaning. Sample mail and offline search hide options that need a server.
- The results show a conversation count and two-line mailbox rows. Use **Save search** beside the query when available.
- Offline search uses the exact text index on this phone. The sample inbox also understands its saved sender and attachment filters.
- An empty search suggests fewer words or a different search mode. Sample mail suggests a name or subject in the sample inbox.

### 4.13 Settings

A pushed page, opened from Boxes › You › Settings. It is grouped. Every row is 48 pt. Every choice shows its current value in `text2` Meta on the right.

| Group | Rows |
|---|---|
| Appearance | Theme: four swatches, Dark, Light, Eclipse and Paper. Match system appearance (off: the Dark theme). Density. Show snippet in Inbox. App icon: Midnight, Paper, Eclipse (6.4). |
| Reading | Reader text size. HTML mail. Load remote images. |
| Triage and compose | After an action. Undo send window: Off, 5 s, 10 s, 30 s. Haptics (on). |
| Notifications | Status, with Open iOS Settings when iOS blocks mxr. People waiting on you, Due and overdue to-dos, Sign-in codes. Updates and Reading never notify. |
| Server | Server URL, Phone, Workspace, Capabilities, Event stream (Connected or Reconnecting), **Sign out of this server**. |
| About | Version and build. The app bundles no font, so no font licence is listed (2.3). |

Accounts is its own page, opened from Boxes › You › Accounts. It lists the server's connected accounts.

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
| People and the Inbox home (person row) | Mark read or unread | Pin | Done here | Reply later | Yes |
| To do | Done | Tomorrow morning | Schedule (sheet) | Not a to do | No |
| Updates (source line) | n/a | n/a | Done (lets go of this source) | Mark seen while unseen, otherwise Tune source (sheet) | No |
| Reading (issue) | Later | n/a | Let go | Unsubscribe (proof sheet) | No |
| Archive (record) | n/a | n/a | Open email | n/a | No |
| Drafts | n/a | n/a | Discard (asks once) | n/a | No |
| Snoozed | n/a | n/a | Wake now | n/a | No |
| Reply later | n/a | n/a | Done (takes it off Reply later) | n/a | No |
| Trash | n/a | n/a | n/a | n/a | No |
| Arrivals, Needs sorting | Keep where it is | n/a | Move (sheet) | n/a | No |

The person row (`rowEdges` in `MessagesPersonRow.swift`) drops a slot when the row lacks what the verb needs. With no message ids, Pin moves to leading short. With no address, there is no Pin. With no thread, there is no trailing edge. With no message to reply to, there is no Reply later. Without the Triage capability, the row has no swipes.

Settings, Triage and compose, has a picker for each of the four slots of the two configurable lists (`SwipeLayout.swift`). Each picker offers that list's verbs and None. A verb is used once: a later slot that repeats it is empty. When a short slot is empty, the long verb on that side moves to short, as the person row does. Search results found in the phone's own index (offline, or sample mail) have no swipes, because that index keeps no message ids.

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

The earned moment when a mode is put to bed (27: People (the Messages mode) has no Your turn; To do has nothing due today or earlier; Updates' current digest is let go; Reading's edition is read or let go; Archive has none). It plays once per mode per day, recorded in `UserDefaults` keyed by mode and local date. Losing that record only replays the scene.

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
| Bottom bar hide and show | Slide from the bottom and fade, 0.12 s ease-out | A 0.12 s fade with no slide. |
| Sheets, menus | System | System |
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
| Dark | Transparent (iOS supplies its dark backdrop) | `#5cd5fc` (the night desk's signal) | `#a6b2bf` (the night desk's text 2, dimmer at night) | `#f8ca65` (the night desk's cue) |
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

A plain colour, `LaunchInk` in the asset catalog: `#000000` dark, `#ffffff` light, the Dark and Light desks. No logo. The first real frame comes from the cache, so the launch screen hands straight to content.

## 7. The design gate for the iOS app

A screen is done when, beyond its tests:

1. **Screenshots in every theme.** Dark, Light, Eclipse and Paper, at 375 pt and 402 pt widths, at the default text size and at AX3, from the sample mailbox. Each is read against section 4's primary, secondary and hidden lists: one title, one filled control, nothing equal-weight that should not be.
2. **Moments performed on a device.** Each swipe stage with its haptic, tick off, auto-advance, the toast and shake to undo, the undo-send countdown, the low tide, pairing from request to approval.
3. **Journeys walked.** Evening clear-down from the Inbox home to every box and back; answer a person with Got it; tick off from the to-do page; read an issue to the end; find a record by asking; sort three new senders.
4. **Accessibility.** VoiceOver reads every row as 4.0 specifies and every swipe is a custom action. Every text tier passes 4.5:1 on desk, lamp and overlay in each theme. Nothing truncates into meaninglessness at AX5.
5. **Lints.** No literal colours, fonts or durations outside `MXDesign`. No `sparkles`, `wand`, `brain` or robot symbols. No em dash or double hyphen in any user-facing string (a unit test scans `Localizable.xcstrings`). No `#000000` or `#ffffff` in Eclipse or Paper tokens or in any asset. Dark and Light use system black and white on purpose (2.1).

## 8. Unresolved questions

1. **Notifications without a push relay.** I found no APNs sender in the daemon. Without one, notifications come from background app refresh, which iOS runs when it chooses. Do we accept late notifications for v1, or add a push relay to `mxr serve`?
2. **QR pairing.** The web has QR sign-in (`IssueQrTicket`). Scanning a QR on the computer would remove typing the server URL. Does that ticket work for a native client, or only for browsers?
3. **Approving from the CLI.** The waiting screen names Settings › Remote access. Which CLI command approves a pending pairing today? Check `mxr connect` and `mxr serve` help before writing the copy.
4. **Light account ink.** The web's light account chips use `#ffffff`, against the "never pure white" rule. iOS uses `#fdfeff`. Should the web change to match?
5. **SF Symbols or lucide.** This spec uses SF Symbols mapped one-to-one to the web's lucide glyphs. If BK wants the exact web glyphs, lucide can be exported as custom SF Symbols, at the cost of maintaining that set.

The old questions about Search in the tab bar and the fourth tab closed with the phone-first redesign: there is no tab bar.
