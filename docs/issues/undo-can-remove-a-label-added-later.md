# Undo can remove a label that was added after the change

**Status:** open · **Severity:** low · **Found:** 2026-12-25 (review of #1493)

Undo of a change to labels compares the message with the labels it had before
the change, then removes every label that was not there
(`core/daemon/src/handler/mutations.rs`, `prior_labels`). If you archive a
message, add a label to it, then undo the Archive, the new label goes too.

The daemon now keeps the undo of a bulk job for 15 minutes, so this can happen
for longer after the change. The apps offer Undo for 60 seconds.

One way to fix it: undo only the labels that the change itself added or
removed.
