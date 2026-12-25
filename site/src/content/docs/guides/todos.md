---
title: Act on to-dos
description: Review task dates, finish work, and schedule what can wait.
---

Open Todos to act on what an email asks you to do. Rows show an action title,
who asked or what you promised, the source quote, and any extracted amount
or dates. Calendar requests identify the invite as their source.

A title reads on its own. "Please sign and send it back by 26 December" in an
email about "Lease renewal" becomes "Sign and send back Lease renewal", with the
date in its own place. mxr takes the missing thing from the subject and
keeps the sender's exact words as the source quote. When a new version of mxr
writes better titles, open tasks you have not edited, scheduled or linked to
Microsoft To Do get them too.

```bash
mxr todos
mxr todos --format json
```

Verified alerts can also create tasks automatically under the
[Notices trust gates](/guides/notices/#verified-alerts-create-a-to-do-once).
Their title and reason name the authenticated domain. Verification identifies
the origin and receiver handling age; it does not prove the alert's truth
or a new SMTP delivery. An automatic alert uses authenticated receiver
handling time as its source time. The source quote, normal task controls and undo
remain available. Set `notices.auto_todo_alerts = false` to keep these as suggestions.

The open web runway refreshes when a sync finishes, including when it was empty.
Reopening a completed task also refreshes Now and the navigation counts.

In the web app and TUI, press `g x`. The runway groups tasks into `Now`,
`Coming up`, `Later`, `Whenever` and `Done this week`. A web row is a
checkbox, the task, who it is from ("Frank Billing · arrived Mon", or "from you"
for a promise you made) and its window in words ("act by Fri"). The verb names
the date: "arrived" is when the email reached you, while "act by" and "due" are
deadlines. Overdue tasks sort first in `Now` and carry a red border and red
timing label; tasks due today turn amber. A later email that may
change the row says so after the arrival, never in its place. If the email is
archived outside mxr (in Gmail, say, or another client), the row still shows
when it arrived and adds "left the inbox 30 Oct". That date is when mxr observed
the inbox removal, not necessarily when it happened at the provider. Filing
does not tick off the task; its normal completion and expiry rules still apply.
The lit row's keys, `e` done and `o` email, take the window's place on the same line, and the
same keys show in the status bar with the reason the task is here. The act-by
date is the last date to act and still meet the due date; mxr can surface the
task earlier
to give you time. For a bank-transfer bill, act-by is three working days before
the due date. Use a row's ID from the JSON output for the CLI commands below.

## Check the source and act

Open a task's email with `o`, or peek at it with `Space`, to mark that row seen.
Unseen tasks are bold and bright; seen tasks use normal-weight grey text,
even while unfinished. Moving the selection alone does not mark a task seen.
This state is local to mxr and shared by its clients, not the email's read
flag. Changed task details or new source evidence make the row unseen again.
If new content arrives while details or the email remain open, it stays
unseen until you close and reopen that view. Opening reply compose alone
does not mark the task seen. Ticking off and reopening an unchanged task
does not reset its seen state.

For scripts, copy `id`, `account_id` and `seen_revision` from the task's JSON:

```bash
mxr modes seen todos TODO_ID --account ACCOUNT_ID --revision SEEN_REVISION --dry-run --format json
mxr modes seen todos TODO_ID --account ACCOUNT_ID --revision SEEN_REVISION --format json
```

The preview changes nothing; the second command records only that revision
as seen. Neither command ticks the task off or marks its email read.
Keep the revision you inspected; do not substitute a newer one after a
refetch. See [row attention fields](/reference/json-output/#todos-and-notices-row-attention)
for the receipt and optional-field contract.

```bash
mxr todos why TODO_ID --format json
```

Inspect where the title, amount, payment method and dates came from. Press
`Space` to peek under the lit row: its dates in full, when the email arrived,
why the row is here and what happens next, where its link goes, the email's
first lines and where each field came from (a field mxr wasn't sure of reads
"unchecked"). `Space` again or `Esc` closes it. The web app also opens it
from **details** on the row. Press `o` to open the source email, `,` to fix a
field, or `Enter` for the selected row's primary action (the email with its
link marked, or a reply to a promise). Check extracted details against that
source before relying on them.

On the web, the peek shows the reason and next step above the field sources.
Expand **Field sources** to check each field's source and any unchecked
values. Repeated evidence appears once. Raw assessment fingerprints and
policy/unit identifiers are under **Diagnostics**; the TUI's peek leaves them
out, and they remain available in `mxr todos why TODO_ID --format json`.

Bills, failed payments, sign or verification requests, promises and annual
renewal reviews can become tasks automatically. Newsletters, promotional and
spam mail, cold outreach, optional invitations or referral offers, polite
closings, support footers, automated booking or review buttons, form submission
receipts and delivery-only signature notices stay out of Todos. When the
`commitments` LLM feature is enabled (plus `llm.allow_cloud_relationship_data = true`
for a cloud endpoint; see [LLM features](/guides/llm-features/)), mxr also
reviews eligible recent direct person inbox mail (messages without a
deterministic ask or promise, plus inbound LLM ask verdicts due for
re-evaluation) with bounded surrounding context; when the model is off or
blocked, deterministic local rules run alone. When mxr upgrades its asks policy,
superseded open automatic rows withdraw automatically without changing tasks
you edited or completed. An alert in Notices offers `t` to create a task when
you choose; it does not automatically create one merely because it appears in
`Needs a look`.

A reminder for the same bill updates its task. mxr tells bills from one sender
apart by the account, invoice, policy, order or payment reference in the email,
including one named only in the subject. The account number you pay into does
not count, because the sender's other customers pay into it too. A reminder
with no date keeps the due date the earlier email gave.

### Bills in attachments are read

When an email says only "invoice attached", mxr takes the amount, the due date
and the bank details from the file. It downloads attachments that look like bills
or statements (PDF, Word, Excel, CSV, HTML or text) from mail of the last 90 days,
and reads them on your machine. The task shows the bank details as **Payment** on
the web, and names the file it read:

```bash
mxr todos why TODO_ID
```

To see every payment field with its source and the words it was read from, run:

```bash
mxr todos payment-details TODO_ID
```

This reads the email and its PDF, text and CSV attachments, and downloads one
that is not on disk yet. It lists the sources it checked and marks fields to
confirm with `[confirm]`. This command cannot read a scanned PDF.

Check bank details against an earlier bill before you pay. mxr copies what the
file says and cannot tell if it is genuine. To stop these downloads, set
[`records.pdf_prefetch = false`](/reference/config/#records). A scanned bill needs
[Poppler and Tesseract](/guides/semantic-search/#scanned-pdfs-need-poppler-and-tesseract).

## Correct ownership or details

Press `X` in the web app or TUI and choose `Not a to-do`, `Not mine`,
`Already done` or `Wrong details`: `j` and `k` move, `Enter` picks, or press
the reason's number (`1` to `4`). Wrong details opens the editor and keeps
the task until you save. The web editor lets you change the title, who, amount,
due date and kind; changing kind also updates its action and timing. A failed
save keeps your entered correction available
for retry in both clients; the editor closes after the daemon confirms the save.
The asking quote stays unchanged. Undo restores
the prior task; if you edited it again, mxr keeps the newer work.

```bash
mxr todos correct TODO_ID not-mine --dry-run --format json
mxr todos correct TODO_ID not-mine --format json
mxr todos undo-correction TODO_ID CORRECTION_ID --dry-run --format json
mxr todos undo-correction TODO_ID CORRECTION_ID --format json
```

Use the `correction_undo` token from the correction response. Automatic
rows name who asked, or say you promised, and quote the authored request.
Reply-only requests stay in Messages' Your turn. Requests you sent and
promises someone made to you feed Waiting on. Uncertain requests appear in
the collapsed `Might need you` section; in the TUI, run **Review what might
need you** from the palette (`:`) to review those source emails. They do not enter Now's urgent tasks.

## Add or correct a task yourself

```bash
mxr todos add --from MESSAGE_ID --title "Send the signed form" --due "in 2d" --dry-run
mxr todos add --from MESSAGE_ID --title "Send the signed form" --due "in 2d"
mxr todos edit TODO_ID 'title=Send the completed form' 'due=in 3d' --dry-run
mxr todos edit TODO_ID 'title=Send the completed form' 'due=in 3d'
```

Use a source message ID from search or the reader for `--from`. The title
names the action, not the email's subject. `edit` accepts `title`, `due`,
`amount`, `counterparty` and `kind` as `field=value`; an empty value clears
due, amount or counterparty. A task you create or edit is yours: it no
longer expires automatically. Recording a promise date updates its open task
while keeping your other edits. If you changed its kind, its lead time is
recalculated for that date. A due date you corrected directly on the task
keeps its own authority. Accepting a unique excerpt of a sent promise keeps its
full source quote and the same task. If the excerpt matches several promises,
use the exact one. Check the preview before applying either change.

## Review the first-run catch-up

```bash
mxr todos catchup --format json
mxr todos catchup --keep TODO_ID --dry-run
mxr todos catchup --keep TODO_ID
mxr todos catchup --let-go TODO_ID --dry-run
mxr todos catchup --let-go TODO_ID
```

The first run offers older undated tasks in a bounded catch-up rather than
putting every historical task on your runway. While any of them wait, Todos and
Now say so ("Nothing is due now. 4 older to-dos and 9 emails might need you.")
instead of "Nothing needs you". The 9 emails are in **Might need you**. An email
whose to-do is open, done or dismissed is not listed there. Todos' tabs are digits in
both clients: `1` the runway, `2` the catch-up, `3` the Expired list. Keep the ones that still
matter, or let them go to the Expired list without archiving their email.
Use `--undecide TODO_ID` to return a decision to this review, previewing it
with `--dry-run` first. `--let-go-all --dry-run` previews the remaining
batch before `--let-go-all` applies it.

## Tick off finished work

```bash
mxr todos done TODO_ID --dry-run
mxr todos done TODO_ID
```

On the web, use the checkbox on the left, or light the row and press
`e`, as in the TUI. The row folds away and the next one
lights. In the TUI, `e` ticks it off. App shortcuts do not interpret
ordinary typing in a text input or composer as task actions.

To reopen a task you completed by mistake:

```bash
mxr todos undo TODO_ID --dry-run
mxr todos undo TODO_ID
```

## Bring a task back later

```bash
mxr todos snooze TODO_ID "in 3d" --dry-run
mxr todos snooze TODO_ID "in 3d"
```

Scheduling changes when the task appears; it leaves the due date intact.
In the TUI and on the web, press `b` (Not now) and pick a time to schedule
the selected task. The common times take one key:

| Key | The task comes back |
|---|---|
| `v` | This evening, or tomorrow evening if this evening has started |
| `m` | Tomorrow morning |
| `d` | In 3 days, in the morning |
| `w` | Next Monday morning |

The hours are your [snooze settings](/reference/config/#snooze). Press `u` to put
the earlier date back. Use
`mxr todos snooze TODO_ID --clear --dry-run` to preview returning to the date
mxr calculated, then repeat without `--dry-run` to apply it.

## Link a task with Microsoft To Do

```bash
mxr todos microsoft status --format json
mxr todos microsoft link TODO_ID --dry-run --format json
mxr todos microsoft link TODO_ID --fingerprint REVIEWED_FINGERPRINT --format json
```

Install the optional [ms-todo CLI](https://github.com/planetaryescape/ms-todo#installation)
on the machine running the Mixer daemon and sign in with `ms-todo auth login`.
Use a current schema-2 CLI with defer-date support. Mixer checks that contract
before creating a task and refuses older output rather than clearing a schedule.
The web app only shows its **Microsoft To Do** button when that CLI is on the
daemon's PATH. Open a row's **details**, choose **Microsoft To Do**, review the
title, dates and outgoing context, then choose **Link and sync both ways**.
Without the CLI, details offers an installation hint instead.

In the TUI, select a task, open the palette (`:`) and choose **Todos: send to
Microsoft To Do** to preview the link, then press `Enter` to confirm it (`Esc`
cancels). It only works when the CLI is installed.
Only tasks you explicitly link participate; Mixer does not import your other
Microsoft tasks.

For the CLI, review the dry run and copy its `fingerprint` into `--fingerprint`.
Linking without that value is refused. If the task changed, review a new dry run;
the link command never silently substitutes a newer preview. `--account ACCOUNT`
restricts both linking and bulk sync, and a task ID must belong to that account.
In the TUI, the link review takes over the runway: `j`/`k` or Page Up/Down scroll
long context without changing the selected task. An unusably small terminal
cannot confirm the link; enlarge it or press `Esc` to cancel.

After linking, the daemon checks for changes every 30 seconds, in bounded
batches. Title, due date, completion and reopening sync in either direction.
Scheduling syncs with ms-todo's **defer date**, which does not hide the task in
Microsoft's phone app and is not its My Day. Dates use the daemon's local time
zone; Microsoft dates are day-only. An unchanged day preserves Mixer's existing
time; a changed schedule uses Mixer's configured morning hour.

Microsoft-only notes, reminders, importance, steps, categories and list membership
are not overwritten by field edits. Completing or reopening still has Microsoft's
normal reminder behavior. The initial link sends the context shown in the
preview, not the full email or its attachments. Mixer-specific amounts and field
provenance remain in Mixer.

```bash
mxr todos microsoft sync TODO_ID --dry-run --format json
mxr todos microsoft sync TODO_ID --format json
```

Omit `TODO_ID` to check every linked task; with `--account`, only that account
participates. External MCP/agent profiles
with no explicit account check only their allowed enabled accounts.
A sync preview reads ms-todo's cache; a real sync asks ms-todo to refresh first.
In the web details, use **Preview sync**
or **Sync now**. In the TUI, **Sync the linked Microsoft To Do task** in
the palette previews the selected link, and `Enter` syncs it.

If both apps changed the same field differently, sync pauses and reports the
conflict. Set the field to the same value in both apps, then sync again. This
comparison uses ms-todo's current cache; an edit made on another device after
the refresh remains subject to ms-todo's own conflict handling. A recurring
Microsoft task pauses the link because Mixer cannot represent its occurrences.

Offline writes wait in ms-todo's outbox. If a handoff or write is **unconfirmed**,
do not create another task or retry the write. Inspect
`ms-todo outbox list --format json` and resolve it there. Mixer keeps a durable
receipt to prevent repeated clicks or restarts from creating a duplicate.
A deleted or missing Microsoft task pauses the link; it is not recreated, and
the Mixer task is not deleted.

## Review later evidence separately

```bash
mxr todos resolve TODO_ID SUGGESTION_ID preview
```

Use `resolution.id` from a task's JSON as `SUGGESTION_ID`. A later incoming
confirmation or your own sent completion reply on the same thread can produce
a `Looks resolved` or revised-date offer with a verbatim quote from authored
text. Replying in a thread without completion evidence does not mark a task
done, and the task stays unchanged until you accept the offer. Follow
[Review later evidence](/guides/todo-resolution/) to inspect, accept,
dismiss or undo that offer.

## See also

- [Todos command reference](/reference/cli/todos/)
- [Annual renewal reviews](/guides/records/#subscriptions-are-receipts-that-recur)
- [Keyboard reference](/reference/keybindings/#todos)
- [Review later evidence](/guides/todo-resolution/)

## Structured bill fields need receiver trust

By default, mxr does not use email markup to supply a bill’s amount or deadline.
A mail administrator can enable receiver-reported authentication for one account
through `mxr config edit`, using `[todos.trusted_authentication_services]` and the
account ID as the key. Configure an authserv-id only after confirming that the
receiving server strips forged reports claiming that ID, then restart mxr.
Raw authentication headers alone are insufficient. A receiver-reported aligned
DKIM or SPF pass can supplement an authored bill; it never makes a payment link
trusted. The action still opens the email so you can inspect its source.
