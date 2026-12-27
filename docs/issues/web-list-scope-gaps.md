# Category and subscription lists act only on the loaded messages

**Status:** open · **Found:** 2026-12-25 during the web and desktop redesign

`thread_lens` returns `None` for category, saved search and subscription lists,
so the bridge groups one page of messages into rows. A row then names only the
messages on that page. If a conversation has more messages in the same
category, an action on the row leaves them behind.

Fix: give these lists a daemon thread query, as Inbox and labels have.
