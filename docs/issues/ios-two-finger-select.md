# iOS mailboxes have no two-finger pan to select rows

**Status:** open · **Severity:** low · **Found:** 2026-12-17 (iOS design spec check)

The phone-first design spec said a two-finger pan down the avatars starts
multi-select in a mailbox, as in Mail. The app only offers Select in the ⋯
menu (`apps/ios/Sources/MXFeatures/Mail/MailboxListView.swift:250`). The row
swipe recognizer allows one touch only
(`apps/ios/Sources/MXDesign/MXSwipe.swift:390`), and no other recognizer
handles two touches.

`apps/ios/DESIGN_SPEC.md` §4.9 now says what the code does.
