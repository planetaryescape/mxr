# Undo and the mail queue: known gaps

Status: logged, not fixed. The model test for undo
(`core/daemon/src/handler/tests/undo_model.rs`) and the reading around it found
these. None of them is new.

## A moved message keeps its old flags after a sync

When another client reads or stars a message and also moves it to another
folder, the sync sees a second copy and keeps the flags of the first one
(`updating_primary_copy` in `core/store/src/message.rs`). The old copy then
goes away. The new flags show only after the server reports the message again.

## A Done between a lost answer and the next sync is only a mark

A direct change or an undo whose answer was lost can have moved the message on
the server. Until the next sync mxr still shows the old folder. A Done in that
moment finds nothing in the Inbox to archive, so it only sets the mark.

## Undo of a label edit goes back to the whole earlier set

The undo record holds the labels from before the change, not the change itself
(`label_changes` in `core/daemon/src/handler/undo_restore.rs`). Undo of an older
edit therefore reverses every later change of labels too:

- It takes off a label that a later edit added.
- After a later Done or Trash, it puts the message back in the Inbox. The Done
  mark then goes too.

`main` does the same. The fix is to record the labels that the change added and
removed.

## A daemon that stops in the middle of an undo can leave a Done mark

The undo takes the mark off after the server moved the message and the restore
is saved here. When the daemon stops between the two, the next sync shows the
message in the Inbox, and the mode still shows it as done. The undo record is
gone as well, so the same undo cannot run again.

## Moving a message back to the Inbox keeps its Done mark

Only an undo takes the mark off. A person's own move to the Inbox does not, so
the message is in the Inbox and the mode still shows it as done.

## Real IMAP folders

- Move of a message that is already in Archive copies it to the target and
  leaves the Archive copy. The change names only `INBOX` as the folder to leave.
- Undo of an added folder label moves the copy to Archive.
- A message with no Message-ID gets a new mxr id when it moves, so undo of that
  move cannot find it.
- Direct changes do not compare the message before they act. Only queued ones do.

## Writes that pass by the queue

- `set_keywords` takes no provider lock and does not send a waiting change first.
- Loading a missing body from the server stores the server's labels, and does
  not lay a waiting change over them until the next sync.

## A message with no Message-ID can show twice

mxr knows such a message by its date, sender, subject and size
(`is_another_message_tx` and `renumbered_message_tx` in
`core/store/src/message.rs`). When the server later reports one of them
differently for the same message, mxr stores it as a second message. No real
server is known to do this.

## In the web app, one slow change holds back the changes after it

The page sends one change at a time, in the order that you made them
(`enqueueMutation` in `clients/web/src/lib/requestCoordinator.ts`). When the
answer to one change takes five seconds, a later change to another email reaches
the engine only after it. The rows change at once and nothing is lost. A queue
for each email would remove the wait. It must keep undo and bulk changes in
order.
