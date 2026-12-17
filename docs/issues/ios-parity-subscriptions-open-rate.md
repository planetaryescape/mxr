# Subscriptions cannot rank senders by how rarely you open them

**Status:** fixed · **Found:** iPhone parity work, December 2026 · **Fixed:** branch `t3/mxr-ios-r2-data`, commit 259b47ed4

## What was missing

`subscription_summary_view` in `crates/web/src/lib.rs` dropped `opened_count`
and `archived_unread_count` from `SubscriptionSummary`. The web showed
"0% opened" for every sender and its "Least opened" sort fell back to volume.
The iPhone Subscriptions screen had no open rate or "Least opened" sort.

## Fix

- `GET /api/v1/platform/subscriptions` sends `opened_count` and
  `archived_unread_count` for each sender.
- The web type marks both fields as required, so the open rate is real.
- The iPhone Subscriptions screen shows "N% read" on each row and has a
  "Least read" sort. It says "read" because a fourth "Least opened" segment
  is too wide for the sort control on a 6.3-inch phone; `opened_count` counts
  messages marked read. Ties go to the sender with more mail archived unread,
  then to the larger sender. The Analytics Subscriptions dashboard uses the
  same tie-break.
- Both iPhone screens treat a missing `opened_count` (an older daemon) as
  unknown: they show no rate and sort the sender last, not as "0% opened".

The unsubscribe method is not added to this list. No list screen shows it. The
iPhone unsubscribe sheet reads it from the `unsubscribe-purge` dry run, which it
shows before anything is sent.

Tests: `subscriptions_endpoint_sends_open_counts` in `crates/web/src/tests.rs`,
`apps/ios/Tests/SendersModelsTests.swift` and `apps/ios/Tests/MxrModesTests.swift`.
