# Some mail lists show too much or act on too little

**Status:** open · **Found:** 2026-12-25 during the web and desktop redesign

## 1. All Mail includes mail in Trash

`Store::list_threads` (`core/store/src/thread.rs`) has no Trash or Spam
condition, and the All Mail list in `core/web/src/mailbox_threads.rs` accepts
every message (`Membership::Everything`). Search leaves out Trash, so the same
email is in All Mail and missing from a search.

Fix: leave out Trash and Spam in the All Mail query and in its counts. The
terminal app and the SDK use the same request, so change them together.

## 2. Category and subscription lists know only the loaded messages

`thread_lens` returns `None` for category, saved search and subscription lists,
so the bridge groups one page of messages into rows. A row then names only the
messages on that page. If a conversation has more messages in the same
category, an action on the row leaves them behind.

Fix: give these lists a daemon thread query, as Inbox and labels have.
