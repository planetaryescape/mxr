# The iPhone app copies the web app and loses to Gmail

**Status:** fixed on `t3/mxr-ios-phone-first` (PRs #1306, #1311, #1312), waiting to merge to main in #1302. TestFlight build `202612180330` · **Found:** 2026-12-17, BK tried TestFlight
build `202612170639` · **Source:** branch `t3/mxr-ios-mail-app` at `e038bcd94`

BK installed the first TestFlight build and said he does not like it more than
the Gmail app. He said it replicates the web app instead of being designed
from the ground up for the phone, and that nobody researched designs on
Mobbin first.

## The spec told the app to copy the web

`apps/ios/DESIGN_SPEC.md` (1185 lines) section 1.1 says: "The phone app is
the same desk as the web app, in a smaller room. It is not a second product."
The spec ports the web night desk (blueprint chapters 26, 27, 28 and 36) to
iOS: the same tokens, rows, modes and words. It names Gmail iOS as the thing
to beat but cites no study of other mail apps. It does not mention Mobbin.
The Botroom native work did study Mobbin screens in Dia before choosing
comps (`.orchestrate/botroom-native/ledger.md`), so this step was skipped
here, not unknown.

## Where the source is

- The branch exists only on Descartes, in
  `/home/bk/.t3/worktrees/mxr/t3-650ae212-956704d0bd0f8514`. It is not on
  GitHub. One untracked `TODO.md` sits in that checkout.
- A copy of the branch is on Hume as local branch
  `backup/mxr-ios-mail-app-e038bcd`.
- The Hume build copy (`~/code/planetaryescape/.worktrees/mxr-ios-build`) was
  deleted after the upload.
- Swift by module: `MXFeatures` 11629 lines and `MXDesign` 4318 lines (the
  UI to redo), `MXCore` 7169 lines (API client, cache, pairing; likely kept),
  `MXApp` 2396 lines.

## The redesign order

1. Study mail apps on Mobbin in BK's signed-in Dia: Superhuman, Spark, HEY,
   Apple Mail, Gmail, Shortwave, Notion Mail and any newer ones it lists.
   Capture each one's inbox, triage gestures, thread reader, compose, search
   and snooze or later.
2. Write a phone-first brief: why BK opens mxr instead of Gmail, built on what
   only mxr has (local cache, screener, modes, rules, saved searches, agent
   API). The web words and verbs may stay; the web layout does not bind.
3. Show BK comps of the main screens and get his approval.
4. Rebuild the UI layers on the kept core, then ship a new TestFlight build.

## The Mobbin study is done and BK approved the direction

On 2026-12-17 the Mobbin pass in Dia covered Notion Mail, Spark, HEY, Apple
Mail and Gmail on iOS. Mobbin lists Superhuman for web only. The captures are
in `~/code/planetaryescape/.orchestrate/mxr-ios-redesign/evidence/mobbin-20261217/`.

The first direction is
`~/code/planetaryescape/.orchestrate/mxr-ios-redesign/mockups-v1.html`, with
five screens:

1. Inbox with people only, and Updates, Reading and Receipts as bundle rows
   (Spark, HEY).
2. Screener cards, one new sender at a time (HEY).
3. A thread reader with Reply, Later, Done and More in a floating bottom pill
   (HEY, Spark, Notion Mail).
4. Updates as one digest per sender (Apple Mail).
5. Reading as a feed that needs no archiving (HEY The Feed).

Navigation is one bottom glass bar (boxes, search, compose) instead of five
tabs. The app uses the system font and iOS materials.

BK approved the direction on 2026-12-17 and asked for the full app.

## The phone-first app is built on a local branch

- Worktree `~/code/planetaryescape/.worktrees/mxr-pool-1`, branch
  `t3/mxr-ios-phone-first`. It is the backup branch rebased onto
  `origin/main` `ea2886e71`, plus uncommitted redesign changes.
- Derived data is outside the repo at
  `~/code/planetaryescape/.worktrees/mxr-ios-dd`.
- Built: the single-stack shell with a bottom glass bar (Boxes, Search,
  Compose), Inbox home (code cards, screener banner, Your turn, Bundles,
  Pinned, Recent), the Boxes sheet, the Screener page, the reader action
  pill, Updates rows led by sender avatars, Reading as a card feed, system
  font, iOS palettes for Dark and Light, capsule buttons.
- Removed: the five tabs, the More tab, the fourth-tab setting, the compose
  float, `NowView`, the Recursive font.
- `release.mjs` now exports with Xcode's signed-in account, because the API
  key cannot use cloud-managed distribution certificates
  (`ios-release-api-key-cannot-cloud-sign.md`).
- Checks: `xcodebuild test` on the iPhone 17 Pro simulator (iOS 26.1) passed
  9 unit tests and the rewritten journey UI test, which captures 21
  screenshots of the new screens.
- The T3 device tool failed on Hume ("Device support failed during installing
  agent tools"), so the visual check used XCUITest screenshots.

Next: BK reviews the screenshots, then commit, push, and ship a TestFlight
build with a new `RELEASE_STAMP`.

Driving Dia with synthetic clicks takes BK's mouse and keyboard, so later
Mobbin passes need him away from Hume.
