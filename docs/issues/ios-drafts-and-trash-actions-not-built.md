# The iPhone app lacks the Drafts conflict choice and the Trash actions

**Status:** open · **Severity:** low · **Found:** 2026-12-20

`clients/ios/DESIGN_SPEC.md` designed these actions, but the app does not have them.
Checked against `origin/main` `22fb1b137`.

## Drafts changed on two devices

The Drafts list shows `Changed elsewhere` when the daemon marks a draft
`conflicted` (`MxrDraftSummary.conflict`). Opening the draft does not ask
**Keep this one**, **Use the other** or **Keep both**.

When the server draft changes while the phone holds unsaved edits,
`ComposeModel.markServerDraftChanged` keeps the phone copy and blocks saving,
uploads and sending. The writer copies the edits by hand, then chooses
**More** → **Discard phone copy**.

## Trash

`MailboxListView` returns no swipe for `lensKind == "trash"`. The spec had
Restore on the right swipe, Delete now on the left swipe, **Empty trash** in
the ⋯ menu and a `Deletes in N days` line. `MxrAPIClient` has no restore or
permanent-delete call yet.

## How to check

Open the sample mail. Tap **Boxes** → **Trash** and swipe a row. Nothing happens.
