---
title: Work through your day
description: Start on Now, answer people, act on tasks, and clear the digest.
---

Open Now to choose what needs you, then work in the mode that holds it.
The web app, TUI and CLI use the same local mailbox through the daemon; each
mode keeps its own work and completion action.

## 1. Start on Now

```bash
mxr now
mxr web
```

In the web app or TUI, press `g h` for Now. Open a person or task to continue
in its mode. Now is a starting view, not a sixth mode with its own Done
action. Finish the item where it lives. Now caps each section instead of
showing the whole inbox.
On the web, items mxr was not sure about appear directly under the arrivals
line, and expanding the line opens links to `/arrivals` and **What you taught**.
[Start from Now](/guides/now/) explains the sections and counts.

## 2. Answer people in Messages

```bash
mxr messages list --turn mine
```

Press `g m` and choose a person or group. The web list opens without selecting
a conversation. Read the visible request; use `Read all N paragraphs` when
you want the rest of a longer letter. Reply, or mark the topic done here if
it needs no answer. Preview from the CLI before marking it done:

```bash
mxr modes done THREAD_ID --mode messages --dry-run
mxr modes done THREAD_ID --mode messages
```

Done here clears the Messages topic; another mode can still hold work from
the same conversation. The preview shows whether the last mode will also
archive the provider email under the current setting.
[Messages](/guides/messages/) covers replies, acknowledgements and retained
quoted context. [Focus & reply](/guides/focus-and-reply/) works through a reply
queue one conversation at a time.

## 3. Act on to-dos

```bash
mxr todos
```

Press `g x`. Read the action title, amount and dates, then use the row's
primary action or open its source email. In the web app, tick the checkbox
on the left or press `e` on the selected row when you have finished.
Schedule work for later without changing its due date, or correct what mxr
read. [Act on to-dos](/guides/todos/) shows those steps.

A `Looks resolved` offer needs a separate review: inspect its quoted email
and proposed change before accepting. It never completes or retimes a task
on its own. Follow [Review later evidence](/guides/todo-resolution/).

## 4. Read Notices and let go

```bash
mxr notices
mxr notices let-go --dry-run
mxr notices let-go
```

Press `g u` to read the digest. Check `Needs a look`, then `Changed`; routine
mail is grouped behind them. Press `t` on an update to create a to-do when
you want to act on it. A warning in Notices is a suggestion, not proof that
a task was created. Let go of the reviewed digest from Notices; its preview
selects the exact messages, and a message held by another mode stays there.

For a package, read the latest state mxr found in its email and open that
email for context. Use the carrier's tracking service when you need live
status. Pin an email you need to retain before sweeping its sender.
[Notices](/guides/notices/) explains pinning, sweeping and digest expiry.

## 5. Read what you chose

```bash
mxr newsletters edition --peek
```

Press `g r`. Read an issue, save it to Later, or let go when you are done.
`--peek` lists the edition without recording a visit. Fetch a linked article
only when you want to open it; that request contacts its website.
[Newsletters](/guides/newsletters/) covers Later and unsubscribe choices.

## 6. Find a record or group related mail

```bash
mxr records ask "lisbon booking ref"
mxr categories --format json
```

Press `g e` to search your filed records and inspect a field's source
email or document. Filing a record does not archive its email at the provider.
[Records](/guides/records/) also shows subscriptions and annual renewal tasks.
Use [personal categories](/guides/personal-categories/) for your own groups,
such as Travel, across the modes. Preview category assignments and rules
before applying them.

## See also

- [Compare the modes](/guides/email-modes/)
- [Keyboard reference](/reference/keybindings/)
- [Back up and restore your workspace](/guides/backup-recovery/)
