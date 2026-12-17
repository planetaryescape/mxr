# Subscriptions cannot rank senders by how rarely you open them

**Status:** open · **Found:** iPhone parity work, December 2026

## What is missing

The web Subscriptions page sorts by "Least opened" and shows "X% opened" per
sender. The daemon has the numbers (`opened_count` and `archived_unread_count`
on `SubscriptionSummary`, `crates/core/src/types.rs`), but the HTTP view drops
them. `subscription_summary_view` in `crates/web/src/lib.rs` writes only
`account_id`, `sender_name`, `sender_email`, `message_count`, the latest message
fields and `unread`.

Effect today:

- The web shows "0% opened" for every sender, and "Least opened" falls back to
  volume (`apps/web/src/features/analytics/api.ts` expects the missing fields).
- The iPhone Subscriptions screen offers Volume, Recent and Name sorts only.

## Server path checked

`GET /api/v1/platform/subscriptions` → `subscription_summary_view`
(`crates/web/src/lib.rs`).

## Fix

Add `opened_count`, `archived_unread_count` and the unsubscribe method to the
view. Then add the open rate and a "Least opened" sort to the iPhone screen.
