# iOS swipe actions cannot be changed in Settings

**Status:** open · **Severity:** low · **Found:** 2026-12-17 (iOS design spec check)

The phone-first design spec marked the swipes on Inbox, mailboxes, search
results and the person row as configurable. The app has fixed swipes for every
list. Settings has no swipe pickers (`apps/ios/Sources/MXFeatures/Settings/SettingsView.swift:93`).
The person row builds its edges in code with no setting
(`apps/ios/Sources/MXFeatures/Modes/MessagesPersonRow.swift:83`), and so does
the mailbox row (`apps/ios/Sources/MXFeatures/Mail/MailboxListView.swift:370`).

`apps/ios/DESIGN_SPEC.md` §5.1 now says "Not yet" for these lists. To build
it, add a picker per slot (leading short and long, trailing short and long)
for each of the two list types, limited to that list's verbs.
